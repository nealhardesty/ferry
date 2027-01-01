#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The computer over SSH behind `PreviewCore`: its keys, and a shell
    /// that answers a few words. For previews and interface tests; nothing
    /// here speaks SSH, and a test that passes on it proves nothing about a
    /// real computer.
    enum PreviewTerminal {
        static let host = "mac-mini.local"
        /// The computer shows another key than the one that was accepted.
        static let changedHost = "rebuilt.local"
        /// The passphrase of the sample keys that have one.
        static let passphrase = "correct horse"

        static let hostKey = SshHostKey(
            key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIH6KyNBVVqYTFDGi2wIUVRHmdBq31KMEa4rXH3byxEzB",
            kind: "ED25519", fingerprint: "SHA256:JFTYNoH6mmpgm3DE6dBO3DS4s00h1FPrBZNkN4cvDXM")
        static let newHostKey = SshHostKey(
            key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJP4FBWGmpuijXWlG1gCMGfeJlBeLmQdv3qLsNMXapIx",
            kind: "ED25519", fingerprint: "SHA256:VsMNGpURy1jSTslD9hRekHkG6NobbJ9M0wr9Uk6iT+A")

        /// Made with `ssh-keygen`, as are the two above; their private
        /// halves were deleted at once.
        static let samplePublic =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILsDBk92VwpGh3bJF2sm0nxND5H6RSxbtQxM92jXGCKJ"
        static let key = SshKey(
            privateKey: "PREVIEW PRIVATE HALF", publicKey: samplePublic + " ferry",
            fingerprint: "SHA256:1l80oKXHOsN2FytkoKqU9XxGjrsl8GZlAIclMJzD/G4", kind: "ssh-ed25519")
    }

    extension PreviewCore {
        func sshHostKey(host: String, port: UInt16) async throws -> SshHostKey {
            await setup.pause()
            switch host {
            case PreviewSetup.offlineHost:
                throw PreviewSetup.error(.unreachable, "store.unreachable", message: "connection timed out")
            case PreviewTerminal.changedHost: return PreviewTerminal.newHostKey
            default: return PreviewTerminal.hostKey
            }
        }

        func sshMakeKey(comment: String) async throws -> SshKey {
            SshKey(
                privateKey: PreviewTerminal.key.privateKey,
                publicKey: "\(PreviewTerminal.samplePublic) \(comment)",
                fingerprint: PreviewTerminal.key.fingerprint, kind: PreviewTerminal.key.kind)
        }

        func sshReadKey(text: String, passphrase: String?) async throws -> SshKey {
            guard text.contains("PRIVATE") else {
                throw PreviewSetup.error(.unsupported, SshCode.keyUnreadable)
            }
            if text.contains("ENCRYPTED") {
                guard let passphrase else { throw PreviewSetup.error(.auth, SshCode.keyPassphrase) }
                guard passphrase == PreviewTerminal.passphrase else {
                    throw PreviewSetup.error(.auth, SshCode.keyWrongPassphrase)
                }
            }
            return PreviewTerminal.key
        }

        func terminalSupport(connectionId: Int64) async throws -> TerminalSupport {
            // The Mac mini has mosh, for the offer; the other does not.
            return TerminalSupport(shell: true, mosh: try ssh(connectionId).host == PreviewTerminal.host)
        }

        func openTerminal(connectionId: Int64, folder: String?, size: FerryCore.TerminalSize) async throws
            -> any TerminalSessionProtocol
        {
            let ssh = try ssh(connectionId)
            var failure: FerryError?
            if ssh.host == PreviewSetup.offlineHost {
                failure = PreviewSetup.error(.unreachable, "store.unreachable", message: "connection timed out")
            } else if ssh.host == PreviewTerminal.changedHost, ssh.hostKey != PreviewTerminal.newHostKey.key {
                failure = PreviewSetup.error(.auth, SshCode.hostKeyChanged)
            }
            return PreviewTerminalSession(
                user: ssh.user, host: ssh.host, folder: folder, size: size, failure: failure,
                withoutMosh: ssh.mosh ? "terminal.mosh.no-answer" : nil, delay: setup.delay)
        }

        private func ssh(_ connectionId: Int64) throws -> SshSettings {
            try setup.read { state in
                guard let record = state.connections.first(where: { $0.id == connectionId }) else {
                    throw PreviewSetup.error(.notFound, "connection.not-found")
                }
                guard case .ssh(let ssh) = record.settings else {
                    throw PreviewSetup.error(.unsupported, SshCode.noTerminal)
                }
                return ssh
            }
        }
    }

    /// A shell that is none: it echoes what is typed and knows the few words
    /// of `help`, each of which shows one thing a real computer can do to
    /// the screen.
    final class PreviewTerminalSession: TerminalSessionProtocol {
        private struct State {
            var output: [Data] = []
            var reader: CheckedContinuation<Data?, Never>?
            var state = FerryCore.TerminalState.connecting
            var watchers: [CheckedContinuation<FerryCore.TerminalState, Never>] = []
            var line = ""
            var size: FerryCore.TerminalSize
            /// Everything that was sent, for the unit tests.
            var typed = Data()
        }

        private let held: Mutex<State>
        private let prompt: String
        private let mosh: Bool
        private let withoutMosh: String?

        init(
            user: String = "sam", host: String = PreviewTerminal.host, folder: String? = nil,
            size: FerryCore.TerminalSize = FerryCore.TerminalSize(columns: 80, rows: 24), failure: FerryError? = nil,
            mosh: Bool = false,
            withoutMosh: String? = nil,
            delay: Duration = .zero
        ) {
            held = Mutex(State(size: size))
            self.mosh = mosh
            self.withoutMosh = withoutMosh
            let name = host.split(separator: ".").first.map(String.init) ?? host
            let place = folder.map { $0.hasPrefix("/") ? $0 : "~/\($0)" } ?? "~"
            prompt = "\u{1b}[32m\(user)@\(name)\u{1b}[0m:\u{1b}[34m\(place)\u{1b}[0m$ "
            Task {
                if delay > .zero { try? await Task.sleep(for: delay) }
                if let failure { return self.finish(.ended(exitStatus: nil, error: failure)) }
                self.set(.open)
                self.write("Welcome to \(name). Type help.\r\n" + self.prompt)
            }
        }

        var typed: Data { held.withLock { $0.typed } }
        var size: FerryCore.TerminalSize { held.withLock { $0.size } }

        func write(_ text: String) {
            let data = Data(text.utf8)
            let reader = held.withLock { state -> CheckedContinuation<Data?, Never>? in
                guard let reader = state.reader else {
                    state.output.append(data)
                    return nil
                }
                state.reader = nil
                return reader
            }
            reader?.resume(returning: data)
        }

        func set(_ new: FerryCore.TerminalState) {
            let watchers = held.withLock { state -> [CheckedContinuation<FerryCore.TerminalState, Never>] in
                if case .ended = state.state { return [] }
                state.state = new
                defer { state.watchers = [] }
                return state.watchers
            }
            watchers.forEach { $0.resume(returning: new) }
        }

        func finish(_ ending: FerryCore.TerminalState) {
            set(ending)
            let reader = held.withLock { state -> CheckedContinuation<Data?, Never>? in
                defer { state.reader = nil }
                return state.reader
            }
            reader?.resume(returning: nil)
        }

        private var isOver: Bool { if case .ended = held.withLock({ $0.state }) { true } else { false } }

        // MARK: TerminalSessionProtocol

        func nextOutput() async -> Data? {
            await withCheckedContinuation { continuation in
                let now = held.withLock { state -> Data?? in
                    if !state.output.isEmpty { return .some(state.output.removeFirst()) }
                    if case .ended = state.state { return .some(nil) }
                    state.reader = continuation
                    return nil
                }
                if let now { continuation.resume(returning: now) }
            }
        }

        func nextState(known: FerryCore.TerminalState) async -> FerryCore.TerminalState {
            await withCheckedContinuation { continuation in
                let now = held.withLock { state -> FerryCore.TerminalState? in
                    if state.state != known { return state.state }
                    if case .ended = known { return known }
                    state.watchers.append(continuation)
                    return nil
                }
                if let now { continuation.resume(returning: now) }
            }
        }

        func state() -> FerryCore.TerminalState { held.withLock { $0.state } }
        func overMosh() -> Bool { mosh }
        func notOverMosh() -> String? { withoutMosh }
        func nextClipboard() async -> String? { nil }
        func networkChanged() {}
        func end() { finish(.ended(exitStatus: nil, error: nil)) }
        func resize(size: FerryCore.TerminalSize) { held.withLock { $0.size = size } }

        func send(bytes: Data) async throws {
            if isOver { throw PreviewSetup.error(.conflict, SshCode.ended) }
            held.withLock { $0.typed.append(bytes) }
            // Heard from again, after `quiet`.
            if case .waiting = state() {
                set(.open)
                write(prompt)
            }
            for scalar in String(decoding: bytes, as: UTF8.self).unicodeScalars { take(scalar) }
        }

        private func take(_ scalar: Unicode.Scalar) {
            switch scalar {
            case "\r", "\n":
                let line = held.withLock { state -> String in
                    defer { state.line = "" }
                    return state.line
                }
                write("\r\n")
                run(line.trimmingCharacters(in: .whitespaces))
            case "\u{7f}":
                let had = held.withLock { state -> Bool in state.line.popLast() != nil }
                if had { write("\u{8} \u{8}") }
            case "\u{3}":
                held.withLock { $0.line = "" }
                write("^C\r\n" + prompt)
            case let other where other.value < 32:
                // As `cat -v` shows them, so that a test can see the key.
                write("^" + String(UnicodeScalar(UInt8(other.value + 64))))
            default:
                held.withLock { $0.line.unicodeScalars.append(scalar) }
                write(String(scalar))
            }
        }

        private func run(_ line: String) {
            let words = line.split(separator: " ", maxSplits: 1).map(String.init)
            let rest = words.count > 1 ? words[1] : ""
            switch words.first {
            case nil: break
            case "help": write("echo ls size title link copy brackets flood quiet drop exit\r\n")
            case "echo": write(rest + "\r\n")
            case "ls":
                write(
                    "\u{1b}[34mDocuments\u{1b}[0m  \u{1b}[34mProjects\u{1b}[0m  notes.md  \u{1b}[32mbuild.sh\u{1b}[0m\r\n"
                )
            case "size":
                let size = size
                write("\(size.columns) by \(size.rows)\r\n")
            case "title": write("\u{1b}]0;\(rest)\u{7}")
            case "link": write("https://example.com/build/412\r\n")
            case "copy": write("\u{1b}]52;c;\(Data(rest.utf8).base64EncodedString())\u{7}")
            case "brackets": write("\u{1b}[?2004h")
            case "flood": for number in 1...2_000 { write("line \(number)\r\n") }
            case "quiet":
                set(.waiting(sinceMs: Int64(Date().timeIntervalSince1970 * 1000) - 12_000))
                return
            case "drop":
                return finish(
                    .ended(
                        exitStatus: nil,
                        error: PreviewSetup.error(.unreachable, "store.unreachable", message: "connection reset")))
            case "exit": return finish(.ended(exitStatus: UInt32(rest) ?? 0, error: nil))
            case let other?: write("\(other): command not found\r\n")
            }
            write(prompt)
        }
    }
#endif
