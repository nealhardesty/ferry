import FerryCore
import Foundation

/// A computer over SSH, forwarded to the generated `Core`.
extension LiveCore {
    func sshHostKey(host: String, port: UInt16) async throws -> SshHostKey {
        try await FerryCore.sshHostKey(host: host, port: port)
    }

    func sshMakeKey(comment: String) async throws -> SshKey {
        try FerryCore.sshMakeKey(comment: comment)
    }

    func sshReadKey(text: String, passphrase: String?) async throws -> SshKey {
        // Opening a key with a passphrase is slow on purpose. The actor is
        // not held up by it: other calls of the app go through here.
        try await Task.detached(priority: .userInitiated) {
            try FerryCore.sshReadKey(text: text, passphrase: passphrase)
        }.value
    }

    func sshFiles(connectionId: Int64) async throws -> SshFiles {
        try await running().sshFiles(connectionId: connectionId)
    }

    func acceptSshFiles(connectionId: Int64) async throws -> SshFiles {
        try await running().acceptSshFiles(connectionId: connectionId)
    }

    func terminalSupport(connectionId: Int64) async throws -> TerminalSupport {
        try await running().terminalSupport(connectionId: connectionId)
    }

    func openTerminal(connectionId: Int64, folder: String?, start: TerminalStart, size: TerminalSize) async throws
        -> any TerminalSessionProtocol
    {
        try await running().openTerminal(connectionId: connectionId, folder: folder, start: start, size: size)
    }
}
