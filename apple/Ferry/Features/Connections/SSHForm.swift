import FerryCore
import Observation
import SwiftUI

/// The half of the connection form that is about a computer over SSH
/// (SPEC §8.12, §16.2): its address, the key it shows, how to sign in, and
/// where its folders begin. `ConnectionFormModel` holds one and asks it.
///
/// The private half of a key is held here only between making or reading it
/// and saving the connection. It is in no property a view reads.
@MainActor
@Observable
final class SSHForm {
    /// Where the connection's folders begin.
    enum Start: Hashable, Sendable {
        case home
        case computer
        case folder
    }

    /// The fingerprint, waiting for the person's decision.
    struct Question: Identifiable, Equatable {
        let id = UUID()
        var host: String
        var shown: HostKeyShown
        /// What is kept when it is accepted.
        var line: String
        /// The key that was accepted before, when the computer now shows
        /// another.
        var known: HostKeyShown?
    }

    var address = ""
    var user = ""
    var port = "22"
    var away = ""
    var signIn: SshSignIn = .password
    var start: Start = .home
    var folder = ""
    var terminal = SshTerminal.automatic

    /// The public half of the key that is signed in with.
    private(set) var publicKey: String?
    /// The key of the computer that was accepted, and for which address.
    private(set) var hostKey: String?
    private var hostKeyFor = ""
    /// A key was made here just now: the computer does not know it yet.
    private(set) var madeHere = false
    private(set) var hasNewKey = false

    var question: Question?
    var asksPassphrase = false
    /// The passphrase that was typed did not open the key.
    private(set) var passphraseWasWrong = false
    private(set) var isReading = false
    var keyProblem: Problem?

    @ObservationIgnored private var privateKey: String?
    /// The key as it was given, for as long as its passphrase is asked for.
    @ObservationIgnored private var waiting: String?

    /// The saved settings, when a connection is being changed.
    private let saved: SshSettings?

    init(_ saved: SshSettings? = nil) {
        self.saved = saved
        guard let saved else { return }
        address = saved.host
        user = saved.user
        port = String(saved.port)
        away = saved.awayHost ?? ""
        signIn = saved.signIn
        publicKey = saved.publicKey
        hostKey = saved.hostKey
        terminal = saved.terminal
        resetStart()
    }

    /// Where folders begin, as it is saved: nothing typed changes it.
    func resetStart() {
        switch saved?.folder ?? "" {
        case "": (start, folder) = (.home, "")
        case "/": (start, folder) = (.computer, "")
        case let path: (start, folder) = (.folder, path)
        }
    }

    /// For the form's "has anything been typed".
    var fields: [String] {
        [address, user, port, away, "\(signIn)", "\(start)", folder, "\(terminal)", publicKey ?? ""]
    }

    // MARK: The address, taken apart

    private var parts: SSHAddress { SSHAddress(address) }
    var host: String { parts.host }
    /// What the address says counts over what the fields still hold.
    var effectiveUser: String { parts.user ?? user.trimmingCharacters(in: .whitespacesAndNewlines) }
    var effectivePort: UInt16? {
        parts.port ?? UInt16(port.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0 > 0 ? $0 : nil }
    }

    /// Puts what the address holds besides the host where it belongs. Done
    /// when the field is left, and not while somebody is typing in it.
    func takeApart() {
        let parts = parts
        guard parts.saysMore || parts.host != address, !parts.hasPassword, !parts.hasBadPort else { return }
        address = parts.host
        if let user = parts.user { self.user = user }
        if let port = parts.port { self.port = String(port) }
        if let path = parts.folder, saved == nil { (start, folder) = (.folder, path) }
    }

