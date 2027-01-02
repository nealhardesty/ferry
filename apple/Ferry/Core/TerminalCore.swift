import FerryCore
import Foundation

/// What a computer over SSH asks of the core (ARCHITECTURE §9.2): its host
/// key, keys to sign in with, the way to its files, and a terminal on it.
///
/// Its own protocol, composed into `CoreClient`, as the other halves are.
protocol TerminalCore: Sendable {
    /// Asks a computer for its key and hangs up: nothing of the person's is
    /// sent, not even the user name.
    func sshHostKey(host: String, port: UInt16) async throws -> SshHostKey
    /// Makes a key pair. The private half goes into a connection's secret
    /// and nowhere else.
    func sshMakeKey(comment: String) async throws -> SshKey
    /// Reads a private key that was made elsewhere.
    func sshReadKey(text: String, passphrase: String?) async throws -> SshKey
    /// How the files of this connection's computer are reached. Signs in if
    /// nothing has yet.
    func sshFiles(connectionId: Int64) async throws -> SshFiles
    /// A person's yes to `SshCode.isOtherWay`: from now on the way that
    /// works is used, and syncs on the connection begin with a first run.
    func acceptSshFiles(connectionId: Int64) async throws -> SshFiles
    /// What a terminal on this connection's computer can be.
    func terminalSupport(connectionId: Int64) async throws -> TerminalSupport
    /// Opens a terminal. Comes back at once, with the session connecting.
    /// - Parameters:
    ///   - folder: a path of the connection, as Browse has it.
    ///   - start: which session it shows where tmux carries it.
    func openTerminal(connectionId: Int64, folder: String?, start: TerminalStart, size: TerminalSize) async throws
        -> any TerminalSessionProtocol
}

/// The codes the screens of a computer over SSH know.
enum SshCode {
    static let hostKeyUnknown = "store.ssh.host-key.unknown"
    static let hostKeyChanged = "store.ssh.host-key.changed"
    static let encryption = "store.ssh.encryption"
    /// A way of signing in that the computer does not take, or more of them
    /// than one.
    static let signInMethod = "store.ssh.sign-in.method"
    static let signInMore = "store.ssh.sign-in.more"
    /// Files only, or a terminal only.
    static let noShell = "store.ssh.no-shell"
    static let noFiles = "store.ssh.no-files"
    /// The files are no longer given as before, and another way works.
    static let filesAnotherWay = "store.ssh.files-another-way"
    static let filesFailed = "store.ssh.files-failed"
    static let keyPassphrase = "connection.ssh.key.passphrase"
    static let keyWrongPassphrase = "connection.ssh.key.wrong-passphrase"
    static let keyUnreadable = "connection.ssh.key.unreadable"
    static let folderInUse = "connection.ssh.folder.in-use"
    static let noTerminal = "connection.terminal.unsupported"
    static let ended = "terminal.ended"
    static let noTmux = "terminal.tmux.missing"

    /// The computer's key was not accepted yet, or is another than the one
    /// that was: the way on is to compare it, never to sign in.
    static func isHostKey(_ code: String?) -> Bool { code == hostKeyUnknown || code == hostKeyChanged }

    /// Another way to the computer's files can be taken, once a person says
    /// so.
    static func isOtherWay(_ code: String?) -> Bool { code == filesAnotherWay || code == filesFailed }
}
