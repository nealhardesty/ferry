import FerryCore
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

    static func key(_ item: BrowseItem, large: Bool) -> String {
        "\(item.locationId)|\(item.path)|\(item.size ?? 0)|\(item.modifiedMs ?? 0)|\(item.version ?? "")|\(large)"
    }

    /// A picture already decoded, if there is one.
    func cached(_ item: BrowseItem, large: Bool) -> UIImage? {
        cache.object(forKey: Self.key(item, large: large) as NSString)
    }

    /// The thumbnail of a row, or `nil` when it has none. `priority`:
    /// higher first; rows on screen ask with a higher one than rows nearby.
    func image(for item: BrowseItem, large: Bool, priority: Int32 = 10) async -> UIImage? {
        let key = Self.key(item, large: large) as NSString
        if let hit = cache.object(forKey: key) { return hit }
        guard let found = try? await core.thumbnail(item: item, large: large, priority: priority) else { return nil }
        let image = await Self.decode(found)
        guard let image, !Task.isCancelled else { return image }
        cache.setObject(
            image, forKey: key, cost: Int(image.size.width * image.size.height * image.scale * image.scale * 4))
        return image
    }

    /// Forgets every decoded picture: when a vault locks, nothing of its
    /// files stays in the app's memory either (SPEC §10.5).
    func forgetAll() {
        cache.removeAllObjects()
    }

    @concurrent
    private static func decode(_ found: ThumbnailRef) async -> UIImage? {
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
}
