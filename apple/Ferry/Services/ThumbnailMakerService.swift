import FerryCore
import Foundation
import ImageIO
import QuickLookThumbnailing
import Synchronization
import UIKit

/// Makes thumbnails for the core with the system's thumbnail service
/// (SPEC §9.6; ARCHITECTURE §9.2). The core decides when one is made,
/// keeps it, and evicts it; this only draws.
///
/// Three kinds of request (docs/handoff/core-gaps.md): a file on the
/// device, drawn by the system's service; a remote picture, for which the
/// core has fetched a temporary copy and gives its path the same way; and
/// a picture inside a vault, which arrives as bytes and is drawn in
/// memory, so nothing of it is ever written down (SPEC §10.5).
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
        if let source = request.sourceBytes {
            return Self.drawn(from: source, pixels: Int(request.pixels))
        }
        // Neither bytes nor a path: the core fetched nothing for this file.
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

    /// A picture drawn small from its bytes, answered as bytes. Nothing
    /// touches the disk: the bytes are a vault's.
    static func drawn(from source: Data, pixels: Int) -> ThumbnailImage? {
        let options: [CFString: Any] = [kCGImageSourceShouldCache: false]
        guard let image = CGImageSourceCreateWithData(source as CFData, options as CFDictionary) else { return nil }
        let wanted: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: max(pixels, 16),
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let small = CGImageSourceCreateThumbnailAtIndex(image, 0, wanted as CFDictionary) else { return nil }
        let opaque = [.none, .noneSkipFirst, .noneSkipLast].contains(small.alphaInfo)
        let picture = UIImage(cgImage: small)
        guard let data = opaque ? picture.jpegData(compressionQuality: 0.82) : picture.pngData() else { return nil }
        return ThumbnailImage(bytes: data, file: nil, extension: opaque ? "jpg" : "png")
    }
}
