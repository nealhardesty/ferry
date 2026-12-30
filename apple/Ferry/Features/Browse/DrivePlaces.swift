import FerryCore
import Foundation

/// What is different in Browse about a location on Google Drive (SPEC
/// §8.5): documents that open on Google's page, and a trash of its own.
enum DrivePlaces {
    /// The locations that are on a Drive, a sync's own folder included.
    static func among(_ locations: [LocationRecord], connections: [ConnectionRecord]) -> Set<Int64> {
        let drives = Set(connections.filter { $0.kind == .googleDrive }.map(\.id))
        return Set(locations.filter { $0.connectionId.map(drives.contains) ?? false }.map(\.id))
    }

    /// A Google document or a shortcut has no content to read: Google's
    /// own page shows it. `nil` for anything else, and for a damaged item.
    static func page(of item: BrowseItem) -> URL? {
        guard item.kind == .other || item.kind == .link, !item.isDamaged, let id = item.storeId, !id.isEmpty
        else { return nil }
        var address = URLComponents()
        address.scheme = "https"
        address.host = "drive.google.com"
        address.path = "/open"
        address.queryItems = [URLQueryItem(name: "id", value: id)]
        return address.url
    }

    /// What the question before deleting says happens to it.
    static func deleteWords(count: Int, onDrive: Bool) -> LocalizedStringResource {
        guard onDrive else { return "This cannot be undone." }
        return count == 1
            ? "It goes to Google Drive's trash, which Google empties after 30 days."
            : "They go to Google Drive's trash, which Google empties after 30 days."
    }
}
