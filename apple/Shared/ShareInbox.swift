import Foundation

/// The share inbox (SPEC §19.1, §21.6): where the share extension leaves
/// what another app gave it, for Ferry to file the next time it is open.
///
/// Compiled into both the app and the extension, and nothing but
/// Foundation: the extension is a separate program with a small memory
/// allowance, and never links the core or opens the database.
///
/// On disk, inside the app group container:
///
///     Inbox/<uuid>/manifest.json     what, from when, and where to
///     Inbox/<uuid>/0/<name>          each item under its own number, so
///     Inbox/<uuid>/1/<name>          two with one name never collide
///     Inbox/.incoming-<uuid>/        a parcel still being written
///     ShareDestinations.json         the places the app offers the extension
///
/// A parcel is written under `.incoming-` and renamed into place when it
/// is whole, so the app never files half of one.
enum ShareInbox {
    static let groupIdentifier = "group.com.roadwaffle.ferry"
    static let folderName = "Inbox"
    static let incomingPrefix = ".incoming-"
    static let manifestName = "manifest.json"
    static let destinationsName = "ShareDestinations.json"
    /// A parcel being written that is older than this was abandoned: the
    /// extension was ended part-way.
    static let abandonedAfter: TimeInterval = 3600

    /// Where the user wants a parcel put.
    struct Destination: Codable, Equatable, Sendable {
        var locationId: Int64
        /// The folder inside the location. Empty: its top.
        var path: String
        /// What the extension showed for it, for the app to say back.
        var label: String
        /// The location's `placeNumber` when it was offered. The location
        /// may be led elsewhere before the app files this, and the folder
        /// chosen is then another one. Missing in what an older version
        /// wrote: the first place.
        var place: Int64?
    }

    struct Item: Codable, Equatable, Sendable {
        /// The item's folder inside the parcel: "0", "1", …
        var slot: String
        /// The name the file is to have.
        var name: String
    }

    /// What a parcel holds and where it is to go.
    struct Manifest: Codable, Equatable, Sendable {
        var version = 1
        var id: UUID
        var created: Date
        /// `nil`: Ferry asks when it is next open.
        var destination: Destination?
        var items: [Item]
    }

    /// A parcel as found in the inbox.
    struct Parcel: Equatable, Sendable, Identifiable {
        var manifest: Manifest
        var folder: URL
        var id: UUID { manifest.id }

        /// The files, in order, that are still there.
        var files: [URL] {
            manifest.items.map { folder.appendingPathComponent($0.slot).appendingPathComponent($0.name) }
                .filter { FileManager.default.fileExists(atPath: $0.path) }
        }
    }

    /// One place the extension can offer.
    struct Place: Codable, Equatable, Sendable, Identifiable {
        var locationId: Int64
        var path: String
        var name: String
        /// A line under the name: the location a favourite is in.
        var detail: String?
        var symbol: String
        var isFavourite: Bool
        /// As in `Destination`.
        var place: Int64?
        var id: String { "\(locationId):\(path)" }
        var destination: Destination {
            Destination(locationId: locationId, path: path, label: name, place: place)
        }
    }

    /// The places the app last offered.
    struct Destinations: Codable, Equatable, Sendable {
        var version = 1
        var written: Date
        var places: [Place]
        /// The place chosen last time, offered first.
        var last: Destination?
    }

    // MARK: Where

    /// The app group container. `nil` when the build has no app group: an
    /// unsigned build, or a test.
    static func container(_ fileManager: FileManager = .default) -> URL? {
        fileManager.containerURL(forSecurityApplicationGroupIdentifier: groupIdentifier)
    }

    static func inbox(in container: URL) -> URL {
        container.appendingPathComponent(folderName, isDirectory: true)
    }

    // MARK: Names

