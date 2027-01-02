import FerryCore
import Observation
import SwiftUI

/// The form behind Add Connection and a connection's Edit (SPEC §8, §16.2):
/// fill it, test it, save it.
///
/// A secret typed here goes to the core in the draft and nowhere else. It is
/// not logged, not kept after saving, and never read back: the core does not
/// return a stored secret (ARCHITECTURE §9.1).
@MainActor
@Observable
final class ConnectionFormModel {
    enum TestState: Equatable, Sendable {
        case idle
        case testing
        case finished(ConnectionReport)
    }

    /// Which of an SMB server's shares the connection is to (SPEC §8.11).
    enum SharesChoice: Hashable, Sendable {
        case all
        case one
    }

    /// What keeps a saved connection's shares as they are: changing them
    /// would change what every path on it means.
    enum SharesUse: Equatable, Sendable {
        case syncs
        case vault

        var words: LocalizedStringResource {
            switch self {
            case .syncs: "Syncs use this connection. To use other shares, add another connection."
            case .vault: "A vault uses this connection. To use other shares, add another connection."
            }
        }
    }

    private let session: SetupSession
    private var core: any CoreClient { session.core }

    let kind: ConnectionKind
    /// The connection being changed; `nil` for a new one.
    let editing: ConnectionRecord?

    // Every kind
    var name = ""
    /// The password or secret key. Empty while editing: keep the stored one.
    var secret = ""
    /// The folder the new location starts in. Empty: the top.
    var folder = ""

    // SMB (SPEC §8.3)
    var host = ""
    var awayHost = ""
    var port = "445"
    /// All Shares unless the person says otherwise; a saved connection
    /// that names a share is to that one.
    var sharesChoice: SharesChoice = .all
    var share = ""
    var user = ""
    var domain = ""
    var signIn: SmbSignIn = .account

    // S3 (SPEC §8.4)
    var endpoint = ""
    var region = ""
    var bucket = ""
    var prefix = ""
    var accessKey = ""
    var virtualHostStyle = false

    // WebDAV (SPEC §8.6)
    var url = ""
    /// The SHA-256 fingerprint of a certificate the user accepted (SPEC §8.7).
    var pinnedCertificate: String?

    /// A computer over SSH (SPEC §8.12).
    let ssh: SSHForm

    private(set) var test: TestState = .idle
    /// The shares the server offered in the last test, to choose one from.
    private(set) var shares: [ShareInfo] = []
    private(set) var problem: Problem?
    /// A certificate no authority vouches for, waiting for the user's
    /// decision. The form shows it and asks.
    var certificateToTrust: PresentedCertificate?
    /// A Drive connection's folder, carried through an edit unchanged.
    private var driveRoot: String?
    /// The form is about to save a password that will travel unencrypted,
    /// and is asking first.
    var asksAboutPlainHTTP = false
    private(set) var isSaving = false
    /// The connection, once saved: the sheet can go.
    private(set) var saved: ConnectionRecord?
    /// The location made on a new connection.
    private(set) var location: LocationRecord?

    /// What uses the connection being edited, once it is known.
    private(set) var sharesUse: SharesUse?
    private var sharesUseKnown = false

    private var testedDraft: ConnectionDraft?
    private var run: (any ConnectionTestRunProtocol)?
    private var acceptedPlainHTTP = false

    init(session: SetupSession, kind: ConnectionKind) {
        self.session = session
        self.kind = kind
        self.editing = nil
        ssh = SSHForm()
        begin()
    }

