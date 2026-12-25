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

    init(session: SetupSession) {
        self.session = session
        clientID = session.services.clientIDs.googleClientID() ?? ""
    }

    private var trimmedID: String { clientID.trimmingCharacters(in: .whitespacesAndNewlines) }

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

    /// A new account: sign in, then make its connection and first location.
    func signIn() async {
        guard canSignIn else { return }
        keepClientID()
        guard let account = await authorise(clientID: trimmedID, accountId: nil) else { return }
        session.services.clientIDs.setGoogleClientID(nil)
        await addDrive(for: account)
        await load()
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
                advice: "Ferry has forgotten the sign-in. To be sure, remove Ferry's access in your Google account.",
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
        let begun: DriveSignIn
        do {
            begun = try await core.beginDriveSignIn(
                draft: DriveSignInDraft(
                    clientId: clientID, clientSecret: nil, redirect: .reversedClientId, accountId: accountId,
                    loginHint: nil))
        } catch {
            problem = Self.words(for: FerryError.from(error))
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
            }
            return nil
        }
        do {
            return try await core.completeDriveSignIn(signInId: begun.id, redirectUrl: back.absoluteString)
        } catch {
            let error = FerryError.from(error)
            problem =
                error.kind() == .cancelled
                ? Problem(
                    "Access was not given on Google's page.", advice: "Nothing was added. Sign in again to allow it.")
                : Self.words(for: error)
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
