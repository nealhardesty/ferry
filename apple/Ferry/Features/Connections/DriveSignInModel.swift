import FerryCore
import Observation
import SwiftUI

/// Signing in to Google Drive (SPEC §8.5, D-10), from the client ID to a
/// location that can be browsed.
///
/// The client ID is the user's own. It is typed here, handed to the core,
/// and kept by the core in the Keychain with the account; it is never
/// logged, never written to a file and never part of the app.
@MainActor
@Observable
final class DriveSignInModel {
    private let session: SetupSession
    private var core: any CoreClient { session.core }

    var clientID: String
    /// The Google accounts Ferry already knows.
    private(set) var accounts: [AccountRecord] = []
    private(set) var isWorking = false
    private(set) var problem: Problem?
    /// The location made on a new sign-in: the screen can go.
    private(set) var location: LocationRecord?
    /// An account that was signed in again, with nothing new made.
    private(set) var renewed: AccountRecord?

    /// How far a sign-in has got, for a screen that shows it step by step.
    enum Stage: Equatable, Sendable {
        case idle
        /// Google's page is up, or its answer is being exchanged.
        case signingIn
        /// Signed in; the connection and the location are being made.
        case adding
        /// Drive is a location; its top folder is being listed as a test.
        case listing
        /// Listed: how many things are at the top of the Drive.
        case connected(items: Int)
    }

    private(set) var stage: Stage = .idle
    /// What Google refused for, when it said (`DriveSignInFault`).
    private(set) var fault: DriveSignInFault?
    /// The browser sheet was closed with no answer. Not a failure, so
    /// `problem` stays empty; but Google may have shown a refusal of its
    /// own there, which only the person saw (`DriveBrowserRefusal`).
    private(set) var closedWithoutAnswer = false

    init(session: SetupSession) {
        self.session = session
        clientID = session.services.clientIDs.googleClientID() ?? ""
    }