    /// A name that is safe as one path component, whatever another app
    /// called its item: no separators, no leading dot, not empty, not long.
    static func safeName(_ suggested: String?, fallback: String) -> String {
        var name = (suggested ?? "").precomposedStringWithCanonicalMapping
        name = String(
            name.map { character -> Character in
                if character == "/" || character == ":" || character == "\\" { return "-" }
                if character.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) {
                    return " "
                }
                return character
            })
        name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        while name.hasPrefix(".") { name.removeFirst() }
        if name.isEmpty { name = fallback }
        // 200 bytes leaves room for a conflict copy's suffix on any store.
        while name.utf8.count > 200 {
            let ext = (name as NSString).pathExtension
            var stem = (name as NSString).deletingPathExtension
            if stem.isEmpty { break }
            stem.removeLast()
            name = ext.isEmpty ? stem : stem + "." + ext
        }
        return name
    }

    /// "Shared text 2026-12-25 14.32": a name for something that came
    /// with none. Dots in the time, as conflict copies have (SPEC §6.7):
    /// a colon is not allowed in a name on every store.
    static func stampedName(_ what: String, at date: Date, timeZone: TimeZone = .current) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: date)
        return String(
            format: "%@ %04d-%02d-%02d %02d.%02d", what, parts.year ?? 0, parts.month ?? 0, parts.day ?? 0,
            parts.hour ?? 0, parts.minute ?? 0)
    }

    /// A link as a file the Files app and a Mac open: a `.webloc`.
    static func webloc(for url: URL) -> Data {
        let plist: [String: Any] = ["URL": url.absoluteString]
        return (try? PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)) ?? Data()
    }

    // MARK: Writing (the extension)

    /// A parcel being put together. Add items, then `seal`.
    struct Draft {
        let id: UUID
        let folder: URL
        private(set) var items: [Item] = []

        fileprivate init(id: UUID, folder: URL) {
            self.id = id
            self.folder = folder
        }

        /// Makes room for the next item and says where its file goes.
        mutating func place(named name: String) throws -> URL {
            let slot = "\(items.count)"
            let directory = folder.appendingPathComponent(slot, isDirectory: true)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            let safe = ShareInbox.safeName(name, fallback: "Shared item")
            items.append(Item(slot: slot, name: safe))
            return directory.appendingPathComponent(safe)
        }

        /// Takes back the last place: its file could not be written.
        mutating func dropLast() {
            guard let last = items.popLast() else { return }
            try? FileManager.default.removeItem(at: folder.appendingPathComponent(last.slot))
        }

        /// A file another app handed over: copied, never read into memory.
        mutating func add(fileAt source: URL, named name: String?) throws {
            let target = try place(named: name ?? source.lastPathComponent)
            do {
                try FileManager.default.copyItem(at: source, to: target)
            } catch {
                items.removeLast()
                throw error
            }
        }

        mutating func add(data: Data, named name: String) throws {
            let target = try place(named: name)
            do {
                try data.write(to: target, options: .atomic)
            } catch {
                items.removeLast()
                throw error
            }
        }
    }

    static func begin(in container: URL, id: UUID = UUID()) throws -> Draft {
        let folder = inbox(in: container).appendingPathComponent(incomingPrefix + id.uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return Draft(id: id, folder: folder)
    }

    /// Finishes a parcel: writes its manifest and moves it into place.
    /// A parcel with nothing in it is thrown away and `nil` is returned.
    @discardableResult
    static func seal(_ draft: Draft, destination: Destination?, in container: URL, now: Date = Date()) throws
        -> Parcel?
    {
        guard !draft.items.isEmpty else {
            try? FileManager.default.removeItem(at: draft.folder)
            return nil
        }
        let manifest = Manifest(id: draft.id, created: now, destination: destination, items: draft.items)
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        try encoder.encode(manifest).write(to: draft.folder.appendingPathComponent(manifestName), options: .atomic)
        let final = inbox(in: container).appendingPathComponent(draft.id.uuidString, isDirectory: true)
        try FileManager.default.moveItem(at: draft.folder, to: final)
        return Parcel(manifest: manifest, folder: final)
    }

    static func abandon(_ draft: Draft) {
        try? FileManager.default.removeItem(at: draft.folder)
    }

    // MARK: Reading (the app)

    /// Every whole parcel, oldest first. Parcels still being written are
    /// left alone; ones abandoned long ago, and folders that are not
    /// parcels, are removed.
    static func parcels(in container: URL, now: Date = Date()) -> [Parcel] {
        let fileManager = FileManager.default
        let inbox = inbox(in: container)
        guard
            let children = try? fileManager.contentsOfDirectory(
                at: inbox, includingPropertiesForKeys: [.contentModificationDateKey])
        else { return [] }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        var found: [Parcel] = []
        for child in children {
            let name = child.lastPathComponent
            if name.hasPrefix(incomingPrefix) {
                let changed = (try? child.resourceValues(forKeys: [.contentModificationDateKey]))?
                    .contentModificationDate
                if let changed, now.timeIntervalSince(changed) > abandonedAfter {
                    try? fileManager.removeItem(at: child)
                }
                continue
            }
            guard UUID(uuidString: name) != nil,
                let data = try? Data(contentsOf: child.appendingPathComponent(manifestName)),
                let manifest = try? decoder.decode(Manifest.self, from: data),
                manifest.version == 1, manifest.id.uuidString == name,
                // A manifest is data from outside the app: a slot or a
                // name that could climb out of the parcel is refused.
                manifest.items.allSatisfy({ isPlain($0.slot) && isPlain($0.name) })
            else {
                try? fileManager.removeItem(at: child)
                continue
            }
            let parcel = Parcel(manifest: manifest, folder: child)
            if parcel.files.isEmpty {
                try? fileManager.removeItem(at: child)
                continue
            }
            found.append(parcel)
        }
        return found.sorted { $0.manifest.created < $1.manifest.created }
    }

    private static func isPlain(_ component: String) -> Bool {
        !component.isEmpty && component != "." && component != ".." && !component.contains("/")
            && !component.contains("\0")
    }

    static func remove(_ parcel: Parcel) {
        try? FileManager.default.removeItem(at: parcel.folder)
    }

    // MARK: The places offered

    static func writeDestinations(_ destinations: Destinations?, in container: URL) {
        let url = container.appendingPathComponent(destinationsName)
        guard let destinations else {
            try? FileManager.default.removeItem(at: url)
            return
        }
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        try? encoder.encode(destinations).write(to: url, options: .atomic)
    }

    static func readDestinations(in container: URL) -> Destinations? {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        guard let data = try? Data(contentsOf: container.appendingPathComponent(destinationsName)),
            let destinations = try? decoder.decode(Destinations.self, from: data), destinations.version == 1
        else { return nil }
        return destinations
    }
}
