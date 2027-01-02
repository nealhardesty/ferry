import FerryCore
import Foundation
import Testing

@testable import Ferry

/// A computer over SSH: its address, its fingerprint, its keys (SPEC §8.12).
/// Against the stand-in core; what a real computer does is not shown by it.
@Suite("An SSH address")
struct SSHAddressTests {
    @Test(
        arguments: [
            ("nas.local", "nas.local", nil, nil),
            ("  sam@nas.local ", "nas.local", "sam", nil),
            ("sam@nas.local:2222", "nas.local", "sam", 2222),
            ("nas.local:2222", "nas.local", nil, 2222),
            ("ssh://sam@nas.local:2222", "nas.local", "sam", 2222),
            ("SSH://nas.local/", "nas.local", nil, nil),
            ("192.168.1.4", "192.168.1.4", nil, nil),
            ("fe80::1", "fe80::1", nil, nil),
            ("[fd7a::1]:2222", "fd7a::1", nil, 2222),
            ("sam@[fd7a::1]", "fd7a::1", "sam", nil),
            ("sam@example.com@nas.local", "nas.local", "sam@example.com", nil),
            ("ssh sam@nas.local", "nas.local", "sam", nil),
            ("ssh -p 2222 sam@nas.local", "nas.local", "sam", 2222),
            ("ssh -l sam nas.local", "nas.local", "sam", nil),
        ] as [(String, String, String?, UInt16?)])
    func takenApart(text: String, host: String, user: String?, port: UInt16?) {
        let address = SSHAddress(text)
        #expect(address.host == host)
        #expect(address.user == user)
        #expect(address.port == port)
        #expect(!address.hasPassword && !address.hasBadPort)
    }

    @Test func anSFTPAddressNamesAFolder() {
        #expect(SSHAddress("sftp://sam@nas.local/srv/my%20files").folder == "/srv/my files")
        #expect(SSHAddress("sftp://sam@nas.local/").folder == nil)
        #expect(SSHAddress("ssh://sam@nas.local/srv").folder == nil)
    }

    @Test func aPasswordInTheAddressIsSeenAndNotUsed() {
        let address = SSHAddress("ssh://sam:secret@nas.local")
        #expect(address.hasPassword)
        #expect(address.user == "sam")
        #expect(address.host == "nas.local")
    }

