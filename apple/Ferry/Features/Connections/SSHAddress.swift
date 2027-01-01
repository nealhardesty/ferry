import CryptoKit
import FerryCore
import Foundation

/// The address of a computer as people type or paste it, taken apart:
/// `nas.local`, `sam@nas.local`, `sam@nas.local:2222`,
/// `ssh://sam@nas.local:2222`, `sftp://sam@nas.local/srv/files`, or the
/// whole command `ssh -p 2222 sam@nas.local`.
struct SSHAddress: Equatable, Sendable {
    var host = ""
    var user: String?
    var port: UInt16?
    /// The folder an `sftp://` address names.
    var folder: String?
    /// The address holds a password. It is not used: one typed in an address
    /// is shown on the screen and kept in the keyboard's memory.
    var hasPassword = false
    /// What follows the colon is not a port.
    var hasBadPort = false

    init(_ text: String) {
        var rest = text.trimmingCharacters(in: .whitespacesAndNewlines)
        rest = takeCommand(rest)

        var isWebForm = false
        if let scheme = rest.range(of: "://") {
            isWebForm = true
            let isFiles = rest[..<scheme.lowerBound].lowercased() == "sftp"
            rest = String(rest[scheme.upperBound...])
            if let slash = rest.firstIndex(of: "/") {
                let path = String(rest[slash...])
                rest = String(rest[..<slash])
                if isFiles, path != "/" { folder = path.removingPercentEncoding ?? path }
            }
        } else if let slash = rest.firstIndex(of: "/") {
            rest = String(rest[..<slash])
        }

        // The last @: a user name may hold one, a host never does.
        if let at = rest.lastIndex(of: "@") {
            var name = String(rest[..<at])
            rest = String(rest[rest.index(after: at)...])
            if isWebForm, let colon = name.firstIndex(of: ":") {
                hasPassword = true
                name = String(name[..<colon])
            }
            if isWebForm { name = name.removingPercentEncoding ?? name }
            if !name.isEmpty { user = name }
        }

        if rest.hasPrefix("["), let close = rest.firstIndex(of: "]") {
            host = String(rest[rest.index(after: rest.startIndex)..<close])
            let after = rest[rest.index(after: close)...]
            if after.hasPrefix(":") { take(port: after.dropFirst()) }
        } else if rest.count(where: { $0 == ":" }) == 1, let colon = rest.firstIndex(of: ":") {
            host = String(rest[..<colon])
            take(port: rest[rest.index(after: colon)...])
        } else {
            // None, or a bare IPv6 address.
            host = rest
        }
    }

    /// Whether the text says more than a host name.
    var saysMore: Bool { user != nil || port != nil || folder != nil || hasPassword }

    private mutating func take(port text: Substring) {
        guard !text.isEmpty else { return }
        if let number = UInt16(text), number > 0 { port = number } else { hasBadPort = true }
    }

    /// `ssh -p 2222 sam@host`: the host is the last word that is not an
    /// option. Anything else comes back as it was.
    private mutating func takeCommand(_ text: String) -> String {
        let words = text.split(separator: " ").map(String.init)
        guard words.count > 1, words[0] == "ssh" || words[0] == "sftp" else { return text }
        var target: String?
        var index = 1
        while index < words.count {
            let word = words[index]
            if word == "-p" || word == "-P" || word == "-l" {
                index += 1
                if index < words.count {
                    if word == "-l" { user = words[index] } else { take(port: words[index][...]) }
                }
            } else if !word.hasPrefix("-"), target == nil {
                target = word
            }
            index += 1
        }
        return target ?? text
    }
}

/// A host key as it is shown to compare (SPEC §8.12).
struct HostKeyShown: Equatable, Sendable {
    /// `SHA256:…`, as `ssh` and `ssh-keygen` show it.
    let fingerprint: String
    /// `ED25519`, `ECDSA`, `RSA`.
    let kind: String

    init(_ key: SshHostKey) {
        fingerprint = key.fingerprint
        kind = key.kind
    }

    /// From the line that was accepted, `ssh-ed25519 AAAA…`. The fingerprint
    /// is the SHA-256 of the key itself in base 64, without the padding.
    init?(line: String) {
        let parts = line.split(separator: " ")
        guard parts.count >= 2, let blob = Data(base64Encoded: String(parts[1])) else { return nil }
        let hash = Data(SHA256.hash(data: blob)).base64EncodedString()
        fingerprint = "SHA256:" + hash.trimmingCharacters(in: CharacterSet(charactersIn: "="))
        kind = Self.kind(of: String(parts[0]))
    }

    /// A key was accepted, and what is kept of it cannot be read: the
    /// computer's is another, and is never shown as the first.
    static let unreadable = HostKeyShown(fingerprint: "?", kind: "?")

    private init(fingerprint: String, kind: String) {
        self.fingerprint = fingerprint
        self.kind = kind
    }

    static func kind(of algorithm: String) -> String {
        if algorithm.contains("ed25519") { return "ED25519" }
        if algorithm.contains("ecdsa") { return "ECDSA" }
        if algorithm.contains("rsa") { return "RSA" }
        return algorithm
    }

    /// The fingerprint for the screen: it may be broken after any letter.
    /// Left to itself the system breaks it with a hyphen, which reads as
    /// one letter more.
    var breakable: String { fingerprint.map(String.init).joined(separator: "\u{200B}") }

    /// The fingerprint in short pieces, to compare by eye and to be read
    /// aloud: seven letters at a time, without the name of the sum.
    var pieces: [String] {
        let letters = Array(fingerprint.replacingOccurrences(of: "SHA256:", with: ""))
        return stride(from: 0, to: letters.count, by: 7).map { String(letters[$0..<min($0 + 7, letters.count)]) }
    }
}

/// The public half of a key, and the line that adds it to a computer.
enum PublicKeyLine {
    /// One line to paste into a terminal on the computer. It makes the
    /// folder if there is none, adds the key on a line of its own even when
    /// the file does not end with a new line, and sets the rights SSH
    /// insists on. Sound in sh, bash, zsh and fish.
    static func command(_ publicKey: String) -> String {
        // A comment can hold an apostrophe: “Sam's iPhone”.
        let quoted = "'" + publicKey.replacingOccurrences(of: "'", with: "") + "'"
        return "mkdir -p ~/.ssh && printf '\\n%s\\n' \(quoted) >> ~/.ssh/authorized_keys"
            + " && chmod 700 ~/.ssh && chmod 600 ~/.ssh/authorized_keys"
    }

    /// The comment a key made in Ferry carries, so that it can be told from
    /// others on the computer: `ferry-Sams-iPhone`.
    static func comment(device: String) -> String {
        let plain = device.folding(options: .diacriticInsensitive, locale: nil)
            .replacingOccurrences(of: "'", with: "").replacingOccurrences(of: "’", with: "")
        let words = plain.split { !($0.isASCII && ($0.isLetter || $0.isNumber)) }
        return (["ferry"] + words.map(String.init)).joined(separator: "-")
    }
}
