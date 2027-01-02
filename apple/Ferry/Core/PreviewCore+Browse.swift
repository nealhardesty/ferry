#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// Browse, Operations and the player, answered by `PreviewWorld`.
    extension PreviewCore {
        /// The world, told first which vaults `PreviewSetup` has locked, so a
        /// locked vault answers `Locked` here as it does in the core.
        var files: PreviewWorld {
            let (vaults, locked) = setup.read { state in
                (
                    Set(state.vaults.compactMap(\.record.locationId)),
                    Set(state.vaults.filter { !$0.unlocked }.compactMap(\.record.locationId))
                )
            }
            world.setVaults(vaults, locked: locked)
            return world
        }

        func folderView(locationId: Int64, path: String) async throws -> FolderViewSettings {
            files.folderView(ItemPlace(locationId: locationId, path: path))
        }

        func setFolderView(locationId: Int64, path: String, settings: FolderViewSettings) async throws {
            files.setFolderView(ItemPlace(locationId: locationId, path: path), settings)
        }

        func setShowHidden(locationId: Int64, show: Bool) async throws {
            files.setShowHidden(show, location: locationId)
        }

        func recents(folders: Bool?, limit: UInt32) async throws -> [RecentPlace] {
            guard setup.read({ $0.settings[SettingKey.recentsEnabled.name] }) != "false" else { return [] }
            return files.recents(folders: folders, limit: limit)
        }

        func noteRecent(locationId: Int64, path: String, isFolder: Bool) async throws {
            files.noteRecent(ItemPlace(locationId: locationId, path: path), isFolder: isFolder)
        }

        func removeRecent(locationId: Int64, path: String) async throws -> Bool {
            files.removeRecent(ItemPlace(locationId: locationId, path: path))
        }

        func clearRecents() async throws {
            files.clearRecents()
        }

        func readingPlace(locationId: Int64, path: String) async throws -> ReadingPlace {
            files.readingPlace(ItemPlace(locationId: locationId, path: path))
        }

        func readingUnderWay(limit: UInt32) async throws -> [ReadingUnderWay] {
            files.readingUnderWay(limit: Int(limit))
        }

        func removeReadingUnderWay(locationId: Int64, path: String) async throws {
            files.removeReadingUnderWay(ItemPlace(locationId: locationId, path: path))
        }

        func readingDocuments() async throws -> [ReadingDocument] {
            files.readingDocuments()
        }

        func forgetReadingPlace(locationId: Int64, path: String) async throws {
            files.forgetReadingPlace(ItemPlace(locationId: locationId, path: path))
        }

        func readingPace(locationId: Int64, path: String, ms: UInt64, pages: UInt32) async throws -> UInt64? {
            files.readingPace(ItemPlace(locationId: locationId, path: path), ms: ms, pages: pages)
        }

        func setReadingPlace(locationId: Int64, path: String, place: ReadingPlace, chosen: Bool) async throws {
            files.setReadingPlace(ItemPlace(locationId: locationId, path: path), place, chosen: chosen)
        }

        func readingBookmarks(locationId: Int64, path: String) async throws -> [UInt32] {
            files.readingBookmarks(ItemPlace(locationId: locationId, path: path))
        }

        func setReadingBookmark(locationId: Int64, path: String, page: UInt32, on: Bool) async throws -> [UInt32] {
            try files.setReadingBookmark(ItemPlace(locationId: locationId, path: path), page: page, on: on)
        }

        func favourites() async throws -> [FavouritePlace] {
            files.favourites()
        }

        func addFavourite(locationId: Int64, path: String) async throws -> FavouritePlace {
            let made = try files.addFavourite(ItemPlace(locationId: locationId, path: path))
            send(.definitionsChanged(what: .favourites))
            return made
        }

        func removeFavourite(locationId: Int64, path: String) async throws -> Bool {
            let wasOne = files.removeFavourite(ItemPlace(locationId: locationId, path: path))
            if wasOne { send(.definitionsChanged(what: .favourites)) }
            return wasOne
        }

        func reorderFavourites(order: [Int64]) async throws {
            files.reorderFavourites(order)
            send(.definitionsChanged(what: .favourites))
        }

        func stat(locationId: Int64, path: String) async throws -> FileEntry {
            try files.stat(ItemPlace(locationId: locationId, path: path))
        }

        func measure(locationId: Int64, paths: [String]) async throws -> SelectionSize {
            // As slow as a listing is told to be.
            let delay = files.listDelay
            if delay > .zero { try await Task.sleep(for: delay) }
            return files.measure(locationId: locationId, paths: paths)
        }

        func checksum(locationId: Int64, path: String) async throws -> String {
            let data = try files.content(ItemPlace(locationId: locationId, path: path))
            var hash: UInt64 = 14_695_981_039_346_656_037
            for byte in data { hash = (hash ^ UInt64(byte)) &* 1_099_511_628_211 }
            return String(format: "%016llx%016llx", hash, hash.byteSwapped)
        }

        func browseSetting(key: String) async -> String? {
            setup.read { state in
                state.settings[key] ?? PreviewSetup.defaults.first { $0.key == key }?.json
            }
        }

        func search(locationId: Int64, path: String, query: String, includeHidden: Bool) async throws
            -> any SearchRunProtocol
        {
            return PreviewSearchRun(
                hits: try files.search(locationId: locationId, path: path, query: query, includeHidden: includeHidden),
                pace: world.pace)
        }

        func createFolder(locationId: Int64, path: String) async throws -> FileEntry {
            try files.createFolder(ItemPlace(locationId: locationId, path: path))
        }

        func rename(locationId: Int64, from: String, to: String) async throws -> FileEntry {
            try files.rename(locationId: locationId, from: from, to: to)
        }

        func queueCopy(from: Int64, paths: [String], to: ItemPlace, clash: ClashPolicy) async throws -> TransferRecord {
            try files.enqueue(.copy(to: to), location: from, paths: paths, clash: clash)
        }

        func queueMove(from: Int64, paths: [String], to: ItemPlace, clash: ClashPolicy) async throws -> TransferRecord {
            try files.enqueue(.move(to: to), location: from, paths: paths, clash: clash)
        }

        func queueDelete(locationId: Int64, paths: [String]) async throws -> TransferRecord {
            try files.enqueue(.delete, location: locationId, paths: paths, clash: .replace)
        }

        func queueDuplicate(locationId: Int64, path: String) async throws -> TransferRecord {
            try files.enqueue(.duplicate, location: locationId, paths: [path], clash: .keepBoth)
        }

        func queueCompress(locationId: Int64, paths: [String]) async throws -> TransferRecord {
            try files.enqueue(.compress, location: locationId, paths: paths, clash: .keepBoth)
        }

        func queueExtract(archive: ItemPlace) async throws -> TransferRecord {
            try files.enqueue(.extract, location: archive.locationId, paths: [archive.path], clash: .keepBoth)
        }

        func transfers(after: Int64?, limit: UInt32) async throws -> TransferPage {
            let all = files.transfers().filter { after == nil || $0.id < (after ?? 0) }
            let page = Array(all.prefix(Int(limit)))
            return TransferPage(transfers: page, next: page.count < all.count ? page.last?.id : nil)
        }

        func transferReport(id: Int64) async -> TransferReport? {
            files.report(id)
        }

        func queueSummary() async throws -> QueueSummary {
            files.summary()
        }

        func pauseTransfer(id: Int64) async throws -> TransferRecord {
            try files.pause(id)
        }

        func resumeTransfer(id: Int64) async throws -> TransferRecord {
            try files.resume(id)
        }

        func cancelTransfer(id: Int64) async throws -> TransferRecord {
            try files.cancel(id)
        }

        func answerClash(id: Int64, choice: ClashChoice, applyToRest: Bool) async throws {
            try files.answer(id, choice: choice, applyToRest: applyToRest)
        }

        func useMobileData(id: Int64) async throws {
            try files.useMobileData(id)
        }

        func removeTransfer(id: Int64) async throws {
            files.removeTransfer(id)
        }

        func clearFinishedTransfers() async throws -> UInt64 {
            files.clearFinished()
        }

        func thumbnail(item: BrowseItem, large: Bool, priority: Int32) async throws -> ThumbnailRef? {
            // A store that makes its own pictures has one for any file.
            let fromStore = files.hasStoreThumbnails(item.locationId) && item.kind != .folder
            guard fromStore || ["png", "jpg", "jpeg", "heic", "gif"].contains(item.extension) else { return nil }
            _ = try files.stat(ItemPlace(locationId: item.locationId, path: item.path))
            // Of a large picture on a server there is no large one (SPEC §9.6).
            if large, item.locationId == 2, item.size ?? 0 > 4 << 20 { return nil }
            // Vault thumbnails cross as bytes (ARCHITECTURE §9.7); here all do.
            return ThumbnailRef(path: nil, bytes: PreviewContent.picture(named: item.name, side: large ? 512 : 160))
        }

        func storeHasThumbnails(locationId: Int64) async -> Bool {
            files.hasStoreThumbnails(locationId)
        }

        func cloudStatus(locationId: Int64, path: String) async throws -> CloudItem? {
            try files.cloudStatus(ItemPlace(locationId: locationId, path: path))
        }

        func cloudDownload(locationId: Int64, path: String) async throws {
            try files.cloudDownload(ItemPlace(locationId: locationId, path: path))
        }

        func cloudEvict(locationId: Int64, path: String) async throws {
            try files.cloudEvict(ItemPlace(locationId: locationId, path: path))
        }

        func playAddress(locationId: Int64, path: String) async throws -> PlayableFile {
            let place = ItemPlace(locationId: locationId, path: path)
            let entry = try files.stat(place)
            if entry.name.hasSuffix(".mp4") {
                let url = try PreviewFiles.write(await PreviewFilm.data(), named: entry.name, location: locationId)
                return PlayableFile(
                    registration: files.nextRegistration(), url: url.absoluteString, contentType: "video/mp4",
                    size: entry.size, idleSeconds: 900, maxSeconds: 43_200)
            }
            guard entry.name.hasSuffix(".wav") else {
                // It has tones, and films that count.
                throw FerryError.Unsupported(
                    detail: ErrorDetail(code: "play.preview.no-media", retryable: false, path: path, message: nil))
            }
            let url = try PreviewFiles.write(PreviewContent.tone(), named: entry.name, location: locationId)
            return PlayableFile(
                registration: files.nextRegistration(), url: url.absoluteString, contentType: "audio/wav",
                size: entry.size, idleSeconds: 900, maxSeconds: 43_200)
        }

        func playRenew(registration: UInt64) async throws {}

        func playRelease(registration: UInt64) async -> Bool { true }

        func playRecover() async throws -> Bool { true }

        func openFile(item: BrowseItem, progress: @escaping @Sendable (Double) -> Void) async throws
            -> OpenedFile
        {
            let place = ItemPlace(locationId: item.locationId, path: item.path)
            let entry = try files.stat(place)
            let data = try files.content(place)
            let pace = world.pace
            if pace > .zero {
                for step in 1...4 {
                    try await Task.sleep(for: pace / 2)
                    progress(Double(step) / 4)
                }
            }
            progress(1)
            let seen = FileStamp(entry, place: placeNumber(item.locationId))
            if world.isVault(item.locationId) {
                return OpenedFile(item: item, content: .memory(data), inPlace: false, seen: seen)
            }
            let url = try PreviewFiles.write(data, named: item.name, location: item.locationId)
            return OpenedFile(item: item, content: .file(url), inPlace: false, seen: seen)
        }

        private func placeNumber(_ location: Int64) -> Int64 {
            setup.read { state in state.locations.first { $0.id == location }?.placeNumber ?? 0 }
        }

        func saveFile(_ file: OpenedFile, content: Data, rule: SaveRule) async throws -> OpenedFile {
            var place = ItemPlace(locationId: file.item.locationId, path: file.item.path)
            let current = try? files.stat(place)
            if let current, !file.seen.matches(FileStamp(current, place: placeNumber(place.locationId))) {
                switch rule {
                case .ifUnchanged:
                    throw FerryError.Conflict(
                        detail: ErrorDetail(
                            code: BrowseCode.saveChanged, retryable: false, path: place.path, message: nil))
                case .keepBoth:
                    let name = FileNames.conflictCopy(
                        of: file.item.name, side: "iPhone",
                        at: Date(timeIntervalSince1970: Double(PreviewData.now) / 1000))
                    place = ItemPlace(
                        locationId: place.locationId, path: FileNames.join(FileNames.parent(of: place.path), name))
                case .overwrite:
                    break
                }
            }
            let entry = try files.write(place, content: content, replace: true)
            var saved = file
            saved.item = LiveBrowse.item(entry, locationId: place.locationId)
            saved.seen = FileStamp(entry, place: placeNumber(place.locationId))
            switch file.content {
            case .memory: saved.content = .memory(content)
            case .file(let url): try? content.write(to: url, options: .atomic)
            }
            return saved
        }

        func closeFile(_ file: OpenedFile) async {}

        func readHead(locationId: Int64, path: String, length: UInt64) async throws -> Data {
            try files.content(ItemPlace(locationId: locationId, path: path)).prefix(Int(length))
        }

        func isWritable(locationId: Int64) async -> Bool {
            !world.state.withLock { $0.readOnly.contains(locationId) }
        }

        func createFile(locationId: Int64, folder: String, name: String, content: Data) async throws -> BrowseItem {
            let place = ItemPlace(locationId: locationId, path: FileNames.join(folder, name))
            return LiveBrowse.item(try files.write(place, content: content, replace: false), locationId: locationId)
        }

        func importFiles(_ urls: [URL], to folder: ItemPlace) async throws -> TransferRecord {
            var bytes: UInt64 = 0
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let data = (try? Data(contentsOf: url)) ?? Data()
                bytes += UInt64(data.count)
                var attempt = 1
                while true {
                    let path = FileNames.join(folder.path, FileNames.numbered(url.lastPathComponent, attempt))
                    do {
                        _ = try files.write(
                            ItemPlace(locationId: folder.locationId, path: path), content: data, replace: false)
                        break
                    } catch let error as FerryError where error.kind() == .conflict && attempt < 200 {
                        attempt += 1
                    }
                }
            }
            return files.imported(urls.map { $0.path(percentEncoded: false) }, bytes: bytes, to: folder)
        }

        func listArchive(archive: ItemPlace, inner: String) async throws -> ArchiveListing {
            _ = try files.stat(archive)
            return ArchiveListing(
                entries: PreviewSeed.archiveEntries.filter { FileNames.parent(of: $0.path) == inner }, refused: 1)
        }

        func openArchiveEntry(archive: ItemPlace, entry: String) async throws -> URL {
            _ = try files.stat(archive)
            guard let found = PreviewSeed.archiveEntries.first(where: { $0.path == entry && !$0.isFolder }) else {
                throw FerryError.previewNotFound(entry)
            }
            let data = PreviewContent.data(named: found.name)
            return try PreviewFiles.write(data, named: found.name, location: archive.locationId)
        }
    }

    /// Where the preview puts a file a viewer needs on disk.
    enum PreviewFiles {
        static func write(_ data: Data, named name: String, location: Int64) throws -> URL {
            let folder = FileManager.default.temporaryDirectory.appending(
                path: "preview-open/\(location)", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = folder.appending(path: name)
            try data.write(to: url, options: .atomic)
            return url
        }
    }

    /// A search that has already found everything and hands it out in batches.
    final class PreviewSearchRun: SearchRunProtocol {
        private struct State {
            var hits: [BrowseItem]
            var cancelled = false
            var finished = false
        }

        private let state: Mutex<State>
        private let pace: Duration

        init(hits: [BrowseItem], pace: Duration) {
            state = Mutex(State(hits: hits))
            self.pace = pace
        }

        func cancel() {
            state.withLock { $0.cancelled = true }
        }

        func nextBatch() async -> SearchBatch? {
            if pace > .zero { try? await Task.sleep(for: pace) }
            return state.withLock { state in
                if state.cancelled || state.finished { return nil }
                let batch = Array(state.hits.prefix(5))
                state.hits.removeFirst(batch.count)
                state.finished = state.hits.isEmpty
                return SearchBatch(
                    hits: batch.map { SearchHit(item: $0, fromCache: false) }, retracted: [], done: state.finished,
                    error: nil)
            }
        }
    }
#endif
