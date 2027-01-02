import Foundation

/// Links into the app (SPEC §21.3). **A link only navigates**: it can come
/// from anywhere, so nothing here changes a file or a setting. The one
/// link that would, `ferry://sync/<id>/run`, opens the sync and asks.
enum FerryLink {
    static let scheme = "ferry"

    /// A file opened in Ferry from another app (SPEC §19.2: Ferry declares
    /// a property list, and a file protected with age). A property list is
    /// read for a Google client ID and for nothing else, and is neither
    /// copied nor kept. A backup is copied to the temporary files, and
    /// shown before anything is done with it.
    static func fileDestination(for url: URL) -> AppDestination? {
        if BackupFolder.looksLikeBackup(url.lastPathComponent) {
            return (try? BackupFolder.fetch(url)).map { .restore($0) }
        }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe), let found = GoogleClientID(file: data)
        else { return .noClientID }
        return .driveSetup(found)
    }

    /// Where a link leads; `nil` for one Ferry does not know.
    static func destination(for url: URL) -> AppDestination? {
        if url.isFileURL { return fileDestination(for: url) }
        guard url.scheme?.lowercased() == scheme else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        switch url.host()?.lowercased() {
        case "sync":
            guard let first = parts.first, let id = Int64(first), id > 0 else { return .syncs }
            if parts.count == 1 { return .sync(id) }
            return parts.count == 2 && parts[1] == "run" ? .askToRun(id) : nil
        case "syncs":
            return .syncs
        case "open":
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            guard let location = items.first(where: { $0.name == "location" })?.value.flatMap(Int64.init)
            else { return nil }
            let path = items.first(where: { $0.name == "path" })?.value ?? ""
            // A path that climbs is not a path inside the location.
            guard !path.split(separator: "/").contains("..") else { return nil }
            return .folder(locationId: location, path: path.trimmingCharacters(in: CharacterSet(charactersIn: "/")))
        case GoogleClientID.linkHost:
            // `ferry://google-client?id=…`: opens the Google Drive wizard
            // with the ID shown. Nothing is saved or signed in until the
            // person says so there.
            return GoogleClientID(link: url).map { .driveSetup($0) }
        default:
            // `ferry://import` arrives with moving to another phone.
            return nil
        }
    }
}