    /// The ID as it is handed on: the client ID found in the text when
    /// there is one, so that a pasted line or the reversed scheme serves;
    /// otherwise the text as typed, for the core to judge.
    private var trimmedID: String {
        GoogleClientID(in: clientID)?.value ?? clientID.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The client ID in the text, when it has the shape of one.
    var recognised: GoogleClientID? { GoogleClientID(in: clientID) }

    /// Whether the text has the shape of a Google client ID. The core
    /// decides for good; this only keeps the button honest.
    var looksValid: Bool { Self.looksLikeClientID(clientID) }

    var canSignIn: Bool { looksValid && !isWorking }

    func load() async {
        accounts = ((try? await core.accounts()) ?? []).filter { $0.kind == .google }
    }

    /// The Drive connection that signs in with an account, if there is one.
    func connection(for account: AccountRecord) -> ConnectionRecord? {
        session.connections.first { $0.kind == .googleDrive && $0.accountId == account.id }
    }

    /// Keeps a typed client ID for the next visit, before any sign-in. After
    /// a sign-in the core holds it with the account and this copy goes.
    func keepClientID() {
        guard looksValid else { return }
        session.services.clientIDs.setGoogleClientID(trimmedID)
    }

    /// Forgets the client ID that was typed or taken, here and in the
    /// Keychain, so that another can be given.
    func forgetClientID() {
        clientID = ""
        session.services.clientIDs.setGoogleClientID(nil)
        problem = nil
        fault = nil
        closedWithoutAnswer = false
    }

    /// A new account: sign in, then make its connection and first location.
    func signIn() async {
        guard canSignIn else { return }
        keepClientID()
        guard let account = await authorise(clientID: trimmedID, accountId: nil) else {
            stage = .idle
            return
        }
        session.services.clientIDs.setGoogleClientID(nil)
        isWorking = true
        defer { isWorking = false }
        stage = .adding
        await addDrive(for: account)
        await load()
        await testListing()
    }

    /// Lists the top of the new location, in full and from Google: the
    /// proof that the client, the sign-in and the Drive API all work, and
    /// the one place a project without the Drive API is found out.
    func testListing() async {
        guard let location else {
            stage = .idle
            return
        }
        stage = .listing
        do {
            let page = try await core.browse(
                request: BrowseRequest(
                    locationId: location.id, path: "", sort: nil, showHidden: nil, mode: .refresh, offset: 0,
                    limit: 200))
            problem = nil
            fault = nil
            stage = .connected(items: Int(clamping: page.total))
        } catch {
            let error = FerryError.from(error)
            fault = DriveSignInFault(error)
            problem =
                fault?.problem(error: error)
                ?? Problem(
                    "You are signed in, but Ferry could not list your Drive.",
                    advice: "Check the connection to the internet and test again.", error: error)
            stage = .idle
        }
    }

    /// An account Google has stopped accepting: sign in again with the
    /// client it already has. Its connections and locations are untouched.
    func signInAgain(_ account: AccountRecord) async {
        guard !isWorking else { return }
        guard let fresh = await authorise(clientID: "", accountId: account.id) else { return }
        renewed = fresh
        await session.refresh()
        await load()
    }

    /// Adds Drive as a location for an account that is already signed in
    /// and has no connection yet.
    func use(_ account: AccountRecord) async {
        guard !isWorking else { return }
        isWorking = true
        defer { isWorking = false }
        problem = nil
        await addDrive(for: account)
    }

    /// Signs the account out of this device. Its connection and locations
    /// stay, needing sign-in.
    func signOut(_ account: AccountRecord) async {
        guard !isWorking else { return }
        isWorking = true
        defer { isWorking = false }
        problem = nil
        do {
            _ = try await core.driveSignOut(accountId: account.id)
        } catch {
            let error = FerryError.from(error)
            problem = Problem(
                "Signed out here, but Google could not be told.",
                advice:
                    "The sign-in is removed from this device. To be sure, remove Ferry's access in your Google account.",
                error: error)
        }
        await session.refresh()
        await load()
    }

    /// Asks Google whether an account's saved sign-in still works, and
    /// picks up the answer. Unreachable is not an answer.
    func verify(_ account: AccountRecord) async {
        guard (try? await core.driveNeedsSignIn(accountId: account.id)) == true else { return }
        await session.refresh()
        await load()
    }

    /// Who the account is and how full its Drive is, when Google answers.
    func info(for account: AccountRecord) async -> DriveAccountInfo? {
        try? await core.driveAccountInfo(accountId: account.id)
    }

    // MARK: The two halves

    /// Begins at the core, opens Google's page, and finishes at the core
    /// with the address the browser came back to. `nil` when the user
    /// backed out, which is not a failure.
    private func authorise(clientID: String, accountId: Int64?) async -> AccountRecord? {
        isWorking = true
        defer { isWorking = false }
        problem = nil
        fault = nil
        closedWithoutAnswer = false
        stage = .signingIn
        let begun: DriveSignIn
        do {
            begun = try await core.beginDriveSignIn(
                draft: DriveSignInDraft(
                    clientId: clientID, clientSecret: nil, redirect: .reversedClientId, accountId: accountId,
                    loginHint: nil))
        } catch {
            report(FerryError.from(error))
            return nil
        }
        guard let address = URL(string: begun.url), let scheme = begun.callbackScheme else {
            await core.cancelDriveSignIn(signInId: begun.id)
            problem = Problem("Ferry could not open Google's sign-in page.")
            return nil
        }
        let back: URL
        do {
            back = try await session.services.web.authenticate(url: address, callbackScheme: scheme)
        } catch {
            await core.cancelDriveSignIn(signInId: begun.id)
            if case WebSignInError.failed(let message) = error {
                problem = Problem(
                    "Google's sign-in page could not be shown.", advice: "Try again.",
                    error: .Internal(
                        detail: ErrorDetail(code: "app.web-sign-in", retryable: true, path: nil, message: message)))
            } else {
                closedWithoutAnswer = true
            }
            return nil
        }
        do {
            return try await core.completeDriveSignIn(signInId: begun.id, redirectUrl: back.absoluteString)
        } catch {
            let error = FerryError.from(error)
            if error.kind() == .cancelled {
                problem = Problem(
                    "Access was not given on Google's page.", advice: "Nothing was added. Sign in again to allow it.")
            } else {
                report(error)
            }
            return nil
        }
    }

    /// The connection for an account and the location at the top of its
    /// Drive.
    private func addDrive(for account: AccountRecord) async {
        let name = driveName(for: account)
        do {
            let connection =
                if let existing = connection(for: account) {
                    existing
                } else {
                    try await core.addConnection(
                        draft: ConnectionDraft(
                            name: name, settings: .googleDrive(drive: DriveSettings(rootFolderId: nil)), secret: nil,
                            accountId: account.id))
                }
            do {
                location = try await core.addLocation(
                    draft: LocationDraft(
                        name: name, connectionId: connection.id, path: "", bookmark: nil, createFolder: false,
                        probe: true))
            } catch {
                if self.connection(for: account) == nil { try? await core.removeConnection(id: connection.id) }
                throw error
            }
            await session.refresh()
        } catch {
            await session.refresh()
            problem = Problem(
                "You are signed in, but Drive could not be added as a location.",
                advice: "Try again from the account below.", error: FerryError.from(error))
        }
    }

    /// "Google Drive", or with the address when there is more than one.
    private func driveName(for account: AccountRecord) -> String {
        let plain = String(localized: "Google Drive")
        let taken = session.connections.contains { $0.kind == .googleDrive && $0.accountId != account.id }
        guard taken, let login = account.login else { return plain }
        return "\(plain) (\(login))"
    }

    /// Says what a refusal was, as exactly as Google said it.
    private func report(_ error: FerryError) {
        fault = error.detail().code.hasPrefix("drive.client") ? nil : DriveSignInFault(error)
        problem = fault?.problem(error: error) ?? Self.words(for: error)
    }

    private static func words(for error: FerryError) -> Problem {
        switch error.detail().code {
        case "drive.client.missing":
            Problem("Enter your Google client ID first.", error: error)
        case let code where code.hasPrefix("drive.client"):
            Problem(
                "That is not a Google client ID.",
                advice: "Copy it again from the Google Cloud console. It ends in .apps.googleusercontent.com.",
                error: error)
        default:
            error.kind() == .auth
                ? Problem(
                    "Google did not accept the sign-in.",
                    advice:
                        "Check that the client is of type iOS, for the bundle ID com.roadwaffle.ferry, and that the Drive API is switched on.",
                    error: error)
                : Problem(error)
        }
    }

    static func looksLikeClientID(_ text: String) -> Bool {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return value.hasSuffix(".apps.googleusercontent.com") && value.count > 30 && !value.contains(" ")
    }
}
