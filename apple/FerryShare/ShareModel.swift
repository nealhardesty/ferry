import Foundation
import Observation
import UniformTypeIdentifiers

/// What the share sheet is doing: what it was given, where it is to go, and
/// how far the copying has got.
@MainActor
@Observable
final class ShareModel {
    enum Stage: Equatable {
        /// Choosing where to; nothing copied yet.
        case choosing
        case saving(done: Int, of: Int)
        case saved(count: Int)
        case failed(Problem)
    }

    enum Problem: Equatable {
        /// The build has no app group: nowhere to leave anything.
        case noInbox
        /// Nothing given could be saved as a file.
        case nothingToSave
        /// Some were saved and some were not.
        case partly(saved: Int, missed: Int)
        /// The device is full, or the copy failed some other way.
        case couldNotCopy
    }

    private(set) var stage: Stage = .choosing
    private(set) var places: [ShareInbox.Place] = []
    private(set) var count = 0
    /// What was given, in a few words: "3 pictures", "A link".
    private(set) var summary = Summary()
    /// `nil`: Ferry asks when it is next opened.
    var chosen: ShareInbox.Destination?

    var finish: () -> Void = {}
    var cancel: () -> Void = {}

    struct Summary: Equatable {
        var files = 0
        var pictures = 0
        var links = 0
        var texts = 0
    }

    private var providers: [NSItemProvider] = []
    private let container: URL?

    init(container: URL? = ShareInbox.container()) {
        self.container = container
    }

    func begin(with providers: [NSItemProvider]) {
        self.providers = providers
        count = providers.count
        var summary = Summary()
        for provider in providers {
            switch SharedKind(provider) {
            case .picture: summary.pictures += 1
            case .file: summary.files += 1
            case .link: summary.links += 1
            case .text: summary.texts += 1
            case nil: break
            }
        }
        self.summary = summary
        guard let container else {
            stage = .failed(.noInbox)
            return
        }
        if let offered = ShareInbox.readDestinations(in: container) {
            places = offered.places
            // The place used last time, when the app still offers it.
            if let last = offered.last, offered.places.contains(where: { $0.destination == last }) {
                chosen = last
            }
        }
    }

    /// Copies everything into the inbox and seals the parcel.
    func save() async {
        guard let container, case .choosing = stage else { return }
        let total = providers.count
        stage = .saving(done: 0, of: total)
        var draft: ShareInbox.Draft
        do {
            draft = try ShareInbox.begin(in: container)
        } catch {
            stage = .failed(.couldNotCopy)
            return
        }
        var missed = 0
        for (index, provider) in providers.enumerated() {
            do {
                try await SharedItemWriter.write(provider, into: &draft, at: Date())
            } catch {
                missed += 1
            }
            stage = .saving(done: index + 1, of: total)
        }
        do {
            guard let parcel = try ShareInbox.seal(draft, destination: chosen, in: container) else {
                stage = .failed(.nothingToSave)
                return
            }
            remember(chosen, in: container)
            let saved = parcel.manifest.items.count
            stage = missed == 0 ? .saved(count: saved) : .failed(.partly(saved: saved, missed: missed))
        } catch {
            ShareInbox.abandon(draft)
            stage = .failed(.couldNotCopy)
        }
    }

    private func remember(_ destination: ShareInbox.Destination?, in container: URL) {
        guard var offered = ShareInbox.readDestinations(in: container) else { return }
        offered.last = destination
        ShareInbox.writeDestinations(offered, in: container)
    }
}

/// What kind of thing another app handed over.
enum SharedKind {
    case picture
    case file
    case link
    case text

    init?(_ provider: NSItemProvider) {
        // A file on disk first: a picture from Photos is one, and so is a
        // web page saved from Safari's share sheet as a PDF.
        if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            self = provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) ? .picture : .file
        } else if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier)
            || provider.hasItemConformingToTypeIdentifier(UTType.movie.identifier)
        {
            self = .picture
        } else if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
            self = .link
        } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
            self = .text
        } else if provider.hasItemConformingToTypeIdentifier(UTType.data.identifier) {
            self = .file
        } else {
            return nil
        }
    }
}

/// Turns one shared thing into one file in a parcel. Files are copied on
/// disk and never read into memory: the extension's allowance is small and
/// a film is large.
enum SharedItemWriter {
    struct NotSaveable: Error {}

    static func write(_ provider: NSItemProvider, into draft: inout ShareInbox.Draft, at date: Date) async throws {
        guard let kind = SharedKind(provider) else { throw NotSaveable() }
        switch kind {
        case .link:
            let url = try await loadURL(provider)
            if url.isFileURL {
                try draft.add(fileAt: url, named: provider.suggestedName)
            } else {
                let name = provider.suggestedName ?? url.host() ?? ShareInbox.stampedName("Link", at: date)
                try draft.add(data: ShareInbox.webloc(for: url), named: name + ".webloc")
            }
        case .text:
            let text = try await loadText(provider)
            guard !text.isEmpty else { throw NotSaveable() }
            let name = provider.suggestedName ?? ShareInbox.stampedName("Shared text", at: date)
            try draft.add(data: Data(text.utf8), named: name.hasSuffix(".txt") ? name : name + ".txt")
        case .picture, .file:
            let type = preferredFileType(provider, kind: kind)
            let target = try draft.place(named: fileName(provider, type: type, kind: kind, at: date))
            do {
                try await copyFile(provider, type: type, to: target)
            } catch {
                draft.dropLast()
                throw error
            }
        }
    }

    /// The most particular type the provider has that is a file's content.
    static func preferredFileType(_ provider: NSItemProvider, kind: SharedKind) -> UTType {
        let registered = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        let wanted: UTType = kind == .picture ? .image : .data
        return registered.first { $0.conforms(to: wanted) || $0.conforms(to: .movie) }
            ?? registered.first { $0.conforms(to: .data) && $0 != .fileURL && $0 != .url } ?? .data
    }

    static func fileName(_ provider: NSItemProvider, type: UTType, kind: SharedKind, at date: Date) -> String {
        let fallback = ShareInbox.stampedName(kind == .picture ? "Picture" : "Shared file", at: date)
        var name = provider.suggestedName ?? fallback
        // Extensions are always shown (SPEC §17.4), so a name gets one.
        if (name as NSString).pathExtension.isEmpty, let ext = type.preferredFilenameExtension {
            name += "." + ext
        }
        return name
    }

    private static func copyFile(_ provider: NSItemProvider, type: UTType, to target: URL) async throws {
        try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
            // The file is only there until this block returns: copied inside it.
            _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, error in
                guard let url else {
                    done.resume(throwing: error ?? NotSaveable())
                    return
                }
                do {
                    try FileManager.default.copyItem(at: url, to: target)
                    done.resume()
                } catch {
                    done.resume(throwing: error)
                }
            }
        }
    }

    private static func loadURL(_ provider: NSItemProvider) async throws -> URL {
        try await withCheckedThrowingContinuation { done in
            _ = provider.loadObject(ofClass: URL.self) { url, error in
                if let url { done.resume(returning: url) } else { done.resume(throwing: error ?? NotSaveable()) }
            }
        }
    }

    private static func loadText(_ provider: NSItemProvider) async throws -> String {
        try await withCheckedThrowingContinuation { done in
            _ = provider.loadObject(ofClass: String.self) { text, error in
                if let text { done.resume(returning: text) } else { done.resume(throwing: error ?? NotSaveable()) }
            }
        }
    }
}
