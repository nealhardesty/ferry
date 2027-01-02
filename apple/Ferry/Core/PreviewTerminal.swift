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
        /// Its SFTP is gone, and its own commands work.
        static let otherWayHost = "old-nas.local"
        /// Has tmux, with sessions in it. The others have none.
        static let tmuxHost = "studio.local"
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

        func sshFiles(connectionId: Int64) async throws -> SshFiles {
            await setup.pause()
            let ssh = try ssh(connectionId)
            if ssh.host == PreviewTerminal.otherWayHost, ssh.files == .sftp {
                throw PreviewSetup.error(.unsupported, SshCode.filesAnotherWay)
            }
            return ssh.files ?? .sftp
        }

        func acceptSshFiles(connectionId: Int64) async throws -> SshFiles {
            await setup.pause()
            let ssh = try ssh(connectionId)
            guard ssh.host == PreviewTerminal.otherWayHost else { return ssh.files ?? .sftp }
            let changed = SshSettings(
                host: ssh.host, user: ssh.user, signIn: ssh.signIn, publicKey: ssh.publicKey, hostKey: ssh.hostKey,
                terminal: ssh.terminal, files: .commands)
            let tops = setup.change { state -> [Int64] in
                if let index = state.connections.firstIndex(where: { $0.id == connectionId }) {
                    let old = state.connections[index]
                    state.connections[index] = PreviewSetup.connection(
                        id: old.id, name: old.name, settings: .ssh(ssh: changed), state: old.state,
                        lastSuccess: old.lastSuccessMs, hasSecret: old.hasSecret)
                }
                return state.locations.filter { $0.connectionId == connectionId }.map(\.id)
            }
            for id in tops { world.fail(ItemPlace(locationId: id, path: ""), with: nil) }
            send(.definitionsChanged(what: .connections))
            return .commands
        }

        func terminalSupport(connectionId: Int64) async throws -> TerminalSupport {
            TerminalSupport(
                shell: true, mosh: false, tmux: try ssh(connectionId).host == PreviewTerminal.tmuxHost)
        }

        func openTerminal(
            connectionId: Int64, folder: String?, start: TerminalStart, size: FerryCore.TerminalSize
        ) async throws -> any TerminalSessionProtocol {
            let ssh = try ssh(connectionId)
            var failure: FerryError?
            if ssh.host == PreviewSetup.offlineHost {
                failure = PreviewSetup.error(.unreachable, "store.unreachable", message: "connection timed out")
            } else if ssh.host == PreviewTerminal.changedHost, ssh.hostKey != PreviewTerminal.newHostKey.key {
                failure = PreviewSetup.error(.auth, SshCode.hostKeyChanged)
            }
            let hasTmux = ssh.host == PreviewTerminal.tmuxHost
            let notUsed: [String] =
                switch ssh.terminal {
                case .automatic, .mosh: ["terminal.mosh.missing"] + (hasTmux ? [] : [SshCode.noTmux])
                case .tmux: hasTmux ? [] : [SshCode.noTmux]
                case .plain: []
                }
            return PreviewTerminalSession(
                user: ssh.user, host: ssh.host, folder: folder, size: size, failure: failure, notUsed: notUsed,
                tmux: hasTmux && ssh.terminal != .plain ? setup.tmux : nil, start: start, delay: setup.delay)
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
            var known = Known()
            var detailWatchers: [CheckedContinuation<TerminalDetails, Never>] = []
            /// How far a finger has scrolled back.
            var back = 0
        }

        /// `TerminalDetails`, to be changed.
        private struct Known {
            var way: TerminalWay?
            var notUsed: [String] = []
            var session: (key: String, name: String, openElsewhere: Bool, fits: Bool)?
            var notice: String?
            var leftRunning = false

            var details: TerminalDetails {
                TerminalDetails(
                    way: way, notUsed: notUsed,
                    session: session.map {
                        TerminalTmux(
                            key: $0.key, name: $0.name, openElsewhere: $0.openElsewhere, fits: $0.fits, canFit: true)
                    }, notice: notice, leftRunning: leftRunning)
            }
        }

        private let held: Mutex<State>
        private let prompt: String
        private let tmux: PreviewTmux?
        private let id = UUID()

        init(
            user: String = "sam", host: String = PreviewTerminal.host, folder: String? = nil,
            size: FerryCore.TerminalSize = FerryCore.TerminalSize(columns: 80, rows: 24), failure: FerryError? = nil,
            notUsed: [String] = [], tmux: PreviewTmux? = nil, start: TerminalStart = .goOn, delay: Duration = .zero
        ) {
            held = Mutex(State(size: size))
            self.tmux = tmux
            let name = host.split(separator: ".").first.map(String.init) ?? host
            let place = folder.map { $0.hasPrefix("/") ? $0 : "~/\($0)" } ?? "~"
            prompt = "\u{1b}[32m\(user)@\(name)\u{1b}[0m:\u{1b}[34m\(place)\u{1b}[0m$ "
            Task {
                if delay > .zero { try? await Task.sleep(for: delay) }
                if let failure { return self.finish(.ended(exitStatus: nil, error: failure)) }
                self.change {
                    $0.way = tmux == nil ? .ssh : .tmux
                    $0.notUsed = notUsed
                }
                if let tmux {
                    let (key, isNew) = tmux.choose(start, folder: folder, for: self.id)
                    if isNew { tmux.print("Welcome to \(name). Type help.\r\n" + self.prompt, in: key) }
                    if isNew, case .session = start { self.change { $0.notice = "terminal.tmux.was-gone" } }
                    self.show(key)
                    self.set(.open)
                } else {
                    self.set(.open)
                    self.write("Welcome to \(name). Type help.\r\n" + self.prompt)
                }
            }
        }

        var typed: Data { held.withLock { $0.typed } }
        var size: FerryCore.TerminalSize { held.withLock { $0.size } }

        func write(_ text: String) {
            if let tmux, let key = details().session?.key { tmux.print(text, in: key) }
            draw(text)
        }

        private func draw(_ text: String) {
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
            tmux?.leave(id)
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
        func nextClipboard() async -> String? { nil }
        func networkChanged() { if case .reconnecting = state() { comeBack() } }
        func end() { finish(.ended(exitStatus: nil, error: nil)) }
        func resize(size: FerryCore.TerminalSize) { held.withLock { $0.size = size } }

        // MARK: tmux

        func details() -> TerminalDetails { held.withLock { $0.known.details } }

        func nextDetails(known: TerminalDetails) async -> TerminalDetails {
            await withCheckedContinuation { continuation in
                let now = held.withLock { state -> TerminalDetails? in
                    if state.known.details != known { return state.known.details }
                    state.detailWatchers.append(continuation)
                    return nil
                }
                if let now { continuation.resume(returning: now) }
            }
        }

        private func change(_ work: (inout Known) -> Void) {
            let (new, watchers) = held.withLock { state in
                work(&state.known)
                defer { state.detailWatchers = [] }
                return (state.known.details, state.detailWatchers)
            }
            watchers.forEach { $0.resume(returning: new) }
        }

        func noticeWasRead() { change { $0.notice = nil } }

        private func show(_ key: String) {
            guard let tmux, let shown = tmux.show(key, for: id) else { return }
            change {
                $0.session = (key, shown.name, shown.elsewhere, !shown.elsewhere)
            }
            held.withLock { $0.back = 0 }
            draw("\u{1b}[?1049h\u{1b}[2J\u{1b}[H" + shown.printed)
        }

        private func comeBack() {
            guard case .reconnecting = state(), let key = details().session?.key else { return }
            show(key)
            set(.open)
        }

        func tmuxSessions() async throws -> [TerminalTmuxSession] { tmux?.list(for: id) ?? [] }

        func switchTo(key: String) async throws {
            guard tmux?.list(for: id).contains(where: { $0.key == key }) == true else {
                throw PreviewSetup.error(.notFound, "terminal.tmux.gone")
            }
            show(key)
        }

        func newSession() async throws {
            guard let tmux else { return }
            let (key, _) = tmux.choose(.new, folder: nil, for: id)
            tmux.print(prompt, in: key)
            show(key)
        }

        func endSession(key: String) async throws {
            tmux?.end(key)
            if details().session?.key == key { finish(.ended(exitStatus: 0, error: nil)) }
        }

        func fit(fit: Bool) async throws { change { $0.session?.fits = fit } }

        func scroll(lines: Int32) {
            guard tmux != nil else { return }
            let back = held.withLock { state in
                state.back = max(0, state.back + Int(lines))
                return state.back
            }
            draw("\u{1b}7\u{1b}[1;1H\u{1b}[7m\(back) lines back\u{1b}[0m\u{1b}[K\u{1b}8")
        }

        func appLeft() async {}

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
            case "drop" where tmux != nil:
                write(prompt)
                set(.reconnecting(sinceMs: Int64(Date().timeIntervalSince1970 * 1000), trying: true))
                Task {
                    try? await Task.sleep(for: .seconds(2))
                    self.comeBack()
                }
                return
            case "away" where tmux != nil:
                write(prompt)
                return set(.reconnecting(sinceMs: Int64(Date().timeIntervalSince1970 * 1000) - 60_000, trying: false))
            case "detach" where tmux != nil:
                write(prompt)
                change { $0.leftRunning = true }
                return finish(.ended(exitStatus: 0, error: nil))
            case "drop":
                return finish(
                    .ended(
                        exitStatus: nil,
                        error: PreviewSetup.error(.unreachable, "store.unreachable", message: "connection reset")))
            case "exit":
                if let key = details().session?.key { tmux?.end(key) }
                return finish(.ended(exitStatus: UInt32(rest) ?? 0, error: nil))
            case let other?: write("\(other): command not found\r\n")
            }
            write(prompt)
        }
    }

    /// tmux on the sample computer: sessions that keep what was printed in
    /// them. One was left, and another computer has one open.
    final class PreviewTmux: Sendable {
        struct Session {
            var key: String
            var name: String
            var printed: String
            var elsewhere = false
            var folder: String?
            var used: Int64
            var shownBy: UUID?
        }

        private struct State {
            var count: Int64 = 2
            var sessions = [
                Session(
                    key: "0.1", name: "build", printed: "make release\r\nstep 41 of 96\r\n$ ",
                    used: PreviewData.now - 600_000),
                Session(
                    key: "1.1", name: "logs", printed: "tail -f server.log\r\n", elsewhere: true,
                    used: PreviewData.now - 60_000),
            ]
        }

        private let held = Mutex(State())

        func choose(_ start: TerminalStart, folder: String?, for terminal: UUID) -> (String, isNew: Bool) {
            held.withLock { state in
                let free = state.sessions.filter { !$0.elsewhere && $0.shownBy == nil }.sorted { $0.used > $1.used }
                let found: Session? =
                    switch start {
                    case .goOn: free.first
                    case .inFolder: free.first { $0.folder != nil && $0.folder == folder }
                    case .session(let key): state.sessions.first { $0.key == key }
                    case .new: nil
                    }
                if let found { return (found.key, false) }
                let base = folder?.split(separator: "/").last.map { "ferry-\($0)" } ?? "ferry"
                var name = base
                var number = 2
                while state.sessions.contains(where: { $0.name == name }) {
                    name = "\(base)-\(number)"
                    number += 1
                }
                let key = "\(state.count).1"
                state.count += 1
                state.sessions.append(
                    Session(
                        key: key, name: name, printed: "", folder: folder ?? "", used: PreviewData.now + state.count,
                        shownBy: terminal))
                return (key, true)
            }
        }

        func show(_ key: String, for terminal: UUID) -> Session? {
            held.withLock { state in
                for index in state.sessions.indices {
                    if state.sessions[index].shownBy == terminal { state.sessions[index].shownBy = nil }
                }
                guard let index = state.sessions.firstIndex(where: { $0.key == key }) else { return nil }
                state.count += 1
                state.sessions[index].shownBy = terminal
                state.sessions[index].used = PreviewData.now + state.count
                return state.sessions[index]
            }
        }

        func leave(_ terminal: UUID) {
            held.withLock { state in
                for index in state.sessions.indices where state.sessions[index].shownBy == terminal {
                    state.sessions[index].shownBy = nil
                }
            }
        }

        func print(_ text: String, in key: String) {
            held.withLock { state in
                guard let index = state.sessions.firstIndex(where: { $0.key == key }) else { return }
                state.sessions[index].printed += text
            }
        }

        func end(_ key: String) { held.withLock { $0.sessions.removeAll { $0.key == key } } }

        func list(for terminal: UUID) -> [TerminalTmuxSession] {
            held.withLock { state in
                state.sessions.sorted { $0.used > $1.used }.map {
                    TerminalTmuxSession(
                        key: $0.key, name: $0.name, windows: $0.name == "logs" ? 3 : 1, usedMs: $0.used,
                        madeByFerry: $0.folder != nil,
                        openElsewhere: $0.elsewhere || ($0.shownBy != nil && $0.shownBy != terminal),
                        shownHere: $0.shownBy == terminal)
                }
            }
        }
    }
#endif
