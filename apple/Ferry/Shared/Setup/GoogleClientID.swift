import Foundation

/// A Google OAuth client ID, recognised wherever it turns up (SPEC §8.5,
/// D-10): typed, pasted among other text, as the reversed address scheme
/// the console also shows, in the `.plist` Google offers for an iOS
/// client, or in a `ferry://google-client?id=…` link or QR code.
///
/// Google publishes no grammar for one. Its own examples are a project
/// number, a hyphen, a run of lower-case letters and digits, and
/// `.apps.googleusercontent.com`; this accepts that shape without fixing
/// either length. Recognising one says nothing about whether Google will
/// accept it: only the sign-in does.
///
/// A client ID is not a password, but it is the user's own: it is never
/// logged, never put in the diagnostic report, and shown masked.
struct GoogleClientID: Equatable, Hashable, Sendable {
    static let suffix = ".apps.googleusercontent.com"
    static let reversedPrefix = "com.googleusercontent.apps."

    /// The number of the Google Cloud project the client belongs to.
    let projectNumber: String
    /// What follows the hyphen, up to the suffix.
    let key: String

    /// The whole ID, as Google's sign-in wants it.
    var value: String { "\(projectNumber)-\(key)\(Self.suffix)" }

    /// The scheme Google sends the browser back on.
    var reversed: String { "\(Self.reversedPrefix)\(projectNumber)-\(key)" }

    /// For showing: the project number whole, since the console shows it
    /// too and it tells two clients apart, and the rest reduced to its
    /// ends.
    var masked: String {
        let shown = key.count > 8 ? "\(key.prefix(4))…\(key.suffix(4))" : "…"
        return "\(projectNumber)-\(shown)\(Self.suffix)"
    }

    // MARK: Finding one

    // Made when asked for: a regular expression is not `Sendable`, so it
    // cannot be a stored static.
    private static var plain: Regex<(Substring, Substring, Substring)> {
        /([0-9]{6,})-([a-z0-9_]{8,})\.apps\.googleusercontent\.com/
    }
    private static var backwards: Regex<(Substring, Substring, Substring)> {
        /com\.googleusercontent\.apps\.([0-9]{6,})-([a-z0-9_]{8,})/
    }

    /// The first client ID anywhere in a text, in either spelling.
    init?(in text: String) {
        // Lower case throughout: a keyboard may have capitalised a paste.
        let text = text.lowercased()
        if let found = text.firstMatch(of: Self.plain) {
            projectNumber = String(found.1)
            key = String(found.2)
        } else if let found = text.firstMatch(of: Self.backwards) {
            projectNumber = String(found.1)
            key = String(found.2)
        } else {
            return nil
        }
    }

    /// The text is a client ID and nothing else, but for space around it.
    init?(exactly text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let found = GoogleClientID(in: trimmed), !trimmed.contains(where: \.isWhitespace),
            trimmed.lowercased() == found.value || trimmed.lowercased() == found.reversed
        else { return nil }
        self = found
    }

    /// From the property list Google offers for an iOS client: `CLIENT_ID`
    /// first, then `REVERSED_CLIENT_ID`, then any text in it at all, since
    /// no page of Google's promises the keys.
    init?(plist data: Data) {
        guard data.count <= Self.largestFile,
            let read = try? PropertyListSerialization.propertyList(from: data, options: [], format: nil)
        else { return nil }
        if let keyed = read as? [String: Any] {
            for name in ["CLIENT_ID", "REVERSED_CLIENT_ID"] {
                if let text = keyed[name] as? String, let found = GoogleClientID(in: text) {
                    self = found
                    return
                }
            }
        }
        guard let found = Self.strings(in: read).lazy.compactMap({ GoogleClientID(in: $0) }).first else { return nil }
        self = found
    }

    /// From a file that may hold one: a property list, or any small text
    /// (the JSON Google offers for other kinds of client, a note).
    init?(file data: Data) {
        if let found = GoogleClientID(plist: data) {
            self = found
            return
        }
        guard data.count <= Self.largestFile, let text = String(data: data, encoding: .utf8),
            let found = GoogleClientID(in: text)
        else { return nil }
        self = found
    }

    /// From `ferry://google-client?id=…` (SPEC §21.3). The link only
    /// carries the ID into the wizard; nothing is signed in or saved until
    /// the user says so there.
    init?(link url: URL) {
        guard url.scheme?.lowercased() == "ferry", url.host()?.lowercased() == Self.linkHost,
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
            let text = items.first(where: { $0.name == "id" })?.value, let found = GoogleClientID(in: text)
        else { return nil }
        self = found
    }

    /// From what a QR code said: the link above, or the ID itself.
    init?(scanned text: String) {
        if let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
            let found = GoogleClientID(link: url)
        {
            self = found
        } else if let found = GoogleClientID(in: text) {
            self = found
        } else {
            return nil
        }
    }

    /// How the link begins. Written out whole: `make ios-release-check`
    /// looks for it in the binary, and a literal of fifteen bytes or fewer
    /// is kept inside an instruction, where nothing can find it.
    static let linkStart = "ferry://google-client"
    static let linkHost = String(linkStart.dropFirst("ferry://".count))

    /// The link that hands this ID to Ferry on another device.
    var link: URL? {
        var parts = URLComponents()
        parts.scheme = "ferry"
        parts.host = Self.linkHost
        parts.queryItems = [URLQueryItem(name: "id", value: value)]
        return parts.url
    }

    /// Whether a file's name looks like the one Google gives the download:
    /// `client_<id>.apps.googleusercontent.com.plist`. A hint for where to
    /// look, never proof.
    static func looksLikeDownload(named name: String) -> Bool {
        let name = name.lowercased()
        return name.hasSuffix(".plist") && (name.hasPrefix("client_") || name.contains("googleusercontent"))
    }

    /// Nothing Google offers is near this size; a larger file is not read.
    private static let largestFile = 256 * 1024

    private static func strings(in value: Any) -> [String] {
        switch value {
        case let text as String: [text]
        case let list as [Any]: list.flatMap(strings(in:))
        case let keyed as [String: Any]: keyed.keys.sorted().flatMap { strings(in: keyed[$0] as Any) }
        default: []
        }
    }
}
