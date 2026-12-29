import Foundation
import Synchronization

/// What the system says about a picked folder, reduced to what can be
/// told to somebody else: the *kind* of each answer and never the answer
/// (SPEC §8.1, §16.2). On a device an app's folder is not named the way
/// the simulator names it, and this is how a report shows what came back.
struct FolderFacts: Sendable, Equatable {
    /// Each question put to the system and what it gave.
    struct Answer: Sendable, Equatable {
        var question: String
        var value: String?
    }

    var path: String
    var before: [Answer]
    var after: [Answer]

    /// The names it gave, those with access open first.
    var names: [String?] { (after + before).map(\.value) }

    /// Asks everything public there is to ask. A URL keeps the answers it
    /// was given, so they are dropped before asking again.
    static func ask(_ url: URL) -> [Answer] {
        let values = try? url.resourceValues(forKeys: [.localizedNameKey])
        let cloud = try? url.resourceValues(forKeys: [.ubiquitousItemContainerDisplayNameKey])
        let promised = try? url.promisedItemResourceValues(forKeys: [.localizedNameKey])
        return [
            Answer(question: "localized name", value: values?.localizedName),
            Answer(question: "promised name", value: promised?.localizedName),
            Answer(question: "display name", value: FileManager.default.displayName(atPath: url.path)),
            Answer(question: "iCloud container", value: topOnly(cloud?.ubiquitousItemContainerDisplayName, url)),
        ]
    }

    /// The container's name is the app's, so it names the folder only when
    /// the folder is the top of the app's.
    private static func topOnly(_ name: String?, _ url: URL) -> String? {
        guard case .appInICloud(_, let below) = PickedPlace.of(url.path(percentEncoded: false)) else { return nil }
        return below.isEmpty ? name : nil
    }

    /// The report's line. No name in it.
    var line: String {
        func say(_ answers: [Answer]) -> String {
            answers.map { "\($0.question) \(Self.kind(of: $0.value, path: path))" }.joined(separator: ", ")
        }
        return "\(Self.shape(path)); before access: \(say(before)); with access: \(say(after))"
    }

    static func kind(of value: String?, path: String) -> String {
        guard let value, !value.isEmpty else { return "nothing" }
        if UUID(uuidString: value) != nil { return "an ID" }
        if value.contains("/") { return "a path" }
        if value == path.split(separator: "/").last.map(String.init) { return "as on disk" }
        if value == "Documents" { return "<documents>" }
        return "another name (\(value.count) letters)"
    }

    /// Where the folder is, in the system's own words and no others:
    /// `Containers > Data > Application > <id> > <documents>`. Below the
    /// top of a place every part is `<folder>`, also one that happens to
    /// be called what the system calls something, such as "Library".
    static func shape(_ path: String) -> String {
        let known = [
            "private": "private", "var": "var", "mobile": "mobile", "Containers": "Containers", "Data": "Data",
            "Shared": "Shared", "Application": "Application", "AppGroup": "AppGroup", "Library": "Library",
            "Documents": "<documents>", "Mobile Documents": "<iCloud>", "com~apple~CloudDocs": "<iCloud Drive>",
            "File Provider Storage": "File Provider Storage", "CloudStorage": "CloudStorage", "Volumes": "Volumes",
        ]
        let parts = path.split(separator: "/").map(String.init)
        let below =
            switch PickedPlace.of(path) {
            case .app(_, let below), .appInICloud(_, let below), .iCloudDrive(let below), .provider(_, let below): below
            case .elsewhere: ""
            }
        let top = parts.count - below.split(separator: "/").count
        var theirs = false
        return parts.enumerated().map { index, part in
            if index >= top || theirs { return "<folder>" }
            if let word = known[part] { return word }
            if UUID(uuidString: part) != nil { return "<id>" }
            if part.contains("~") { return "<container>" }
            theirs = true
            return "<folder>"
        }.joined(separator: " > ")
    }

    // MARK: Kept for the report

    private static let opened = Mutex<[String: String]>([:])
    private static let key = "FerryPickedFolders"

    /// A folder opened from its bookmark in this session.
    static func noteOpened(_ facts: FolderFacts) {
        opened.withLock { $0[facts.path] = facts.line }
    }

    /// A folder just picked: the picker's own URL may know more than a
    /// bookmark does, so the last four are kept across launches.
    static func notePicked(_ facts: FolderFacts, store: UserDefaults = .standard) {
        noteOpened(facts)
        store.set(Array((picked(store) + [facts.line]).suffix(4)), forKey: key)
    }

    static func opened(at path: String) -> String? { opened.withLock { $0[path] } }

    static func picked(_ store: UserDefaults = .standard) -> [String] { store.stringArray(forKey: key) ?? [] }
}
