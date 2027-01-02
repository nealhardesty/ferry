import FerryCore
import Foundation
import Testing
import UIKit

@testable import Ferry

extension SetupStores {
    /// OpenSSH in containers (`scripts/stores/compose.yml`).
    static let ssh: UInt16 = 11022
    /// Its UDP ports are not open, which is a firewall to mosh.
    static let sshNoUDP: UInt16 = 11023
    /// Has tmux, and no mosh.
    static let sshTmux: UInt16 = 11042
    static let sshFilesOnly: UInt16 = 11024
    /// Dropbear without an `sftp-server`.
    static let sshNoFiles: UInt16 = 11028
    static let sshUp = listening(on: ssh) && listening(on: sshFilesOnly)
}

/// A computer over SSH through the real core, against OpenSSH in a
/// container: the form, keys, files and the terminal's model. Skipped,
/// loudly, when the containers are not running (`make stores-up`).
@Suite(
    "A computer over SSH, against OpenSSH", .serialized,
    .enabled(if: SetupStores.sshUp, "no OpenSSH at 127.0.0.1:11022: make stores-up"))
@MainActor
struct SSHLiveTests {
    private func started() async throws -> SetupSession {
        let core = LiveCore()
        try await core.start()
        let session = SetupSession(core: core, services: .preview())
        await session.start()
        return session
    }