    /// `oneShare`: begin with One Share chosen, because the server would
    /// not list its shares.
    init(session: SetupSession, editing record: ConnectionRecord, oneShare: Bool = false) {
        self.session = session
        self.kind = record.kind
        self.editing = record
        if case .ssh(let saved) = record.settings { ssh = SSHForm(saved) } else { ssh = SSHForm() }
        name = record.name
        switch record.settings {
        case .smb(let smb):
            host = smb.host
            awayHost = smb.awayHost ?? ""
            port = String(smb.port)
            share = smb.share
            sharesChoice = oneShare || smbMode(settings: smb) == .oneShare ? .one : .all
            user = smb.user ?? ""
            domain = smb.domain ?? ""
            signIn = smb.signIn
        case .s3(let s3):
            endpoint = s3.endpoint ?? ""
            region = s3.region ?? ""
            bucket = s3.bucket
            prefix = s3.prefix ?? ""
            accessKey = s3.accessKeyId
            virtualHostStyle = s3.virtualHostStyle
        case .webDav(let dav):
            url = dav.url
            user = dav.user ?? ""
            pinnedCertificate = dav.pinnedCertificate
        case .googleDrive(let drive):
            driveRoot = drive.rootFolderId
        case .ssh:
            break
        }
        begin()
    }

    // MARK: Typed or untouched

    /// What the form held when it was put up.
    private var untouched: [String] = []

    private var fields: [String] {
        [
            name, secret, folder, host, awayHost, port, share, user, domain, endpoint, region, bucket, prefix,
            accessKey, url, "\(sharesChoice)", "\(signIn)", "\(virtualHostStyle)",
        ] + ssh.fields
    }

    /// Takes what the form holds now as its beginning: a server found on
    /// the network filled it in, and nobody typed anything.
    func begin() { untouched = fields }

    /// Whether something would be lost if the sheet were swiped away.
    var hasTyped: Bool { saved == nil && fields != untouched }

    // MARK: What the form shows

    var isEditing: Bool { editing != nil }
    var isBuilt: Bool { session.isBuilt(kind) }
    var discovery: any ServerDiscovering { session.services.discovery }
    var defaults: SetupDefaults { session.services.defaults }

    /// The name the connection gets when none is typed: the server's.
    var suggestedName: String {
        switch kind {
        case .smb: trimmed(host)
        case .s3: trimmed(bucket)
        case .webDav: URL(string: trimmed(url))?.host() ?? ""
        case .googleDrive: String(localized: "Google Drive")
        case .ssh: ssh.host
        }
    }

    var effectiveName: String {
        let typed = trimmed(name)
        return typed.isEmpty ? suggestedName : typed
    }

    /// What is still missing before the form can be tested, in the order it
    /// is filled.
    var missing: LocalizedStringResource? {
        switch kind {
        case .smb:
            if trimmed(host).isEmpty { return "Enter the server's address." }
            guard let number = UInt16(trimmed(port)), number > 0 else { return "The port is a number from 1 to 65535." }
            if signIn == .account {
                if trimmed(user).isEmpty { return "Enter the user name, or choose Guest." }
                if secret.isEmpty, !(editing?.hasSecret ?? false) { return "Enter the password." }
            }
        case .s3:
            if !trimmed(endpoint).isEmpty, Self.webAddress(trimmed(endpoint)) == nil {
                return "The endpoint is an address that starts with https://."
            }
            if trimmed(bucket).isEmpty { return "Enter the bucket's name." }
            if trimmed(accessKey).isEmpty { return "Enter the access key ID." }
            if secret.isEmpty, !(editing?.hasSecret ?? false) { return "Enter the secret access key." }
        case .webDav:
            guard let address = Self.webAddress(trimmed(url)) else {
                return "Enter the folder's address, starting with https://."
            }
            if address.user != nil || address.password != nil {
                return "Take the name and password out of the address and type them below."
            }
            if !trimmed(user).isEmpty, secret.isEmpty, !(editing?.hasSecret ?? false) {
                return "Enter the password."
            }
        case .googleDrive:
            return "Google Drive is added by signing in."
        case .ssh:
            return ssh.missing(password: secret)
        }
        return nil
    }

