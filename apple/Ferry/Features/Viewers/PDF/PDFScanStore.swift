import CryptoKit
import FerryCore
import Foundation

/// What was read in pages that are pictures is kept as a file for each
/// document, under a name that says nothing of it (SPEC §22.10).
enum PDFScanStore {
    private struct Kept: Codable {
        var stamp: String
        var pages: [Int: [PDFScanLine]]
    }

    /// Documents kept, the ones read last.
    static let most = 30

    static var folder: URL { URL.cachesDirectory.appending(path: "reading-text", directoryHint: .isDirectory) }

    static func url(_ place: ItemPlace, in folder: URL = Self.folder) -> URL {
        folder.appending(path: ReadingCaches.name(of: place) + ".json")
    }

    /// Nothing, if the file has changed since.
    @concurrent
    static func read(_ url: URL, stamp: String) async -> [Int: [PDFScanLine]]? {
        guard let data = try? Data(contentsOf: url), let kept = try? JSONDecoder().decode(Kept.self, from: data),
            kept.stamp == stamp
        else { return nil }
        return kept.pages
    }

    static func clear() {
        let folder = folder
        Task.detached { try? FileManager.default.removeItem(at: folder) }
    }

    @concurrent
    static func write(_ pages: [Int: [PDFScanLine]], to url: URL, stamp: String) async {
        guard !pages.isEmpty, let data = try? JSONEncoder().encode(Kept(stamp: stamp, pages: pages)) else { return }
        let files = FileManager.default
        let folder = url.deletingLastPathComponent()
        try? files.createDirectory(at: folder, withIntermediateDirectories: true)
        try? data.write(to: url, options: [.atomic, .completeFileProtection])
        let there =
            (try? files.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.contentModificationDateKey]))
            ?? []
        guard there.count > most else { return }
        func age(_ url: URL) -> Date {
            (try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
        }
        for old in there.sorted(by: { age($0) > age($1) }).dropFirst(most) { try? files.removeItem(at: old) }
    }
}

/// What the app itself keeps of documents, in its cache: the words read in
/// scans, and the pictures of Continue Reading. Nothing of it outlives the
/// document's place in the core, which goes when the document is moved into a
/// vault or deleted, or its location removed (SPEC §22.10).
enum ReadingCaches {
    static var folders: [URL] { [PDFScanStore.folder, ReadingPictures.folder] }

    /// The same document has the same name in both; it says nothing of it.
    static func name(of place: ItemPlace) -> String {
        SHA256.hash(data: Data("\(place.locationId)/\(place.path)".utf8))
            .map { String(format: "%02x", $0) }.joined()
    }

    /// Removes what is there of documents the core has no place for, and
    /// everything while Recents is off.
    @concurrent
    static func sweep(_ core: any CoreClient, in folders: [URL] = Self.folders) async {
        // Looked at first: what is written from here on is of a document
        // whose place may be younger than the core's answer.
        let there = folders.flatMap { folder in
            ((try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? [])
                .map { folder.appending(path: $0) }
        }
        guard !there.isEmpty else { return }
        var known: Set<String> = []
        if (try? await core.settingJSON(key: SettingKey.recentsEnabled.name)) != "false" {
            // Without an answer nothing is known to be gone.
            guard let documents = try? await core.readingDocuments() else { return }
            known = Set(documents.map { name(of: ItemPlace(locationId: $0.locationId, path: $0.path)) })
        }
        for file in there where !known.contains(file.deletingPathExtension().lastPathComponent) {
            try? FileManager.default.removeItem(at: file)
        }
    }

    /// Removes what is there of one document.
    @concurrent
    static func forget(_ place: ItemPlace, in folders: [URL] = Self.folders) async {
        let name = name(of: place)
        for folder in folders {
            for kind in ["json", "jpg"] {
                try? FileManager.default.removeItem(at: folder.appending(path: "\(name).\(kind)"))
            }
        }
    }

    /// Whether after this something may be there that has to go.
    static func isAsked(by event: Event) -> Bool {
        switch event {
        // Every move and deletion made in Ferry ends in the first.
        case .folderChanged, .definitionsChanged, .missed: true
        case .settingChanged(let key): key == SettingKey.recentsEnabled.name
        default: false
        }
    }

    /// Sweeps now and after every such event, until the core stops; a job
    /// that changes many folders is swept after now and then, and at its end.
    static func follow(_ events: AsyncStream<Event>, _ core: @escaping @Sendable () -> (any CoreClient)?) async {
        if let live = core() { await sweep(live) }
        let (wishes, wish) = AsyncStream.makeStream(of: Void.self, bufferingPolicy: .bufferingNewest(1))
        Task {
            for await _ in wishes {
                try? await Task.sleep(for: .milliseconds(300))
                guard let live = core() else { return }
                await sweep(live)
            }
        }
        for await event in events where isAsked(by: event) { wish.yield() }
        wish.finish()
    }
}