    private func until(_ what: String, seconds: Double = 30, _ holds: () -> Bool) async throws {
        let end = ContinuousClock.now + .seconds(seconds)
        while ContinuousClock.now < end {
            if holds() { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        Issue.record("still not: \(what)")
        throw CancellationError()
    }

    private func form(
        _ session: SetupSession, port: UInt16 = SetupStores.ssh, password: String = SetupStores.secret
    ) -> ConnectionFormModel {
        let model = ConnectionFormModel(session: session, kind: .ssh)
        model.ssh.address = "ferry@127.0.0.1:\(port)"
        model.secret = password
        return model
    }

    /// Adds the computer as a person does, and removes it after the work. Its
    /// terminal is over SSH alone unless a test asks for more.
    private func withComputer(
        port: UInt16 = SetupStores.ssh, terminal: SshTerminal = .plain,
        _ work: (SetupSession, ConnectionRecord, LocationRecord) async throws -> Void
    ) async throws {
        let session = try await started()
        let model = form(session, port: port)
        model.ssh.terminal = terminal
        await model.add()
        await model.trustComputer(try #require(model.ssh.question, "no fingerprint was shown"))
        let saved = try #require(
            model.saved, "\(String(describing: model.problem)) \(String(describing: model.report))")
        do {
            try await work(session, saved, try #require(model.location))
        } catch {
            await forget(session, saved.id)
            throw error
        }
        await forget(session, saved.id)
    }

    private func forget(_ session: SetupSession, _ connection: Int64) async {
        await session.refresh()
        for location in session.locations where location.connectionId == connection {
            try? await session.core.removeLocation(id: location.id)
        }
        try? await session.core.removeConnection(id: connection)
        await session.refresh()
    }

    private func terminal(
        _ session: SetupSession, _ connection: ConnectionRecord, _ location: LocationRecord, folder: String? = nil
    ) -> TerminalModel {
        let store = UserDefaults(suiteName: "ferry.tests.live")!
        let model = TerminalModel(
            core: session.core,
            place: TerminalPlace(
                connectionId: connection.id, locationId: location.id, name: location.name, folder: folder),
            chosen: { if case .ssh(let ssh) = connection.settings { ssh.terminal } else { .automatic } }(),
            store: store)
        model.laidOut(columns: 80, rows: 24)
        return model
    }

    private func type(_ text: String, in model: TerminalModel) { model.send([UInt8](text.utf8)) }

    /// Runs one command to its end and says what it printed.
    private func run(_ command: String, in model: TerminalModel) async throws {
        let mark = "done-\(UUID().uuidString.prefix(6))"
        // Put together by the shell, so that the echo of the line is no mark.
        type("\(command); printf '%s%s\\n' done -\(mark.dropFirst(5))\r", in: model)
        try await until("the end of \(command)") { model.surface.visibleText.contains("\n\(mark)") }
    }

    @Test func theFormLeadsToFilesAndATerminalInAFolder() async throws {
        try await withComputer { session, connection, location in
            let name = "ios \(UUID().uuidString.prefix(6)) it's"
            _ = try await session.core.createFolder(locationId: location.id, path: name)
            let text = Data("from an iPhone".utf8)
            _ = try await session.core.createFile(locationId: location.id, path: "\(name)/a.txt", content: text)
            #expect(try await session.core.readHead(locationId: location.id, path: "\(name)/a.txt", length: 64) == text)

            let model = terminal(session, connection, location, folder: name)
            try await until("open") { model.phase == .open }
            try await run("cat a.txt; pwd", in: model)
            #expect(model.surface.visibleText.contains("from an iPhone"))
            #expect(model.surface.visibleText.contains("/home/ferry/\(name)"))
            try await run("cd .. && rm -r '\(name.replacingOccurrences(of: "'", with: "'\\''"))'", in: model)
            type("exit 3\r", in: model)
            try await until("ended") { !model.isLive }
            #expect(model.phase == .ended(.init(status: 3)))
        }
    }

    @Test func aNewSizeReachesTheComputer() async throws {
        try await withComputer { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            try await run("stty size", in: model)
            #expect(model.surface.visibleText.contains("24 80"))
            model.laidOut(columns: 51, rows: 33)
            try await run("stty size", in: model)
            #expect(model.surface.visibleText.contains("33 51"))
            model.end()
        }
    }

    /// The key that Ferry makes, and the line that is pasted to add it.
    @Test func aKeyMadeHereOpensTheComputerOnceItsLineWasPasted() async throws {
        try await withComputer { session, connection, location in
            let model = ConnectionFormModel(session: session, kind: .ssh)
            model.ssh.address = "ferry@127.0.0.1:\(SetupStores.ssh)"
            await model.ssh.makeKey(session.core, device: "Test")
            model.ssh.signIn = .key
            let line = PublicKeyLine.command(try #require(model.ssh.publicKey))

            // Not known there yet: refused, in words, and nothing saved.
            await model.runTest()
            await model.trustComputer(try #require(model.ssh.question))
            #expect(model.report?.ok == false)
            #expect(model.report?.state == .needsSignIn)

            let shell = terminal(session, connection, location)
            try await until("open") { shell.phase == .open }
            try await run(line, in: shell)
            await model.add()
            let saved = try #require(model.saved, "\(String(describing: model.report))")
            let withKey = terminal(session, saved, try #require(model.location))
            try await until("open with the key") { withKey.phase == .open }
            try await run("echo in-with-a-key", in: withKey)
            withKey.end()
            try await run("sed -i '/ferry-Test/d' .ssh/authorized_keys", in: shell)
            shell.end()
            await forget(session, saved.id)
        }
    }

    @Test func aWrongPasswordIsToldApart() async throws {
        let session = try await started()
        let model = form(session, password: "not-the-password")
        await model.add()
        await model.trustComputer(try #require(model.ssh.question))
        #expect(model.report?.state == .needsSignIn)
        #expect(model.saved == nil)
    }

    /// Another container has another key: what a computer that was set up
    /// anew looks like.
    @Test func aChangedKeyStopsEverythingAndShowsBoth() async throws {
        try await withComputer { session, connection, location in
            guard case .ssh(let ssh) = connection.settings else { return }
            let moved = SshSettings(
                host: ssh.host, awayHost: nil, port: 11023, user: ssh.user, signIn: ssh.signIn,
                publicKey: nil, hostKey: ssh.hostKey, folder: nil, terminal: .plain)
            let changed = try await session.core.updateConnection(
                id: connection.id,
                draft: ConnectionDraft(name: connection.name, settings: .ssh(ssh: moved), secret: nil, accountId: nil))
            let model = terminal(session, changed, location)
            try await until("ended") { !model.isLive }
            guard case .ended(let ending) = model.phase else { return }
            #expect(ending.error?.code == SshCode.hostKeyChanged)
            await session.refresh()
            let record = try #require(session.connection(connection.id))
            #expect(record.needsFingerprint, "\(record.state) \(record.stateCode ?? "")")

            let form = ConnectionFormModel(session: session, editing: record)
            await form.checkComputer()
            let question = try #require(form.ssh.question)
            let known = try #require(ssh.hostKey)
            #expect(question.known?.fingerprint == sshFingerprint(publicKey: known))
            #expect(question.shown.fingerprint == sshFingerprint(publicKey: question.line))
            #expect(question.shown != question.known)
            await form.trustComputer(question)
            model.connectAgain()
            try await until("open once it was accepted") { model.phase == .open }
            model.end()
        }
    }

    @Test func aComputerWithFilesOnlySaysSo() async throws {
        try await withComputer(port: SetupStores.sshFilesOnly) { session, connection, location in
            #expect(try await session.core.terminalSupport(connectionId: connection.id).shell == false)
            let model = terminal(session, connection, location)
            try await until("ended") { !model.isLive }
            guard case .ended(let ending) = model.phase else { return }
            #expect(
                TerminalEndWords(ending).headline.key == "This computer allows files only, and no terminal.",
                "\(ending)")
        }
    }

    /// Nothing to browse, and still worth adding: the form says so at once
    /// and offers it, and the terminal works.
    @Test(.enabled(if: SetupStores.listening(on: SetupStores.sshNoFiles), "no Dropbear at 127.0.0.1:11028"))
    func aComputerWithoutFilesIsAddedForItsTerminal() async throws {
        let session = try await started()
        let model = form(session, port: SetupStores.sshNoFiles)
        await model.add()
        await model.trustComputer(try #require(model.ssh.question, "no fingerprint was shown"))
        #expect(model.saved == nil, "a computer without files was added without a word")
        #expect(
            model.report?.failure?.headline.key == "This computer allows a terminal only, and no files.",
            "\(String(describing: model.report))")
        #expect(model.hasTerminalOnly && model.canSaveForLater)
        await model.save(forLater: true)
        let saved = try #require(model.saved, "\(String(describing: model.problem))")
        do {
            let location = try #require(model.location)
            let shell = terminal(session, saved, location)
            try await until("open") { shell.phase == .open }
            try await run("echo in-$((40 + 2))", in: shell)
            #expect(shell.surface.visibleText.contains("in-42"))
            shell.end()
            // That it has no files says nothing bad about the sign-in.
            let state = try await session.core.connections().first { $0.id == saved.id }?.state
            #expect(state != .needsSignIn, "\(String(describing: state))")
            do {
                _ = try await session.core.createFolder(locationId: location.id, path: "ios")
                Issue.record("a folder was made on a computer without files")
            } catch {
                #expect(FerryError.from(error).detail().code == SshCode.noFiles)
            }
        } catch {
            await forget(session, saved.id)
            throw error
        }
        await forget(session, saved.id)
    }

    /// 20 MB of lines: all of it arrives, in order, and memory stays bounded.
    @Test func aFloodArrivesWhole() async throws {
        try await withComputer { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            let before = Self.footprint()
            let clock = ContinuousClock()
            let took = try await clock.measure {
                type("seq 1 2500000; printf '%s%s\\n' the -end\r", in: model)
                try await until("the end of the flood", seconds: 240) {
                    model.surface.visibleText.contains("\nthe-end")
                }
            }
            #expect(model.surface.visibleText.contains("2499999\n2500000\nthe-end"))
            let grown = Double(Self.footprint() - before) / 1_048_576
            print("ferry: 2.5 million lines took \(took), and memory grew by \(grown) MB")
            #expect(grown < 120)
            // And the shell still answers.
            try await run("echo after", in: model)
            model.end()
        }
    }

    /// Control-C reaches a program in the middle of a flood.
    @Test func controlCStopsAFlood() async throws {
        try await withComputer { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            type("yes\r", in: model)
            try await until("y") { model.surface.visibleText.contains("\ny\ny\ny") }
            model.tapControl(twice: false)
            model.type("c")
            try await until("^C") { model.surface.visibleText.contains("^C") }
            try await run("echo stopped", in: model)
            model.end()
        }
    }

    /// bash knows pasted text from typed: several lines go at once there,
    /// and none of them is carried out.
    @Test func severalLinesPastedIntoBashWaitForReturn() async throws {
        try await withComputer { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            try await until("a prompt") { model.surface.terminalStateSnapshot().bracketedPasteMode }
            model.paste("printf 'fir%s\\n' st\nprintf 'sec%s\\n' ond")
            #expect(model.question == nil)
            try await until("pasted") { model.surface.visibleText.contains("ond") }
            try await Task.sleep(for: .milliseconds(300))
            #expect(!model.surface.visibleText.contains("\nfirst"))
            type("\r", in: model)
            try await until("both") { model.surface.visibleText.contains("first\nsecond") }
            model.end()
        }
    }

    @Test func aProgramAsksForTheClipboardAndDoesNotGetIt() async throws {
        try await withComputer { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            UIPasteboard.general.string = "mine"
            type("printf '\\033]52;c;dGhlaXJz\\007'\r", in: model)
            try await until("asked") { model.question == .clipboard("theirs") }
            #expect(UIPasteboard.general.string == "mine")
            model.end()
        }
    }

    /// The computer's side of the line is ended, without a goodbye from the
    /// shell: the words, and Connect Again over a new connection.
    @Test func aLineThatWasCutIsSaidAndMadeAgain() async throws {
        try await withComputer { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            try await run("echo before-the-cut", in: model)
            // The server's process for this one connection: others use the
            // container too.
            type("kill -9 $PPID\r", in: model)
            try await until("ended") { !model.isLive }
            guard case .ended(let ending) = model.phase else { return }
            #expect(ending.error?.kind() == .unreachable, "\(ending)")
            #expect(TerminalEndWords(ending).headline.key == "The connection to the computer was lost.")
            model.connectAgain()
            try await until("open again") { model.phase == .open }
            try await run("echo after-the-cut", in: model)
            #expect(model.surface.visibleText.contains("before-the-cut"))
            model.end()
        }
    }

    // MARK: Over mosh

    private func withMosh(_ session: SetupSession, _ connection: ConnectionRecord) async throws -> ConnectionRecord {
        guard case .ssh(let ssh) = connection.settings else { return connection }
        let wanted = SshSettings(
            host: ssh.host, awayHost: nil, port: ssh.port, user: ssh.user, signIn: ssh.signIn, publicKey: nil,
            hostKey: ssh.hostKey, folder: nil, terminal: .mosh)
        return try await session.core.updateConnection(
            id: connection.id,
            draft: ConnectionDraft(name: connection.name, settings: .ssh(ssh: wanted), secret: nil, accountId: nil))
    }

    /// Opened over mosh, used, resized, left and come back to; the arrows,
    /// which need the view in application mode; a wish for the clipboard,
    /// which comes apart from the text; and its end.
    @Test func aTerminalOverMosh() async throws {
        try await withComputer { session, connection, location in
            #expect(try await session.core.terminalSupport(connectionId: connection.id).mosh)
            let over = try await withMosh(session, connection)
            let model = terminal(session, over, location)
            try await until("open") { model.phase == .open }
            try #require(model.note == nil, "not over mosh: \(String(describing: model.note))")
            try await run("echo over-mosh", in: model)
            model.laidOut(columns: 61, rows: 20)
            try await run("stty size", in: model)
            #expect(model.surface.visibleText.contains("20 61"))

            model.appIsBack()
            try await run("echo came-back", in: model)

            type("echo one-more", in: model)
            try await until("typed") { model.surface.visibleText.contains("echo one-more") }
            type("\u{3}", in: model)
            try await Task.sleep(for: .milliseconds(500))
            // The line before, by the key the view sends for Up.
            model.press(.up)
            try await until("the last command") { model.surface.visibleText.contains("came-back") }
            type("\u{3}", in: model)
            // The terminal there throws away what is typed right behind a
            // Control-C: waited for, as a person does.
            try await Task.sleep(for: .milliseconds(500))

            UIPasteboard.general.string = "mine"
            type("printf '\\033]52;c;dGhlaXJz\\007'\r", in: model)
            try await until("asked") { model.question == .clipboard("theirs") }
            #expect(UIPasteboard.general.string == "mine")
            model.answerClipboard("theirs", allow: false)

            type("exit\r", in: model)
            try await until("ended") { !model.isLive }
            guard case .ended(let ending) = model.phase else { return }
            #expect(ending.error == nil && !ending.whileAway)
            // Connect Again: what was there can be scrolled back to.
            model.connectAgain()
            try await until("open again") { model.phase == .open }
            try await run("echo second-time", in: model)
            model.end()
        }
    }

    /// UDP that does not get through: the same terminal over SSH, with one
    /// quiet line and no error.
    @Test func whereMoshDoesNotGetThroughItIsSSHAndSaidOnce() async throws {
        try await withComputer(port: SetupStores.sshNoUDP) { session, connection, location in
            let over = try await withMosh(session, connection)
            let model = terminal(session, over, location)
            try await until("open") { model.phase == .open }
            guard case .without(let codes)? = model.note, let why = codes.first else {
                Issue.record("nothing was said: \(String(describing: model.note))")
                return
            }
            #expect(why == "terminal.mosh.no-answer")
            #expect(errorWords(code: why) != nil)
            try await run("echo over-ssh", in: model)
            model.end()
        }
    }

    /// Over tmux: what runs goes on without the terminal, a finger scrolls
    /// back in it, and the sessions can be gone through.
    @Test func aTerminalOverTmuxGoesOn() async throws {
        try await withComputer(port: SetupStores.sshTmux, terminal: .automatic) { session, connection, location in
            let model = terminal(session, connection, location)
            try await until("open") { model.phase == .open }
            let first = try #require(model.details.session, "not over tmux: \(model.details)")
            #expect(model.carrier == "tmux · \(first.name)")
            type("for i in $(seq 300); do echo line-$i.; done; sleep 2; echo later-$((40+2))\r", in: model)
            try await until("lines") { model.surface.visibleText.contains("line-300.") }
            model.surface.scrolls?(200)
            try await until("lines from before") { model.surface.visibleText.contains("line-90.") }
            model.surface.scrolls?(-400)
            try await until("the end") { model.surface.visibleText.contains("line-300.") }
            model.end()

            try await Task.sleep(for: .seconds(3))
            let again = terminal(session, connection, location)
            try await until("open again") { again.phase == .open }
            #expect(again.details.session?.key == first.key)
            try await until("what it printed meanwhile") { again.surface.visibleText.contains("later-42") }

            again.newSession()
            try await until("another") { again.details.session.map { $0.key != first.key } ?? false }
            #expect(try await again.sessions().count >= 2)
            again.endShownSession()
            try await until("ended") { !again.isLive }
            #expect(!again.details.leftRunning)

            let last = terminal(session, connection, location)
            try await until("open") { last.phase == .open }
            last.switchTo(first.key)
            try await until("the first") { last.details.session?.key == first.key }
            last.endShownSession()
            try await until("ended") { !last.isLive }
        }
    }

    private static func footprint() -> Int64 {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        _ = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return Int64(info.phys_footprint)
    }
}