    /// Whether the address would send the password unencrypted (SPEC §8.6).
    var sendsPasswordInTheClear: Bool {
        kind == .webDav && Self.webAddress(trimmed(url))?.scheme == "http" && !trimmed(user).isEmpty
    }

    var isTesting: Bool { test == .testing }

    var report: ConnectionReport? {
        if case .finished(let report) = test { return report }
        return nil
    }

    /// Whether the last test passed and the form has not changed since.
    var testedAndUnchanged: Bool {
        guard let report, report.ok, let testedDraft else { return false }
        return testedDraft == draft()
    }

    /// One Share is chosen and not said which.
    var needsShare: Bool { kind == .smb && sharesChoice == .one && trimmed(share).isEmpty }

    /// Whether the shares can be chosen: always for a new connection; for
    /// a saved one, once it is known that no sync or vault uses it.
    var canChangeShares: Bool { !isEditing || (sharesUseKnown && sharesUse == nil) }

    /// The last test found a server that does not list its shares.
    var offersOneShare: Bool {
        kind == .smb && sharesChoice == .all && canChangeShares && report?.failure?.wantsOneShare == true
    }

    var canTest: Bool { missing == nil && !isTesting && !isSaving }

    /// A new connection is saved once its test has passed. One that is being
    /// edited is saved whenever the form is complete.
    var canSave: Bool {
        guard missing == nil, !isTesting, !isSaving else { return false }
        if needsShare { return false }
        if isEditing { return true }
        return testedAndUnchanged
    }

    /// After a test that could not reach the server, the connection can
    /// still be saved for later: the server may simply be elsewhere today.
    var canSaveForLater: Bool {
        guard !isEditing, missing == nil, !isTesting, !isSaving, !needsShare, let report else { return false }
        return !report.ok && (report.state == .unreachable || hasTerminalOnly) && testedDraft == draft()
    }

    /// The computer took the sign-in and gives no files. Its terminal works,
    /// so it can be added for that.
    var hasTerminalOnly: Bool { report?.failure?.detail().code == SshCode.noFiles }

    // MARK: The draft

    func draft() -> ConnectionDraft {
        let settings: ConnectionSettings =
            switch kind {
            case .smb:
                .smb(
                    smb: SmbSettings(
                        host: trimmed(host), awayHost: optional(awayHost), port: UInt16(trimmed(port)) ?? 445,
                        share: sharesChoice == .one ? trimmed(share) : "",
                        user: signIn == .account ? optional(user) : nil,
                        domain: signIn == .account ? optional(domain) : nil, signIn: signIn))
            case .s3:
                .s3(
                    s3: S3Settings(
                        endpoint: optional(endpoint), region: optional(region), bucket: trimmed(bucket),
                        prefix: optional(prefix.trimmingCharacters(in: CharacterSet(charactersIn: "/ "))),
                        accessKeyId: trimmed(accessKey), virtualHostStyle: virtualHostStyle))
            case .webDav:
                .webDav(
                    webdav: WebDavSettings(
                        url: trimmed(url), user: optional(user), pinnedCertificate: pinnedCertificate))
            case .googleDrive:
                .googleDrive(drive: DriveSettings(rootFolderId: driveRoot))
            case .ssh:
                ssh.settings
            }
        if kind == .ssh {
            return ConnectionDraft(
                name: effectiveName, settings: settings, secret: ssh.secret(password: self.secret),
                accountId: nil)
        }
        let needsSecret = kind != .smb || signIn == .account
        // While editing, an empty field keeps the stored secret.
        let secret: String? = !needsSecret ? (isEditing ? "" : nil) : (self.secret.isEmpty ? nil : self.secret)
        return ConnectionDraft(name: effectiveName, settings: settings, secret: secret, accountId: editing?.accountId)
    }

    // MARK: Testing

    /// Whether Add (or Save) can be pressed: whenever the form is complete.
    /// Add tests first when the form has not passed its test as it stands.
    var canAdd: Bool {
        isEditing ? canSave : missing == nil && !isTesting && !isSaving
    }

