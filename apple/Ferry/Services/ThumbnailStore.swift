import FerryCore
import ImageIO
import SwiftUI
import UIKit

/// Thumbnails for rows and cells: asks the core, decodes off the main
/// thread, and keeps the decoded pictures in memory while there is room.
///
/// A row asks from a `.task`, so scrolling it off screen cancels the wait,
/// and with it the core's request (SPEC §9.6: "Requests are cancelled as
/// rows scroll off screen").
@MainActor
final class ThumbnailStore {
    private let core: any BrowseCore
    private let cache = NSCache<NSString, UIImage>()

    init(core: any BrowseCore) {
        self.core = core
        // Decoded pictures only; the files themselves are the core's cache.
        cache.totalCostLimit = 48 * 1024 * 1024
    }

    /// `dots`: the side of the square a large one is cut down to fill, as
    /// the screen counts.
    static func key(_ item: BrowseItem, large: Bool, dots: Int = 0) -> String {
        "\(item.locationId)|\(item.path)|\(item.size ?? 0)|\(item.modifiedMs ?? 0)|\(item.version ?? "")|\(large)|\(large ? dots : 0)"
    }

    /// A picture already decoded, if there is one.
    func cached(_ item: BrowseItem, large: Bool, dots: Int = 0) -> UIImage? {
        cache.object(forKey: Self.key(item, large: large, dots: dots) as NSString)
    }

    /// The thumbnail of a row, or `nil` when it has none. `priority`:
    /// higher first; rows on screen ask with a higher one than rows nearby.
    ///
    /// Of a large one no more is kept than fills `dots`, the square it is
    /// shown in (0: all of it): whole it takes 3 MB, and a screen of them
    /// more than the room there is. Where there is no large one, as for a
    /// large photo on a server, the small one is shown.
    func image(for item: BrowseItem, large: Bool, dots: Int = 0, priority: Int32 = 10) async -> UIImage? {
        let key = Self.key(item, large: large, dots: dots) as NSString
        if let hit = cache.object(forKey: key) { return hit }
        let asked = [large, false].prefix(large ? 2 : 1)
        var found: ThumbnailRef?
        for size in asked where found == nil {
            do { found = try await core.thumbnail(item: item, large: size, priority: priority) } catch { return nil }
        }
        guard let found else { return nil }
        let image = await Self.decode(found, filling: large ? dots : 0)
        guard let image, !Task.isCancelled else { return image }
        cache.setObject(
            image, forKey: key, cost: Int(image.size.width * image.size.height * image.scale * image.scale * 4))
        return image
    }

    /// Which locations' stores make pictures of their own files, as the
    /// core last said, and when it said so.
    private var fromStore: [Int64: (has: Bool, asked: ContinuousClock.Instant)] = [:]

    /// Whether a row is worth asking the core about (SPEC §9.6).
    ///
    /// A picture, a film, a PDF, an office document: always. Any other file only where the
    /// store makes its own pictures (Google Drive has one for a document
    /// or a slide deck), which costs no download. Never a folder; never a
    /// damaged file, which must not be read; and never a file in iCloud
    /// that is not on this device, because making its picture would bring
    /// the whole file down for a row someone scrolled past.
    func wants(_ item: BrowseItem) async -> Bool {
        if item.kind == .folder || item.isDamaged { return false }
        if let cloud = item.cloud, cloud.content != .downloaded { return false }
        if FileKind(item).hasThumbnail { return true }
        let now = ContinuousClock.now
        // "No" is asked again after a while: it is also the answer of a
        // location that could not be opened just now.
        if let known = fromStore[item.locationId], known.has || now - known.asked < .seconds(60) {
            return known.has
        }
        let has = await core.storeHasThumbnails(locationId: item.locationId)
        fromStore[item.locationId] = (has, now)
        return has
    }

    /// Forgets every decoded picture: when a vault locks, nothing of its
    /// files stays in the app's memory either (SPEC §10.5).
    func forgetAll() {
        cache.removeAllObjects()
        fromStore = [:]
    }

    @concurrent
    private static func decode(_ found: ThumbnailRef, filling dots: Int) async -> UIImage? {
        if dots > 0, let image = filling(dots, from: found) { return image }
        let image: UIImage? =
            if let bytes = found.bytes {
                UIImage(data: bytes)
            } else if let path = found.path {
                UIImage(contentsOfFile: path)
            } else {
                nil
            }
        return await image?.byPreparingForDisplay() ?? image
    }

    /// The picture as small as it can be and still fill a square of that
    /// side; `nil` when it is no larger than that.
    nonisolated static func filling(_ dots: Int, from found: ThumbnailRef) -> UIImage? {
        let whole = [kCGImageSourceShouldCache: false] as CFDictionary
        let source: CGImageSource? =
            if let bytes = found.bytes {
                CGImageSourceCreateWithData(bytes as CFData, whole)
            } else if let path = found.path {
                CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, whole)
            } else {
                nil
            }
        guard let source,
            let about = CGImageSourceCopyPropertiesAtIndex(source, 0, whole) as? [CFString: Any],
            let width = about[kCGImagePropertyPixelWidth] as? Int,
            let height = about[kCGImagePropertyPixelHeight] as? Int, min(width, height) > dots
        else { return nil }
        let longest = (Double(dots) * Double(max(width, height)) / Double(min(width, height))).rounded(.up)
        let wanted: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: Int(longest),
            kCGImageSourceShouldCacheImmediately: true,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, wanted as CFDictionary).map { UIImage(cgImage: $0) }
    }
}