    @Test(arguments: ["nas.local:0", "nas.local:70000", "nas.local:abc"])
    func aPortThatIsNone(text: String) { #expect(SSHAddress(text).hasBadPort) }

    /// A key made with `ssh-keygen` for the test, with what `ssh-keygen -lf`
    /// said of it.
    @Test func theFingerprintIsWhatSSHKeygenSays() throws {
        let shown = try #require(
            HostKeyShown(line: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIO/SBTOrIdbExXKzOnRqRd+QPKkbCHVkJyXP5yyuln++"))
        #expect(shown.fingerprint == "SHA256:oBduAAQM0KaZtqA/MY7DtRmvO9I6jmyu9GPArs5pc1s")
        #expect(shown.kind == "ED25519")
        #expect(shown.pieces.joined() == String(shown.fingerprint.dropFirst(7)))
        #expect(HostKeyShown(line: "nonsense") == nil)
    }

    @Test func theLineThatAddsAKeyIsSafeToPaste() {
        let line = PublicKeyLine.command("ssh-ed25519 AAAA ferry-it's; rm -rf ~")
        // Nothing of the key gets out of its quotes.
        #expect(line.count(where: { $0 == "'" }) == 4)
        #expect(line.contains("'ssh-ed25519 AAAA ferry-its; rm -rf ~'"))
        #expect(!line.contains("\n"))
        #expect(PublicKeyLine.comment(device: "Zoë’s iPhone (2)") == "ferry-Zoes-iPhone-2")
        #expect(PublicKeyLine.comment(device: "") == "ferry")
    }
}

@Suite("The form of a computer over SSH")
@MainActor
struct SSHFormTests {
    private func started() async -> SetupSession {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        let session = SetupSession(core: core, services: .preview())
        await session.start()
        return session
    }

    private func form(_ address: String, password: String = "sample") async -> ConnectionFormModel {
        let model = ConnectionFormModel(session: await started(), kind: .ssh)
        model.ssh.address = address
        model.secret = password
        return model
    }

    @Test func anAddressAUserAndAPasswordAreEnough() async {
        let model = ConnectionFormModel(session: await started(), kind: .ssh)
        #expect(model.missing?.key == "Enter the computer's address.")
        model.ssh.address = "mac-mini.local"
        #expect(model.missing?.key == "Enter the user name.")
        model.ssh.user = "sam"
        #expect(model.missing?.key == "Enter the password.")
        model.secret = "sample"
        #expect(model.missing == nil)
    }

    @Test func nothingIsSentBeforeTheFingerprintIsAccepted() async {
        let model = await form("sam@mac-mini.local")
        await model.add()
        #expect(model.ssh.question?.shown.fingerprint == PreviewTerminal.hostKey.fingerprint)
        #expect(model.ssh.question?.known == nil)
        #expect(model.saved == nil)
        #expect(model.report == nil)
        // The address was taken apart on the way.
        #expect(model.ssh.address == "mac-mini.local")
        #expect(model.ssh.user == "sam")
    }

    @Test func addGoesOnByItselfOnceItIsAccepted() async throws {
        let model = await form("sam@mac-mini.local")
        await model.add()
        await model.trustComputer(try #require(model.ssh.question))
        let saved = try #require(model.saved)
        guard case .ssh(let ssh) = saved.settings else {
            Issue.record("not SSH")
            return
        }
        #expect(ssh.hostKey == PreviewTerminal.hostKey.key)
        #expect(ssh.folder == nil && ssh.port == 22 && ssh.terminal == .automatic)
        #expect(model.secret.isEmpty)
        #expect(model.location != nil)
    }

    @Test func testAloneAddsNothing() async throws {
        let model = await form("sam@mac-mini.local")
        await model.runTest()
        await model.trustComputer(try #require(model.ssh.question))
        #expect(model.report?.ok == true)
        #expect(model.saved == nil)
    }

    @Test func declinedSaysThatNothingWasSent() async {
        let model = await form("sam@mac-mini.local")
        await model.add()
        model.declineComputer()
        #expect(model.ssh.question == nil)
        #expect(model.problem != nil)
        #expect(model.saved == nil)
    }

    /// A fingerprint is a computer's: another address asks again.
    @Test func anotherAddressIsAskedAboutAnew() async throws {
        let model = await form("sam@mac-mini.local")
        await model.runTest()
        await model.trustComputer(try #require(model.ssh.question))
        #expect(model.ssh.acceptedHostKey != nil)
        model.ssh.address = "other.local"
        #expect(model.ssh.acceptedHostKey == nil)
        model.ssh.address = "mac-mini.local"
        model.ssh.port = "2222"
        #expect(model.ssh.acceptedHostKey == nil)
    }

    @Test func aComputerThatIsAwayIsTheTestsToReport() async {
        let model = await form("sam@\(PreviewSetup.offlineHost)")
        await model.add()
        #expect(model.ssh.question == nil)
        #expect(model.report?.state == .unreachable)
        #expect(model.canSaveForLater)
    }

    @Test func aChangedKeyShowsBothAndSavesOnlyWhenAccepted() async throws {
        let session = await started()
        let record = try #require(session.connection(8))
        let model = ConnectionFormModel(session: session, editing: record)
        await model.checkComputer()
        let question = try #require(model.ssh.question)
        #expect(question.known == HostKeyShown(line: PreviewTerminal.hostKey.key))
        #expect(question.shown.fingerprint == PreviewTerminal.newHostKey.fingerprint)
        #expect(model.saved == nil)
        await model.trustComputer(question)
        guard case .ssh(let ssh)? = model.saved?.settings else {
            Issue.record("not SSH")
            return
        }
        #expect(ssh.hostKey == PreviewTerminal.newHostKey.key)
    }

    /// Where "Needs sign-in" would stand, a changed key says what it is, and
    /// the next step compares and never signs in.
    @Test func aChangedKeyIsNeverASignIn() async throws {
        let session = await started()
        let record = try #require(session.connection(8))
        #expect(record.needsFingerprint)
        #expect(
            ConnectionStateLabel.words(record.state, code: record.stateCode, lastSuccessMs: nil)
                == "Check its fingerprint")
        let error = PreviewSetup.error(.auth, SshCode.hostKeyChanged)
        #expect(
            ProblemStep.step(for: error, in: .init(connectionId: 8)) == .checkComputer(connectionId: 8))
        #expect(
            ProblemStep.step(for: PreviewSetup.error(.auth, "store.auth"), in: .init(connectionId: 7))
                == .signIn(connectionId: 7))
    }

    /// Nothing is taken without a yes, and the yes leads on: the files are
    /// there, and the way is kept with the connection.
    @Test func anotherWayToTheFilesIsAskedAboutAndThenTaken() async throws {
        let session = await started()
        let core = session.core
        func files() -> SshFiles? {
            guard case .ssh(let ssh)? = session.connection(32)?.settings else { return nil }
            return ssh.files
        }
        do {
            _ = try await core.sshFiles(connectionId: 32)
            Issue.record("the files were given as if nothing had changed")
        } catch {
            let error = FerryError.from(error)
            #expect(error.code == SshCode.filesAnotherWay)
            #expect(ProblemStep.step(for: error, in: .init(connectionId: 32)) == .otherWay(connectionId: 32))
            // Without the connection there is nothing to offer.
            #expect(ProblemStep.step(for: error, in: .init()) == nil)
            #expect(error.offlineReason.key.hasPrefix("This computer no longer gives"))
        }
        #expect(files() == .sftp)
        #expect(await OtherWay.take(32, in: session) == nil)
        #expect(files() == .commands)
        #expect(try await core.sshFiles(connectionId: 32) == .commands)
    }

    /// SFTP that does not start has the server's kind and its own words.
    @Test func anSFTPThatDoesNotStartOffersTheOtherWayToo() {
        let error = PreviewSetup.error(.unreachable, SshCode.filesFailed)
        let scene = ProblemStep.Scene(connectionId: 32, canRetry: true)
        #expect(ProblemStep.step(for: error, in: scene) == .otherWay(connectionId: 32))
        #expect(
            ConnectionStateLabel.words(.unreachable, code: error.code, lastSuccessMs: nil) == "Its SFTP did not start")
        #expect(error.headline.key == "This computer's SFTP did not start.")
        #expect(error.offlineReason.key.hasPrefix("This computer no longer gives"))
    }

    @Test func aKeyIsMadeAndOnlyItsPublicHalfIsShown() async {
        let model = await form("sam@mac-mini.local", password: "")
        model.ssh.signIn = .key
        #expect(model.missing?.key == "Make a key, or choose one you have.")
        await model.ssh.makeKey(PreviewCore(), device: "Test")
        #expect(model.missing == nil)
        #expect(model.ssh.publicKey?.hasSuffix("ferry-Test") == true)
        #expect(model.draft().secret == PreviewTerminal.key.privateKey)
        #expect(!model.ssh.fields.contains { $0.contains(PreviewTerminal.key.privateKey) })
        guard case .ssh(let ssh) = model.draft().settings else {
            Issue.record("not SSH")
            return
        }
        #expect(ssh.publicKey == model.ssh.publicKey)
        model.ssh.useAnotherKey()
        #expect(model.draft().secret == nil)
    }

    @Test func aKeyWithAPassphraseAsksForItAndForgetsIt() async {
        let form = SSHForm()
        let core = PreviewCore()
        await form.read("-----BEGIN ENCRYPTED " + "PRIVATE KEY-----", core)
        #expect(form.asksPassphrase && !form.passphraseWasWrong)
        await form.read(passphrase: "no", core)
        #expect(form.asksPassphrase && form.passphraseWasWrong)
        await form.read(passphrase: PreviewTerminal.passphrase, core)
        #expect(!form.asksPassphrase && form.hasNewKey)
        // What was given is gone: there is nothing left to open.
        form.useAnotherKey()
        await form.read(passphrase: PreviewTerminal.passphrase, core)
        #expect(!form.hasNewKey)
    }

    @Test func thePublicHalfIsNotTakenForAKey() async {
        let form = SSHForm()
        await form.read("ssh-ed25519 AAAA sam@mac", PreviewCore())
        #expect(form.keyProblem?.headline.key == "That is the public half of a key.")
        await form.read("a shopping list", PreviewCore())
        #expect(form.keyProblem?.error?.code == SshCode.keyUnreadable)
        #expect(!form.hasNewKey)
    }

    /// Changed from a key to a password, the stored key is no password.
    @Test func anotherWayToSignInNeedsItsOwnSecret() async throws {
        let session = await started()
        let model = ConnectionFormModel(session: session, editing: try #require(session.connection(7)))
        #expect(model.missing == nil)
        model.ssh.signIn = .password
        #expect(model.missing?.key == "Enter the password.")
    }

    @Test func whereItBegins() async {
        let model = await form("sam@mac-mini.local")
        func folder() -> String? { if case .ssh(let ssh) = model.draft().settings { ssh.folder } else { "?" } }
        #expect(folder() == nil)
        model.ssh.start = .computer
        #expect(folder() == "/")
        model.ssh.start = .folder
        #expect(model.missing != nil)
        model.ssh.folder = "/srv/files"
        #expect(folder() == "/srv/files")
    }

    @Test func aComputerFoundForBothIsListedOnceForEach() {
        func found(_ name: String, _ kind: ConnectionKind) -> DiscoveredServer {
            DiscoveredServer(name: name, host: "\(name).local", kind: kind)
        }
        let all = BonjourDiscovery.merged([
            [found("Mac", .ssh), found("Attic", .ssh)], [found("Mac", .smb)], [found("Mac", .ssh)],
        ])
        #expect(all == [found("Attic", .ssh), found("Mac", .smb), found("Mac", .ssh)])
    }

    /// iOS finds nothing of a type that Info.plist does not name.
    @Test func everyTypeLookedForIsDeclared() {
        let declared = Bundle.main.object(forInfoDictionaryKey: "NSBonjourServices") as? [String] ?? []
        #expect(Set(BonjourDiscovery.services.map(\.0)).isSubset(of: declared))
    }
}