    /// Add: tests the form if it has not passed as it stands, and adds the
    /// connection when the test passes. When it does not, the form stays
    /// with the reason on it (the report), and nothing is added.
    func add() async {
        // With One Share chosen and not named, a passed test was of the
        // whole server: saving it would make another connection than the
        // form shows.
        if isEditing || (testedAndUnchanged && !needsShare) {
            await save()
            return
        }
        finishes = true
        await runTest()
        // The computer's fingerprint is on the screen: once it is accepted
        // the adding goes on by itself (`trustComputer`).
        if ssh.question != nil { return }
        finishes = false
        if canSave { await save() }
    }

    /// Add was pressed, and waits for the person to look at a fingerprint.
    private var finishes = false

    /// The person compared the fingerprint and accepts the computer.
    func trustComputer(_ question: SSHForm.Question) async {
        ssh.trust(question)
        await runTest()
        guard ssh.question == nil, finishes else { return }
        finishes = false
        if report?.ok == true, canSave { await save() }
    }

    func declineComputer() {
        ssh.question = nil
        finishes = false
        problem = Problem(
            "Ferry did not connect.", advice: "Nothing of yours was sent to the computer: no name, password or key.")
    }

    /// Opened because the computer shows another key than the one that was
    /// accepted: shows both at once, and saves when the new one is accepted
    /// and works.
    func checkComputer() async {
        guard kind == .ssh, canTest else { return }
        finishes = true
        await runTest()
        if ssh.question == nil { finishes = false }
    }

    /// Tests the form as it stands. When a WebDAV server's certificate is
    /// one nobody vouches for, the core refuses it, and the certificate is
    /// fetched and shown for the user to decide (SPEC §8.7).
    func runTest() async {
        guard canTest else { return }
        problem = nil
        test = .testing
        if kind == .ssh {
            ssh.takeApart()
            // First which computer this is, and only then a name and a
            // password. One that does not answer is the test's to report.
            if ssh.acceptedHostKey == nil, await ssh.ask(core) {
                test = .idle
                return
            }
        }
        let draft = draft()
        do {
            let run: any ConnectionTestRunProtocol
            if let editing {
                // The stored secret stands in when none is typed; nothing is
                // saved by testing.
                run = try await core.testConnectionEdit(id: editing.id, draft: draft)
            } else {
                run = try await core.testConnectionDraft(draft: draft)
            }
            self.run = run
            let report = try await run.wait()
            self.run = nil
            if kind == .webDav, pinnedCertificate == nil, report.failure?.isUntrustedCertificate == true,
                let certificate = await presentedCertificate()
            {
                test = .idle
                certificateToTrust = certificate
                return
            }
            if kind == .ssh, report.failure?.detail().code == SshCode.hostKeyChanged, await ssh.ask(core) {
                test = .idle
                return
            }
            testedDraft = draft
            test = .finished(report)
            shares = report.shares
        } catch {
            run = nil
            test = .idle
            let error = FerryError.from(error)
            if error.kind() != .cancelled { problem = Problem(error) }
        }
    }

    /// The certificate the server presents, as the core sees it. Nothing
    /// but the handshake goes to the server.
    private func presentedCertificate() async -> PresentedCertificate? {
        let address = trimmed(url)
        guard let host = URL(string: address)?.host(),
            let fetched = try? await core.fetchCertificate(url: address)
        else { return nil }
        return PresentedCertificate(host: host, fetched: fetched)
    }

    func cancelTest() {
        run?.cancel()
    }

    /// The user looked at the certificate and accepts it: pin it, and test.
    func trustCertificate() async {
        guard let certificate = certificateToTrust else { return }
        pinnedCertificate = certificate.fingerprint
        certificateToTrust = nil
        await runTest()
    }