    /// What is still missing, in the order the form is filled.
    func missing(password: String) -> LocalizedStringResource? {
        let parts = parts
        if parts.hasPassword { return "Take the password out of the address and type it below." }
        if parts.host.isEmpty || parts.host.contains(" ") { return "Enter the computer's address." }
        if parts.hasBadPort || effectivePort == nil { return "The port is a number from 1 to 65535." }
        if effectiveUser.isEmpty { return "Enter the user name." }
        switch signIn {
        case .password:
            if password.isEmpty, !keepsSecret { return "Enter the password." }
        case .key:
            if !hasNewKey, !keepsSecret { return "Make a key, or choose one you have." }
        }
        if start == .folder, folder.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "Enter the folder, or begin at the home folder."
        }
        return nil
    }

    /// The stored password or key still fits how the form signs in.
    private var keepsSecret: Bool { saved?.signIn == signIn }
    /// Whether an empty password field means the stored one.
    var hasStoredPassword: Bool { saved?.signIn == .password }

    var settings: ConnectionSettings {
        let folder: String? =
            switch start {
            case .home: nil
            case .computer: "/"
            case .folder: self.folder.trimmingCharacters(in: .whitespacesAndNewlines)
            }
        let away = away.trimmingCharacters(in: .whitespacesAndNewlines)
        return .ssh(
            ssh: SshSettings(
                host: host, awayHost: away.isEmpty ? nil : SSHAddress(away).host, port: effectivePort ?? 22,
                user: effectiveUser, signIn: signIn, publicKey: signIn == .key ? publicKey : nil,
                hostKey: acceptedHostKey, folder: folder, terminal: terminal))
    }

    /// What goes to the Keychain. Nothing when what is there stays.
    func secret(password: String) -> String? {
        switch signIn {
        case .password: password.isEmpty ? nil : password
        case .key: privateKey
        }
    }

    // MARK: The computer's own key

    private var endpoint: String { "\(host.lowercased()):\(effectivePort ?? 22)" }

    /// The key that was accepted for this address. One that was accepted
    /// for an address since typed over is another computer's. A saved
    /// connection keeps its own: the same computer at a new address.
    var acceptedHostKey: String? {
        saved != nil || hostKeyFor == endpoint ? hostKey : nil
    }

    /// Asks the computer which key it has, at home or away, and puts the
    /// question up. False when it could not be asked.
    func ask(_ core: any CoreClient) async -> Bool {
        let port = effectivePort ?? 22
        var key = try? await core.sshHostKey(host: host, port: port)
        if key == nil {
            let away = SSHAddress(away).host
            if !away.isEmpty { key = try? await core.sshHostKey(host: away, port: port) }
        }
        guard let key else { return false }
        // The very key that is known: there is nothing to ask.
        guard key.key != acceptedHostKey else { return false }
        question = Question(
            host: host, shown: HostKeyShown(key), line: key.key,
            known: acceptedHostKey.map { HostKeyShown(line: $0) ?? .unreadable })
        return true
    }

    func trust(_ question: Question) {
        hostKey = question.line
        hostKeyFor = endpoint
        self.question = nil
    }

    // MARK: Keys

    func makeKey(_ core: any CoreClient, device: String) async {
        keyProblem = nil
        do {
            take(try await core.sshMakeKey(comment: PublicKeyLine.comment(device: device)), made: true)
        } catch {
            keyProblem = Problem(FerryError.from(error))
        }
    }

    /// Reads a key from a file's or the clipboard's text. The text is kept
    /// only if the key has a passphrase, until that is typed or given up.
    func read(_ text: String, _ core: any CoreClient) async {
        keyProblem = nil
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        // The mistake everybody makes once: id_ed25519.pub and not
        // id_ed25519.
        if trimmed.hasPrefix("ssh-") || trimmed.hasPrefix("ecdsa-") {
            keyProblem = Problem(
                "That is the public half of a key.",
                advice: "Ferry needs the private half: the file of the same name without .pub.")
            return
        }
        await read(text, passphrase: nil, core)
    }

    func read(passphrase: String, _ core: any CoreClient) async {
        guard let waiting else { return }
        await read(waiting, passphrase: passphrase, core)
    }

    private func read(_ text: String, passphrase: String?, _ core: any CoreClient) async {
        isReading = true
        defer { isReading = false }
        do {
            let key = try await core.sshReadKey(text: text, passphrase: passphrase)
            giveUpPassphrase()
            take(key, made: false)
        } catch {
            let error = FerryError.from(error)
            switch error.detail().code {
            case SshCode.keyPassphrase, SshCode.keyWrongPassphrase:
                waiting = text
                passphraseWasWrong = passphrase != nil
                asksPassphrase = true
            default:
                giveUpPassphrase()
                keyProblem = Problem(error)
            }
        }
    }

    func giveUpPassphrase() {
        waiting = nil
        asksPassphrase = false
        passphraseWasWrong = false
    }

    private func take(_ key: SshKey, made: Bool) {
        privateKey = key.privateKey
        publicKey = key.publicKey
        madeHere = made
        hasNewKey = true
        signIn = .key
    }

    /// Back to choosing a key. The one on the computer stays there.
    func useAnotherKey() {
        privateKey = nil
        publicKey = nil
        hasNewKey = false
        madeHere = false
    }

    /// The connection is saved: nothing secret stays.
    func forgetSecrets() {
        privateKey = nil
        giveUpPassphrase()
    }
}
