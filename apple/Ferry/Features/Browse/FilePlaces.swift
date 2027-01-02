import FerryCore
import SwiftUI

// A file that is a row of its own somewhere else than in its folder: in
// Recents, Favorites, Continue Reading or among search results. It opens as
// from its folder, with the folder's other files a swipe away, and leads
// there (SPEC §16.2, "The next file").

extension BrowseServices {
    /// How long a file waits for the list of the others beside it. A folder
    /// listed before is in the device's database and takes some thousandths
    /// of a second.
    static let besidePatience: Duration = .seconds(1)

    /// Opens the file at a place. Its folder's list is read while the file
    /// is asked for, so that neither waits for the other.
    /// - Throws: why the file cannot be opened; nothing is shown then.
    func open(_ place: ItemPlace, in pane: BrowsePane) async throws {
        let beside = Task { await filesBeside(place) }
        let entry = try await core.stat(locationId: place.locationId, path: place.path)
        let item = LiveBrowse.item(entry, locationId: place.locationId)
        if item.extension == "zip", item.kind == .file, drivePage(of: item) == nil {
            // A zip opens as a folder (SPEC §22.1), over the one it is in.
            pane.leave { [self] in
                pane.show(folder(of: place))
                pane.push(.archive(ArchiveRef(archive: place, inner: "", title: item.name)))
                pane.place = .browse
            }
            return
        }
        // The file as it is now, among the others as they were last listed.
        let files = await beside.value.map { $0.path == item.path ? item : $0 }
        // A page in the browser takes nothing's place.
        if drivePage(of: item) != nil { return open(item, among: [item], in: pane) }
        pane.leave { [self] in open(item, among: files, in: pane) }
    }

    /// Whether a location's files are read without a server: on this device,
    /// or in iCloud Drive, whose folders are listed here and whose files may
    /// still have to come down.
    func isOnDevice(_ locationId: Int64) -> Bool {
        let kind = location(locationId)?.kind
        return kind == .device || kind == .iCloud
    }

    /// Everything in a file's folder, in the folder's own order and with
    /// its hidden files as it shows them; nothing when that is not known.
    ///
    /// No server is asked: the list is the last one. A folder on this device
    /// that was never listed, or not since the file came, is read now.
    /// The inside of a vault is kept in memory only, for a minute, so a
    /// vault may have to look (SPEC §10.5).
    func filesBeside(_ place: ItemPlace) async -> [BrowseItem] {
        let core = core
        let isHere = isOnDevice(place.locationId)
        let found = await Self.answer(within: Self.besidePatience) { () -> [BrowseItem] in
            if let known = await Self.list(of: place, .cacheOnly, core) { return known }
            return isHere ? await Self.list(of: place, .refresh, core) ?? [] : []
        }
        return found ?? []
    }

    /// The whole folder a file is in, `nil` when the file is not listed.
    private nonisolated static func list(
        of place: ItemPlace, _ mode: BrowseMode, _ core: any CoreClient
    ) async -> [BrowseItem]? {
        var items: [BrowseItem] = []
        var next: UInt32? = 0
        while let offset = next {
            let request = BrowseRequest(
                locationId: place.locationId, path: FileNames.parent(of: place.path), sort: nil, showHidden: nil,
                mode: offset == 0 ? mode : .cacheOnly, offset: offset, limit: 1000)
            guard let page = try? await core.browse(request: request) else { return nil }
            items += page.items
            next = page.nextOffset
        }
        return items.contains { $0.path == place.path } ? items : nil
    }

    /// The answer if it comes in time. The work is not waited for after
    /// that: cancelling a task does not end a call into the core.
    private nonisolated static func answer<Answer: Sendable>(
        within patience: Duration, _ work: @escaping @Sendable () async -> Answer
    ) async -> Answer? {
        let (answers, given) = AsyncStream.makeStream(of: Answer?.self)
        let clock = Task {
            try await Task.sleep(for: patience)
            given.yield(nil)
            given.finish()
        }
        Task {
            given.yield(await work())
            given.finish()
            clock.cancel()
        }
        for await answer in answers { return answer }
        return nil
    }

    // MARK: Show in Folder

    private func folder(of place: ItemPlace) -> FolderRef {
        ref(ItemPlace(locationId: place.locationId, path: FileNames.parent(of: place.path)))
    }

    /// Whether the folder a file is in can be opened: its location is there,
    /// and in no locked vault. Nothing is asked of a server for it.
    func canShowInFolder(_ place: ItemPlace) -> Bool {
        guard location(place.locationId) != nil else { return false }
        guard let id = insides[place.locationId] else { return true }
        return vaults.first { $0.vault.id == id }?.unlocked == true
    }

    /// Opens the folder a file is in, with the file in sight and marked.
    func showInFolder(_ place: ItemPlace, in pane: BrowsePane) {
        pane.leave { [self] in
            pane.show(folder(of: place))
            pane.showing = place
            pane.place = .browse
        }
    }
}

extension View {
    /// Gives the button of a file's row Show in Folder on a long press. Not
    /// where the folder could not be opened, and not for a folder (`nil`).
    @ViewBuilder
    func showsInFolder(_ place: ItemPlace?, in pane: BrowsePane, _ services: BrowseServices) -> some View {
        if let place, services.canShowInFolder(place) {
            buttonStyle(.row)
                .contextMenu {
                    Button {
                        services.showInFolder(place, in: pane)
                    } label: {
                        Label("Show in Folder", systemImage: "folder")
                    }
                }
                .accessibilityAction(named: Text("Show in Folder")) { services.showInFolder(place, in: pane) }
        } else {
            buttonStyle(.plain)
        }
    }

    /// Scrolls to the file that was asked to be shown in this folder.
    func bringsIntoSight(_ model: FolderModel) -> some View { modifier(BringsIntoSight(model: model)) }
}

private struct BringsIntoSight: ViewModifier {
    let model: FolderModel

    func body(content: Content) -> some View {
        ScrollViewReader { proxy in
            content.task(id: model.sight) {
                guard let sight = model.sight else { return }
                // Twice: the rows may have come with the same change, and a
                // grid only guesses how far down a row is that it has not
                // made yet.
                proxy.scrollTo(sight.path, anchor: .center)
                try? await Task.sleep(for: .milliseconds(60))
                if !Task.isCancelled { proxy.scrollTo(sight.path, anchor: .center) }
            }
        }
    }
}
