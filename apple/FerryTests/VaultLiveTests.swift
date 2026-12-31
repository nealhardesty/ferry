import FerryCore
import Foundation
import Testing

@testable import Ferry

/// A vault made by the setup screens' own model, used through the **real
/// core** the way Browse uses it: a file copied in through the queue, from
/// the very location whose folder holds the vault's encrypted files, and
/// seen by the folder that is open and by one opened afterwards.
@MainActor
@Suite("A vault over the real core", .serialized)
struct VaultLiveTests {
    private func settled(_ core: LiveCore, _ id: Int64) async throws -> TransferRecord {
        let clock = ContinuousClock()
        let end = clock.now + .seconds(30)
        while clock.now < end {
            let all = try await core.transfers(after: nil, limit: 200).transfers
            if let record = all.first(where: { $0.id == id }), TransfersModel.isFinished(record.state) {
                return record
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw FerryError.Internal(
            detail: ErrorDetail(code: "test.timeout", retryable: false, path: nil, message: "job \(id) did not end"))
    }

    private func screen(_ core: LiveCore, _ location: Int64) -> FolderModel {
        FolderModel(ref: FolderRef(locationId: location, path: "", locationName: "Vault"), core: core)
    }

    /// What one test made, to be taken away whatever happened.
    private struct Made {
        let core: LiveCore
        let root: URL
        let outer: LocationRecord
        let vault: VaultStatus
        let inside: Int64

        func tidy() async {
            try? await core.removeVault(id: vault.vault.id)
            try? await core.removeLocation(id: vault.vault.storageLocationId)
            try? await core.removeLocation(id: outer.id)
            try? FileManager.default.removeItem(at: root)
        }
    }

    /// A folder of the app's own as a location, and a vault made in it by
    /// the setup screens' own model.
    private func made() async throws -> Made? {
        let core = LiveCore()
        try await core.start()
        let documents = try await core.folders().documentsDir
        let root = URL(fileURLWithPath: documents).appendingPathComponent("ios-vault-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let outer = try await core.addLocation(
            draft: LocationDraft(
                name: "Outer \(root.lastPathComponent)", connectionId: nil, path: root.path, bookmark: nil,
                createFolder: true, probe: true))
        let setup = SetupSession(core: core, services: .preview())
        await setup.start()
        let create = CreateVaultModel(session: setup, locationId: outer.id)
        await create.prepare()
        create.name = "ios-vault-\(root.lastPathComponent.suffix(8))"
        create.password = "tide-pool-lantern-42"
        create.confirmation = "tide-pool-lantern-42"
        await create.create()
        guard case .done(let vault) = create.stage, let inside = vault.vault.locationId else {
            Issue.record("the vault was not created: \(String(describing: create.problem))")
            try? await core.removeLocation(id: outer.id)
            try? FileManager.default.removeItem(at: root)
            return nil
        }
        return Made(core: core, root: root, outer: outer, vault: vault, inside: inside)
    }

    /// Every file in the app's container that holds these bytes.
    private nonisolated func files(holding marker: Data) -> [String] {
        let home = URL(fileURLWithPath: NSHomeDirectory())
        var found: [String] = []
        let walk = FileManager.default.enumerator(at: home, includingPropertiesForKeys: [.isRegularFileKey])
        while let url = walk?.nextObject() as? URL {
            guard (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
                let data = try? Data(contentsOf: url, options: .mappedIfSafe)
            else { continue }
            if data.range(of: marker) != nil { found.append(url.path.replacingOccurrences(of: home.path, with: "~")) }
        }
        return found
    }

    /// SPEC §10.5 and §22.10: the page is there again while the vault stays
    /// open, and gone from the app's whole container with the lock.
    @Test("A PDF read in a vault leaves nothing of itself on the device", .timeLimit(.minutes(2)))
    func readingLeavesNothing() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        let name = "narwhal-\(UUID().uuidString.prefix(8)).pdf"
        do {
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: name, content: PreviewPDF.book(pages: 30))
            let rows = try await core.browse(
                request: BrowseRequest(
                    locationId: made.inside, path: "", sort: nil, showHidden: nil, mode: .refresh, offset: 0, limit: 9))
            let item = try #require(rows.items.first { $0.name == name })
            func open() async throws -> (PDFReader, OpenedFile) {
                let file = try await core.openFile(item: item) { _ in }
                let reader = PDFReader(item: item, core: core, keepsBookmarks: false)
                reader.canvas.frame = CGRect(x: 0, y: 0, width: 400, height: 700)
                reader.canvas.layoutIfNeeded()
                await reader.open(file.content)
                reader.beginReading()
                return (reader, file)
            }
            let layout = try await core.readingPlace(locationId: made.outer.id, path: "never read.pdf").layout
            let (reader, file) = try await open()
            guard case .memory = file.content else {
                Issue.record("the file was written to the device to be read")
                return await made.tidy()
            }
            reader.choose(layout == .single ? .continuous : .single)
            reader.go(to: 17)
            reader.setBookmark(true, on: 17)
            await reader.isRemembered()
            reader.endReading()
            let (again, _) = try await open()
            #expect(again.page == 17, "forgotten while the vault was open")
            again.endReading()

            #expect(try await core.lockVault(id: made.vault.vault.id))
            // A page turned as it locks comes too late.
            again.beginReading()
            again.go(to: 5)
            await again.isRemembered()
            again.endReading()
            #expect(files(holding: Data(name.utf8)).isEmpty, "\(files(holding: Data(name.utf8)))")
            #expect(try await core.readingPlace(locationId: made.outer.id, path: "never read.pdf").layout == layout)
            _ = try await core.unlockVault(id: made.vault.vault.id, password: "tide-pool-lantern-42")
            #expect(try await core.readingPlace(locationId: made.inside, path: name).page == 0)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    /// SPEC §10.5, over the real core and its own clock: used, the vault
    /// stays open past its time; left alone, it locks and the file closes.
    @Test("A file in use keeps its vault open, and one left alone closes", .timeLimit(.minutes(2)))
    func useAndIdle() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        do {
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: "Diary.txt", content: Data("x".utf8))
            let services = BrowseServices(core: core, drafts: EditorDrafts.memory, lastPlace: nil)
            services.start()
            await BrowseFixture.eventually("the vault is not known") {
                services.insides[made.inside] == made.vault.vault.id
            }
            let rows = try await core.browse(
                request: BrowseRequest(
                    locationId: made.inside, path: "", sort: nil, showHidden: nil, mode: .refresh, offset: 0, limit: 9))
            let request = ViewerRequest(items: rows.items, index: 0)
            services.pane.viewer = request
            // The core looks every five seconds.
            _ = try await core.updateVault(
                id: made.vault.vault.id,
                settings: VaultSettings(
                    name: made.vault.vault.name, lockAfterSecs: 4, keepPassword: false, unattended: false),
                password: nil)
            await BrowseFixture.eventually("the new time is not known") {
                services.vaults.first { $0.vault.id == made.vault.vault.id }?.lockAfterSecs == 4
            }
            for _ in 0..<60 {
                services.used(request)
                try await Task.sleep(for: .milliseconds(250))
            }
            #expect(services.pane.viewer != nil, "closed while it was in use")
            #expect(try await core.vaults().first { $0.vault.id == made.vault.vault.id }?.unlocked == true)
            await BrowseFixture.eventually("left alone, it is still shown", within: .seconds(20)) {
                services.pane.viewer == nil
            }
            #expect(services.pane.closedByLock?.reason == .idle)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    /// SPEC §10.5: written before the lock, saved after it, and stopped by
    /// the usual check when the file has changed meanwhile.
    @Test("Text that was not saved is there after a lock, and is on no disk", .timeLimit(.minutes(2)))
    func textThroughALock() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        let vault = made.vault.vault.id
        let marker = "NARWHAL-\(UUID().uuidString)"
        do {
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: "Diary.txt", content: Data("Monday\n".utf8))
            func open() async throws -> EditorModel {
                let rows = try await core.browse(
                    request: BrowseRequest(
                        locationId: made.inside, path: "", sort: nil, showHidden: nil, mode: .refresh, offset: 0,
                        limit: 9))
                let item = try #require(rows.items.first { $0.name == "Diary.txt" })
                let model = EditorModel(
                    file: try await core.openFile(item: item) { _ in }, core: core,
                    drafts: EditorDrafts.keeper(locationId: made.inside, among: try await core.locations()))
                model.load()
                return model
            }
            func lockAndUnlock() async throws {
                #expect(try await core.lockVault(id: vault))
                #expect(files(holding: Data(marker.utf8)).isEmpty, "\(files(holding: Data(marker.utf8)))")
                _ = try await core.unlockVault(id: vault, password: "tide-pool-lantern-42")
            }
            let first = try await open()
            first.text += marker
            first.keepThroughLock()
            try await lockAndUnlock()
            let second = try await open()
            #expect(second.text == "Monday\n" + marker && second.isDirty)
            #expect(await second.save(), "\(second.saveState)")
            #expect(try await open().text == "Monday\n" + marker)

            // Changed by someone else while the vault was locked.
            let third = try await open()
            third.text += " mine"
            third.keepThroughLock()
            let other = try await open()
            other.discardDraft()
            other.revert()
            other.text = "Theirs\n"
            #expect(await other.save(rule: .overwrite))
            third.keepThroughLock()
            try await lockAndUnlock()
            let fourth = try await open()
            #expect(fourth.text.hasSuffix(" mine"))
            #expect(await !fourth.save())
            #expect(fourth.saveState == .changedUnderneath, "\(fourth.saveState)")
            #expect(await fourth.save(rule: .keepBoth), "\(fourth.saveState)")
            #expect(EditorDrafts.memory.all().filter { $0.locationId == made.inside }.isEmpty)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    @Test("A locked vault's folder shows its files when the vault is unlocked", .timeLimit(.minutes(1)))
    func unlockShows() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        do {
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: "Diary.txt", content: Data("x".utf8))
            #expect(try await core.lockVault(id: made.vault.vault.id))
            // As Browse meets it: the folder was written into before the
            // vault locked, and the first password is wrong.
            let folder = screen(core, made.inside)
            await folder.appear()
            #expect(folder.phase == .locked, "\(folder.phase)")
            await #expect(throws: FerryError.self) {
                _ = try await core.unlockVault(id: made.vault.vault.id, password: "not-the-password")
            }
            #expect(folder.phase == .locked, "\(folder.phase)")

            _ = try await core.unlockVault(id: made.vault.vault.id, password: "tide-pool-lantern-42")
            let clock = ContinuousClock()
            let end = clock.now + .seconds(10)
            while folder.phase != .loaded || folder.names.isEmpty, clock.now < end {
                try await Task.sleep(for: .milliseconds(50))
            }
            #expect(folder.phase == .loaded, "\(folder.phase)")
            #expect(folder.names == ["Diary.txt"])
            // Asked for in full, as pull-to-refresh does, it is still open.
            await folder.refresh()
            #expect(folder.phase == .loaded, "after a full refresh: \(folder.phase)")
            folder.disappear()

            // The same after the queue has written into the vault: a copy
            // in, a lock, an unlock, and a folder opened then.
            try Data("o".utf8).write(to: made.root.appendingPathComponent("Outside.txt"))
            let job = try await core.queueCopy(
                from: made.outer.id, paths: ["Outside.txt"], to: ItemPlace(locationId: made.inside, path: ""),
                clash: .ask)
            _ = try await settled(core, job.id)
            #expect(try await core.lockVault(id: made.vault.vault.id))
            _ = try await core.unlockVault(id: made.vault.vault.id, password: "tide-pool-lantern-42")
            for mode in [BrowseMode.cacheThenRefresh, .refresh, .cacheOnly] {
                do {
                    let page = try await core.browse(
                        request: BrowseRequest(
                            locationId: made.inside, path: "", sort: nil, showHidden: nil, mode: mode, offset: 0,
                            limit: 100))
                    #expect(Set(page.items.map(\.name)) == ["Diary.txt", "Outside.txt"], "\(mode)")
                } catch {
                    Issue.record("browse \(mode) after lock and unlock: \(error)")
                }
            }
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    @Test("Several screens on a vault all get an answer when it is unlocked", .timeLimit(.minutes(1)))
    func unlockAnswersAll() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        do {
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: "Diary.txt", content: Data("d".utf8))
            _ = try await core.createFolder(locationId: made.inside, path: "Inbox")
            // Six screens: four on the vault's top folder, two on a folder in it.
            var screens: [FolderModel] = []
            for index in 0..<6 {
                let folder = FolderModel(
                    ref: FolderRef(locationId: made.inside, path: index < 4 ? "" : "Inbox", locationName: "Vault"),
                    core: core)
                await folder.appear()
                screens.append(folder)
            }
            // The queue writes into the vault and deletes from it, as a
            // person copying a file in and thinking better of it.
            try Data("o".utf8).write(to: made.root.appendingPathComponent("Outside.txt"))
            let copy = try await core.queueCopy(
                from: made.outer.id, paths: ["Outside.txt"], to: ItemPlace(locationId: made.inside, path: ""),
                clash: .ask)
            _ = try await settled(core, copy.id)
            let delete = try await core.queueDelete(locationId: made.inside, paths: ["Outside.txt"])
            _ = try await settled(core, delete.id)

            #expect(try await core.lockVault(id: made.vault.vault.id))
            for folder in screens { await BrowseFixture.eventually("locked") { folder.phase == .locked } }
            await #expect(throws: FerryError.self) {
                _ = try await core.unlockVault(id: made.vault.vault.id, password: "not-the-password")
            }
            _ = try await core.unlockVault(id: made.vault.vault.id, password: "tide-pool-lantern-42")
            for (index, folder) in screens.enumerated() {
                await BrowseFixture.eventually("screen \(index) is \(folder.phase)", within: .seconds(15)) {
                    folder.phase == .loaded
                }
            }
            for folder in screens { folder.disappear() }
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    @Test(
        "Files picked from outside go into a vault through the queue, and their copies are cleared away",
        .timeLimit(.minutes(1)))
    func importIn() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        do {
            // Two files of one name from two folders, as a picker may give.
            let first = made.root.appendingPathComponent("picked-a", isDirectory: true)
            let second = made.root.appendingPathComponent("picked-b", isDirectory: true)
            for folder in [first, second] {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            }
            try Data("one".utf8).write(to: first.appendingPathComponent("Note.txt"))
            try Data("two".utf8).write(to: second.appendingPathComponent("Note.txt"))

            let job = try await core.importFiles(
                [first.appendingPathComponent("Note.txt"), second.appendingPathComponent("Note.txt")],
                to: ItemPlace(locationId: made.inside, path: ""))
            // A job in the queue, as SPEC §9.7 has it: it can be watched, paused and tried again.
            #expect(try await core.transfers(after: nil, limit: 50).transfers.contains { $0.id == job.id })
            let record = try await settled(core, job.id)
            #expect(record.state == .done, "\(record.state)")

            let folder = screen(core, made.inside)
            await folder.refresh()
            #expect(folder.names.count == 2, "\(folder.names)")
            #expect(folder.names.contains("Note.txt"))

            // The copies made for the queue to read are gone once it is done.
            await BrowseFixture.eventually("the import's own copies are removed", within: .seconds(10)) {
                let left = (try? FileManager.default.contentsOfDirectory(atPath: ImportStaging.root.path)) ?? []
                return left.isEmpty
            }
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    @Test("A large save into a vault writes its text nowhere on the device", .timeLimit(.minutes(2)))
    func largeSave() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        do {
            // A line no other file holds, repeated to nine megabytes: more
            // than one piece of the save stream.
            let line = "plain-\(UUID().uuidString)-text\n"
            let marker = Data(line.utf8)
            var text = Data(capacity: 9 * 1024 * 1024 + marker.count)
            while text.count < 9 * 1024 * 1024 { text.append(marker) }

            let item = try await core.createFile(locationId: made.inside, folder: "", name: "Big.txt", content: Data())
            let opened = try await core.openFile(item: item) { _ in }
            guard case .memory = opened.content else {
                Issue.record("a vault's file was not opened in memory: \(opened.content)")
                await made.tidy()
                return
            }

            // Looked for while the save is under way, and again after it.
            let watching = Task.detached { () -> [String] in
                var seen: Set<String> = []
                while !Task.isCancelled {
                    seen.formUnion(self.files(holding: marker))
                    try? await Task.sleep(for: .milliseconds(20))
                }
                return seen.sorted()
            }
            let saved = try await core.saveFile(opened, content: text, rule: .ifUnchanged)
            watching.cancel()
            let during = await watching.value
            let after = files(holding: marker)

            #expect(during.isEmpty, "the text was on the device during the save: \(during)")
            #expect(after.isEmpty, "the text is on the device after the save: \(after)")
            #expect(saved.item.size == UInt64(text.count))
            let head = try await core.readHead(locationId: made.inside, path: "Big.txt", length: UInt64(marker.count))
            #expect(head == marker, "what was saved does not read back")

            // Saved again, changed underneath in the meantime: refused, with nothing sent.
            let small = Data("short\n".utf8)
            let again = try await core.saveFile(saved, content: small, rule: .ifUnchanged)
            #expect(again.item.size == UInt64(small.count), "a small save into a vault goes the same way")
            await #expect(throws: FerryError.self) {
                _ = try await core.saveFile(saved, content: text, rule: .ifUnchanged)
            }
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    @Test("A file copied into a vault is there, and Browse shows it without being asked", .timeLimit(.minutes(1)))
    func copyIn() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        let root = made.root
        let outer = made.outer
        let inside = made.inside
        let text = Data("Written outside the vault.".utf8)
        try text.write(to: root.appendingPathComponent("Outside.txt"))

        // The vault as Browse has it before the copy: listed, and empty.
        let open = screen(core, inside)
        await open.appear()
        let before = open.names

        let job = try await core.queueCopy(
            from: outer.id, paths: ["Outside.txt"], to: ItemPlace(locationId: inside, path: ""), clash: .ask)
        let record = try await settled(core, job.id)
        let copied = try? await core.readHead(locationId: inside, path: "Outside.txt", length: 64)

        // The open folder hears of it, with nobody pulling to refresh.
        let clock = ContinuousClock()
        let end = clock.now + .seconds(10)
        while !open.names.contains("Outside.txt"), clock.now < end {
            try await Task.sleep(for: .milliseconds(50))
        }
        let heard = open.names
        open.disappear()

        // A second file, with this folder closed and another one open: the
        // vault opened afterwards shows both.
        let elsewhere = screen(core, outer.id)
        await elsewhere.appear()
        try text.write(to: root.appendingPathComponent("Later.txt"))
        let second = try await core.queueCopy(
            from: outer.id, paths: ["Later.txt"], to: ItemPlace(locationId: inside, path: ""), clash: .ask)
        _ = try await settled(core, second.id)
        let later = screen(core, inside)
        await later.appear()
        let afterwards = later.names
        later.disappear()
        elsewhere.disappear()

        await made.tidy()

        #expect(before.isEmpty)
        #expect(record.state == .done, "\(record)")
        #expect(record.filesDone == 1, "\(record)")
        #expect(copied == text)
        #expect(heard == ["Outside.txt"], "the open folder did not hear of the copy")
        #expect(afterwards == ["Outside.txt", "Later.txt"], "a folder opened afterwards shows the vault as it was")
    }

    @Test(
        "A vault file cut short is a damaged row: said so, not opened, not dragged, and deleted from the folder",
        .timeLimit(.minutes(1)))
    func damaged() async throws {
        guard let made = try await made() else { return }
        let core = made.core
        do {
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: "Whole.txt", content: Data("whole".utf8))
            _ = try await core.createFile(
                locationId: made.inside, folder: "", name: "Short.txt", content: Data(repeating: 7, count: 4_000))
            // Cut the larger of the two encrypted files to less than a
            // header, as a transfer interrupted outside Ferry leaves it.
            var files: [(url: URL, size: Int)] = []
            let walk = FileManager.default.enumerator(at: made.root, includingPropertiesForKeys: [.fileSizeKey])
            while let url = walk?.nextObject() as? URL {
                guard url.pathExtension == "c9r", !["dir.c9r", "dirid.c9r"].contains(url.lastPathComponent),
                    let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize
                else { continue }
                files.append((url, size))
            }
            let cut = try #require(files.max { $0.size < $1.size }, "no encrypted file was found under the vault")
            #expect(cut.size > 4_000)
            try Data(repeating: 1, count: 10).write(to: cut.url)

            let folder = screen(core, made.inside)
            await folder.appear()
            await folder.refresh()
            #expect(folder.phase == .loaded, "one damaged file does not take the folder: \(folder.phase)")
            #expect(folder.names.count == 2, "\(folder.names)")
            let short = try #require(folder.items.first { $0.isDamaged }, "no row is damaged: \(folder.items)")
            let whole = try #require(folder.items.first { !$0.isDamaged })
            #expect(whole.name == "Whole.txt")
            #expect(ItemRow.detail(short) == String(localized: "Damaged"))
            #expect(ItemRow.spoken(short).contains(String(localized: "Damaged")))
            #expect(ItemRow.detail(whole) != String(localized: "Damaged"))
            #expect(DraggedItems.each(of: folder.items.map(\.path), in: folder.items).map(\.name) == ["Whole.txt"])
            #expect(ItemMenu.damagedOffers(canWrite: true) == [.info, .rename, .delete])
            #expect(ItemMenu.damagedOffers(canWrite: false) == [.info])

            // Reading it is refused by the core, were anything to ask.
            await #expect(throws: FerryError.self) {
                try await core.openFile(item: short) { _ in }
            }

            await folder.delete([short])
            let clock = ContinuousClock()
            let end = clock.now + .seconds(15)
            while folder.items.contains(where: \.isDamaged), clock.now < end {
                try await Task.sleep(for: .milliseconds(100))
                await folder.refresh()
            }
            #expect(folder.names == ["Whole.txt"], "\(String(describing: folder.problem))")
            folder.disappear()
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }
}