    func declineCertificate() {
        certificateToTrust = nil
        problem = Problem(
            "The server's certificate was not accepted.",
            advice: "Nothing was sent to it. Compare the fingerprint with the one the server shows, then test again.")
    }

    /// Forgets a pinned certificate, so the next test shows the server's
    /// certificate again.
    func forgetCertificate() {
        pinnedCertificate = nil
        test = .idle
    }

    /// Looks up what uses a saved SMB connection, so that the form can say
    /// why its shares cannot be changed before anything is typed. The core
    /// refuses the change as well (`connection.smb.share.in-use`).
    func learnSharesUse() async {
        guard let editing, kind == .smb || kind == .ssh, !sharesUseKnown else { return }
        // Syncs' own folders too: each is a location on the connection.
        let locations = ((try? await core.locations()) ?? []).filter { $0.connectionId == editing.id }
        var found: SharesUse?
        for location in locations {
            guard let use = try? await core.locationUse(id: location.id), !use.removable else { continue }
            if use.syncsAsHub + use.syncTargets > 0 || use.vaults == 0 {
                found = .syncs
                break
            }
            found = .vault
        }
        sharesUse = found
        sharesUseKnown = true
        // Opened to choose one share, and it cannot be: as it was.
        if found != nil, case .smb(let smb) = editing.settings {
            sharesChoice = smbMode(settings: smb) == .oneShare ? .one : .all
            share = smb.share
        }
        if found != nil { ssh.resetStart() }
    }

    /// The server does not list its shares: name one instead.
    func chooseOneShare() {
        sharesChoice = .one
        test = .idle
    }

    /// Chooses one of the offered shares and tests again with it.
    func choose(share: ShareInfo) async {
        sharesChoice = .one
        self.share = share.name
        await runTest()
    }

    /// Fills the form from a server found on the network.
    func use(_ server: DiscoveredServer) {
        if kind == .ssh { ssh.address = server.host } else { host = server.host }
        if trimmed(name).isEmpty { name = server.name }
    }

    // MARK: Saving

    /// Saves the connection. A new one also gets its first location.
    func save(forLater: Bool = false) async {
        guard forLater ? canSaveForLater : canSave else { return }
        if sendsPasswordInTheClear, !acceptedPlainHTTP {
            asksAboutPlainHTTP = true
            return
        }
        isSaving = true
        defer { isSaving = false }
        problem = nil
        let draft = draft()
        do {
            if let editing {
                saved = try await core.updateConnection(id: editing.id, draft: draft)
            } else {
                let record = try await core.addConnection(draft: draft)
                do {
                    location = try await core.addLocation(
                        draft: LocationDraft(
                            name: draft.name, connectionId: record.id,
                            path: folder.trimmingCharacters(in: CharacterSet(charactersIn: "/ ")), bookmark: nil,
                            createFolder: false, probe: !forLater))
                } catch {
                    // A connection with nowhere to go is no use: take it back.
                    try? await core.removeConnection(id: record.id)
                    throw error
                }
                saved = record
            }
            secret = ""
            ssh.forgetSecrets()
            await session.refresh()
            // It answered a moment ago, when it was tested: let the list say so.
            if !forLater { await session.checkUnknownConnections() }
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    /// The user read the warning about `http://` and wants to go on.
    func acceptPlainHTTP(forLater: Bool = false) async {
        acceptedPlainHTTP = true
        asksAboutPlainHTTP = false
        await save(forLater: forLater)
    }

    // MARK: Helpers

    private func trimmed(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func optional(_ text: String) -> String? {
        let value = trimmed(text)
        return value.isEmpty ? nil : value
    }

    /// An `http://` or `https://` address with a host, or nothing.
    static func webAddress(_ text: String) -> URLComponents? {
        guard let components = URLComponents(string: text), let scheme = components.scheme?.lowercased(),
            scheme == "http" || scheme == "https", !(components.host ?? "").isEmpty
        else { return nil }
        return components
    }
}
