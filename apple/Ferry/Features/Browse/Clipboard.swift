import Foundation
import UIKit
import UniformTypeIdentifiers

/// Paste (SPEC §17.1): what the clipboard holds, brought into a folder as
/// files through the queue. A copied file keeps its name; a copied picture
/// or piece of text becomes a file named for what it is.
enum Clipboard {
    /// What one thing on the clipboard is pasted as.
    enum Kind: Equatable {
        /// A file another app copied: taken as it is, under its own name.
        case file
        case image(UTType)
        case text
        /// Nothing Ferry can make a file of.
        case nothing
    }

    /// Decides from the types a clipboard item offers. A file wins over a
    /// picture of it, a picture over its name as text.
    static func kind(of types: [UTType]) -> Kind {
        if types.contains(where: { $0.conforms(to: .fileURL) }) { return .file }
        if let image = types.first(where: { $0.conforms(to: .image) }) { return .image(image) }
        if types.contains(where: { $0.conforms(to: .text) || $0.conforms(to: .url) }) { return .text }
        // Data with a type of its own: a PDF, an archive, a film.
        if types.contains(where: { $0.conforms(to: .data) && !$0.isDynamic }) { return .file }
        return .nothing
    }

    /// A name for a pasted thing that has none, not taken in the folder:
    /// "Pasted Text.txt", then "Pasted Text 2.txt".
    static func name(base: String, extension ext: String, taken: Set<String>) -> String {
        var name = ext.isEmpty ? base : "\(base).\(ext)"
        var number = 2
        while taken.contains(name) {
            name = ext.isEmpty ? "\(base) \(number)" : "\(base) \(number).\(ext)"
            number += 1
        }
        return name
    }

    /// Whether there is anything to paste. Asking this shows no prompt.
    @MainActor static var hasSomething: Bool {
        let board = UIPasteboard.general
        return board.hasImages || board.hasStrings || board.hasURLs || board.numberOfItems > 0
    }

    /// The clipboard as files in a folder of their own, ready to import.
    /// Reading it is what makes the system ask "Allow Paste?".
    @MainActor
    static func files(taken: Set<String>) async -> [URL] {
        await files(from: UIPasteboard.general.itemProviders, taken: taken)
    }

    static func files(from providers: [NSItemProvider], taken: Set<String>) async -> [URL] {
        let folder = FileManager.default.temporaryDirectory.appending(
            path: "paste-\(UUID().uuidString)", directoryHint: .isDirectory)
        guard (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil
        else { return [] }
        var made: [URL] = []
        var used = taken
        func keep(_ data: Data, base: String, ext: String) {
            let name = name(base: base, extension: ext, taken: used)
            let url = folder.appending(path: name)
            if (try? data.write(to: url, options: .atomic)) != nil {
                used.insert(name)
                made.append(url)
            }
        }
        for provider in providers {
            let types = provider.registeredContentTypes
            switch kind(of: types) {
            case .file:
                let type = types.first { !$0.conforms(to: .fileURL) && $0.conforms(to: .data) } ?? .data
                if let copied = await copy(of: provider, as: type, into: folder, taken: used) {
                    used.insert(copied.lastPathComponent)
                    made.append(copied)
                }
            case .image(let type):
                if let data = await data(of: provider, as: type) {
                    keep(data, base: String(localized: "Pasted Image"), ext: type.preferredFilenameExtension ?? "png")
                }
            case .text:
                if let text = await string(of: provider) {
                    keep(Data(text.utf8), base: String(localized: "Pasted Text"), ext: "txt")
                }
            case .nothing:
                break
            }
        }
        return made
    }

    private static func data(of provider: NSItemProvider, as type: UTType) async -> Data? {
        await withCheckedContinuation { continuation in
            _ = provider.loadDataRepresentation(for: type) { data, _ in continuation.resume(returning: data) }
        }
    }

    private static func string(of provider: NSItemProvider) async -> String? {
        await withCheckedContinuation { continuation in
            if provider.canLoadObject(ofClass: String.self) {
                _ = provider.loadObject(ofClass: String.self) { text, _ in continuation.resume(returning: text) }
            } else if provider.canLoadObject(ofClass: URL.self) {
                _ = provider.loadObject(ofClass: URL.self) { url, _ in
                    continuation.resume(returning: url?.absoluteString)
                }
            } else {
                continuation.resume(returning: nil)
            }
        }
    }

    /// The system's copy of a pasted file goes when its callback returns:
    /// it is copied into our folder first, under a name that is free.
    private static func copy(of provider: NSItemProvider, as type: UTType, into folder: URL, taken: Set<String>) async
        -> URL?
    {
        let suggested = provider.suggestedName
        return await withCheckedContinuation { continuation in
            _ = provider.loadFileRepresentation(for: type) { url, _, _ in
                guard let url else {
                    continuation.resume(returning: nil)
                    return
                }
                var base = url.deletingPathExtension().lastPathComponent
                var ext = url.pathExtension
                if let suggested, !suggested.isEmpty {
                    let asked = URL(filePath: suggested)
                    base = asked.deletingPathExtension().lastPathComponent
                    if !asked.pathExtension.isEmpty { ext = asked.pathExtension }
                }
                let kept = folder.appending(path: name(base: base, extension: ext, taken: taken))
                let copied = (try? FileManager.default.copyItem(at: url, to: kept)) != nil
                continuation.resume(returning: copied ? kept : nil)
            }
        }
    }
}
