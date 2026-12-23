import FerryCore
import Foundation
import QuickLookThumbnailing
import Synchronization
import UIKit

/// Makes thumbnails for the core with the system's thumbnail service
/// (SPEC §9.6; ARCHITECTURE §9.2). The core decides when one is made,
/// keeps it, and evicts it; this only draws.
///
/// Device files only: a remote file has no local path, and its thumbnail
/// is later work (SPEC §9.6, phase 6), so the row shows a type icon.
final class ThumbnailMakerService: ThumbnailMaker {
    static let shared = ThumbnailMakerService()

    private static let installedOn = Mutex<ObjectIdentifier?>(nil)

    /// Hands the maker to a core, once for each core.
    static func install(on core: Core) {
        let id = ObjectIdentifier(core)
        let needed = installedOn.withLock { current -> Bool in
            if current == id { return false }
            current = id
            return true
        }
        if needed { core.setThumbnailMaker(maker: shared) }
    }

    func make(request: ThumbnailRequest) async throws -> ThumbnailImage? {
        guard let localPath = request.localPath else { return nil }
        let side = CGFloat(request.pixels)
        let wanted = QLThumbnailGenerator.Request(
            fileAt: URL(fileURLWithPath: localPath), size: CGSize(width: side, height: side), scale: 1,
            representationTypes: .thumbnail)
        // "This file has no thumbnail" is an answer, not a failure: the core
        // does not cache it and the row keeps its icon.
        guard let made = try? await QLThumbnailGenerator.shared.generateBestRepresentation(for: wanted) else {
            return nil
        }
        let image = made.uiImage
        let opaque = [.none, .noneSkipFirst, .noneSkipLast].contains(made.cgImage.alphaInfo)
        guard let data = opaque ? image.jpegData(compressionQuality: 0.82) : image.pngData() else { return nil }
        let ext = opaque ? "jpg" : "png"
        if request.memoryOnly {
            // Inside a vault: bytes only, nothing on disk (SPEC §10.5).
            return ThumbnailImage(bytes: data, file: nil, extension: ext)
        }
        let scratch = FileManager.default.temporaryDirectory.appending(path: "thumb-\(UUID().uuidString).\(ext)")
        do {
            try data.write(to: scratch)
        } catch {
            return ThumbnailImage(bytes: data, file: nil, extension: ext)
        }
        // The core moves the file into its cache.
        return ThumbnailImage(bytes: nil, file: scratch.path(percentEncoded: false), extension: ext)
    }
}
