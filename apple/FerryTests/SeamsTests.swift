import FerryCore
import Foundation
import Testing

@testable import Ferry

// The app's side of the core calls of docs/handoff/core-seams.md, over the
// stand-in core: thumbnails a store makes itself, search hits dressed as
// listings are, what a vault that skips unreadable entries refuses, damaged
// files, placeholder folders, and the report Diagnostics shares.

@Suite("Thumbnails: which rows are asked about (SPEC §9.6)")
@MainActor
struct ThumbnailWantsTests {
    @Test("Where the store makes its own pictures every file is asked about; elsewhere only what the app can draw")
    func fromStore() async throws {
        let core = BrowseFixture.core()
        let store = ThumbnailStore(core: core)
        // An archive: the app has no way to draw one, as it has for a
        // picture, a film, a PDF or an office document.
        let sheet = try await BrowseFixture.item(core, 2, "Backups/iPhone 2026-12-01.zip")
        let film = try await BrowseFixture.item(core, 2, "Photos/2026/Regatta.png")
        let folder = try await BrowseFixture.item(core, 2, "Documents")
        #expect(await store.wants(film))
        #expect(!(await store.wants(sheet)), "nothing can draw an archive on a plain server")
        #expect(try await core.thumbnail(item: sheet, large: false, priority: 1) == nil)

        // The same location on a store that draws its own, as Drive does.
        core.world.setStoreThumbnails(true, location: 2)
        store.forgetAll()
        #expect(await core.storeHasThumbnails(locationId: 2))
        #expect(await store.wants(sheet))
        #expect(try await core.thumbnail(item: sheet, large: false, priority: 1) != nil)
        #expect(await store.image(for: sheet, large: false) != nil, "the store's picture reaches the row")
        #expect(!(await store.wants(folder)), "never a folder")
    }

    @Test("Never a store's picture for a file inside a vault, whatever the vault is kept on")
    func neverInAVault() async throws {
        let core = BrowseFixture.core()
        core.world.setStoreThumbnails(true, location: 7)
        #expect(!(await core.storeHasThumbnails(locationId: 7)))
        let store = ThumbnailStore(core: core)
        let plan = try await BrowseFixture.item(core, 7, "Itinerary.md")
        #expect(!(await store.wants(plan)))
        let scan = try await BrowseFixture.item(core, 7, "Passport scan.png")
        #expect(await store.wants(scan), "its own thumbnail, made from what the vault decrypted, is still asked for")
    }

    @Test("No picture is asked for of a damaged file, nor of a file in iCloud that is not on this device")
    func neverReadForAPicture() async throws {
        let core = BrowseFixture.core()
        let store = ThumbnailStore(core: core)
        let place = BrowseFixture.place(1, "Photos/Fog.png")
        #expect(await store.wants(try await BrowseFixture.item(core, 1, place.path)))

        core.world.setCloud(
            place, CloudState(content: .notDownloaded, uploaded: true, uploading: false, percent: nil, error: nil))
        #expect(!(await store.wants(try await BrowseFixture.item(core, 1, place.path))), "that would download it")
        core.world.setCloud(
            place, CloudState(content: .downloaded, uploaded: true, uploading: false, percent: nil, error: nil))
        #expect(await store.wants(try await BrowseFixture.item(core, 1, place.path)))

        core.world.setDamaged(place)
        #expect(!(await store.wants(try await BrowseFixture.item(core, 1, place.path))))
    }
}

@Suite("Search hits are dressed as listings are (SPEC §17.5)")
@MainActor
struct SearchDressTests {
    @Test("A hit wears its mark, its star and its damage, and Ferry's own files are never hits")
    func dressed() async throws {
        let core = BrowseFixture.core()
        let marked = BrowseFixture.place(1, "Photos/Fog.png")
        core.world.setPlaceholder(marked, mark: .waitingToUpload, source: nil)
        _ = try await core.addFavourite(locationId: 1, path: "Photos/Gulls.png")
        core.world.setDamaged(BrowseFixture.place(1, "Photos/Nets.png"))

        let search = FolderSearchModel(ref: BrowseFixture.ref(1), core: core)
        search.debounce = .zero
        search.query = "png"
        await search.finished()
        let hits = Dictionary(uniqueKeysWithValues: search.hits.map { ($0.path, $0) })
        #expect(hits["Photos/Fog.png"]?.mark == .waitingToUpload)
        #expect(hits["Photos/Gulls.png"]?.isFavourite == true)
        #expect(hits["Photos/Nets.png"]?.isDamaged == true)
        #expect(hits["Photos/Lighthouse.png"]?.mark == nil && hits["Photos/Lighthouse.png"]?.isFavourite == false)
        // The row a hit is drawn with says the same as a listing's row.
        let spoken = ItemRow.spoken(try #require(hits["Photos/Nets.png"]))
        #expect(spoken.contains(String(localized: "Damaged")))

        search.query = "sync-trash"
        await search.finished()
        #expect(search.hits.isEmpty)
    }

    @Test("The count of hidden files leaves Ferry's own out, by the core's own count")
    func hiddenCount() async throws {
        let core = BrowseFixture.core()
        // One hidden file of the user's, beside Ferry's marker.
        _ = try core.world.write(BrowseFixture.place(1, "Music/.cover"), content: Data("x".utf8), replace: false)
        let page = try await core.browse(
            request: BrowseRequest(
                locationId: 1, path: "Music", sort: nil, showHidden: false, mode: .cacheOnly, offset: 0, limit: 100))
        #expect(page.hiddenCount == 2 && page.hiddenFerryOwn == 1)
        let music = await BrowseFixture.folder(core, 1, "Music")
        await music.setShowHidden(false)
        #expect(music.hiddenCount == 1, "one hidden file to offer, not two")
        await music.setShowHidden(true)
        #expect(music.names.contains(".cover") && !music.names.contains(".sync-trash"))
    }
}

@Suite("Damaged files: listed, never read (SPEC §10.4)")
@MainActor
struct DamagedFileTests {
    @Test("A damaged row has no size, is not opened, and a copy that includes it says which file and why")
    func refusedByName() async throws {
        let core = BrowseFixture.core()
        let torn = BrowseFixture.place(7, "Tickets/Train.pdf")
        core.world.setDamaged(torn)
        let folder = await BrowseFixture.folder(core, 7, "Tickets")
        let row = try #require(folder.items.first { $0.path == torn.path })
        #expect(row.isDamaged && row.size == nil)
        #expect(ItemRow.detail(row) == String(localized: "Damaged"))

        // Opening is refused by the core, by code.
        await #expect {
            _ = try await core.openFile(item: row) { _ in }
        } throws: { ($0 as? FerryError)?.code == "store.corrupt.damaged" }

        // A copy of the folder carries the rest and names the one it left.
        let notes = BrowseFixture.place(1, "Notes")
        let record = try await core.queueCopy(from: 7, paths: ["Tickets"], to: notes, clash: .ask)
        await core.world.settle()
        let report = try #require(await core.transferReport(id: record.id))
        #expect(report.failures.map(\.path) == [torn.path])
        let failure = try #require(report.failures.first?.error)
        #expect(failure.code == "store.corrupt.damaged" && failure.kind() == .corrupt)
        #expect(core.world.node(BrowseFixture.place(1, "Notes/Tickets/Ferry 14 March.pdf")) != nil, "the rest went")
        #expect(core.world.node(BrowseFixture.place(1, "Notes/Tickets/Train.pdf")) == nil)
    }

    @Test("The refusal is said in words of its own, not as data that 'did not arrive intact'")
    func words() {
        func error(_ code: String, _ make: (ErrorDetail) -> FerryError) -> FerryError {
            make(ErrorDetail(code: code, retryable: false, path: nil, message: nil))
        }
        let damaged = error("store.corrupt.damaged") { .Corrupt(detail: $0) }
        let corrupt = error("store.corrupt.checksum") { .Corrupt(detail: $0) }
        #expect(String(localized: damaged.headline) != String(localized: corrupt.headline))
        #expect(String(localized: damaged.advice).contains("renamed or deleted"))
        let skipping = error("sync.locked.skipping_unreadable") { .Locked(detail: $0) }
        let locked = error("vault.locked") { .Locked(detail: $0) }
        #expect(String(localized: skipping.headline) != String(localized: locked.headline))
        #expect(String(localized: skipping.advice) != String(localized: locked.advice))
        let waiting = error(CloudCode.notUploaded) { .Conflict(detail: $0) }
        #expect(String(localized: waiting.headline).contains("iCloud"))
    }

    @Test("No advice sends anyone to a log that cannot be exported")
    func noFalseAdvice() {
        let kinds: [FerryError] = [
            .Internal(detail: ErrorDetail(code: "x", retryable: false, path: nil, message: nil)),
            .Corrupt(detail: ErrorDetail(code: "x", retryable: false, path: nil, message: nil)),
            .Unreachable(detail: ErrorDetail(code: "x", retryable: false, path: nil, message: nil)),
        ]
        for error in kinds {
            let advice = String(localized: error.advice).lowercased()
            #expect(!advice.contains("log"), "\(advice)")
        }
        #expect(String(localized: kinds[0].advice).contains("Diagnostics"))
    }
}

@Suite("A placeholder folder opens the folder it stands for (SPEC §6.9, §17.3)")
@MainActor
struct PlaceholderFolderTests {
    @Test("Opening a folder that Don't Sync This left as a placeholder goes to its source, and says so on the way down")
    func opensTheSource() async throws {
        let core = BrowseFixture.core()
        // "Photos" on the phone stands for the films kept on the NAS.
        let here = BrowseFixture.place(1, "Photos")
        let there = BrowseFixture.place(2, "Films")
        core.world.setPlaceholder(here, source: there)
        let folder = await BrowseFixture.folder(core, 1)
        let row = try #require(folder.items.first { $0.path == "Photos" })
        #expect(row.kind == .folder && row.source == there && row.mark == .notOnThisDevice)

        let services = BrowseServices(core: core, drafts: MemoryDrafts(), lastPlace: nil)
        services.start()
        let pane = BrowsePane()
        pane.show(BrowseFixture.ref(1))
        var prompts = FolderPrompts()
        let actions = ItemActions(
            model: folder, services: services, pane: pane, prompts: .init(get: { prompts }, set: { prompts = $0 }))
        actions.open(row, among: folder.items)

        guard case .folder(let shown)? = pane.path.last else {
            Issue.record("no folder was opened: \(pane.path)")
            return
        }
        #expect(shown.locationId == 2 && shown.path == "Films", "the source's folder, not the empty placeholder")
        #expect(shown.viaPlaceholder)
        #expect(shown.child("1962").viaPlaceholder, "and every folder below it knows how it was reached")
        // What it shows is the source's files.
        let opened = FolderModel(ref: shown, core: core)
        await opened.load(.cacheThenRefresh)
        #expect(opened.names.contains("Trailer.mov"))
    }
}

@Suite("A vault open skipping damaged files: nothing is removed for good (SPEC §10.4)")
@MainActor
struct SkippingVaultTests {
    @Test("The session says which syncs are held, each conflict too, and it ends when the vault is unlocked normally")
    func saidAndFollowed() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        #expect(!session.isSkipping(5))
        core.syncWorld.setSkipping(true)
        core.world.send(.vaultUnlocked(vaultId: 1))
        await SyncFixture.eventually("the session hears that a vault was opened that way") { session.isSkipping(5) }
        let open = try await core.conflicts(syncId: nil, openOnly: true, after: nil, limit: 50).conflicts
        #expect(!open.isEmpty && open.allSatisfy(\.skippingUnreadable))
        #expect(open.allSatisfy { session.isSkipping($0) })

        core.syncWorld.setSkipping(false)
        core.world.send(.vaultLocked(vaultId: 1, reason: .user))
        await SyncFixture.eventually("and that it no longer is") { !session.isSkipping(5) }
        // The session's answer is the newer one: a record read earlier
        // does not keep a button off.
        #expect(open.allSatisfy { !session.isSkipping($0) })
    }

    @Test("What removes for good is refused by code and said in words; what removes nothing still works")
    func refused() async throws {
        let core = SyncFixture.core()
        core.syncWorld.setSkipping(true)
        func refusal(_ work: () async throws -> Void) async -> FerryError? {
            do {
                try await work()
                return nil
            } catch {
                return FerryError.from(error)
            }
        }
        let conflict = try #require(
            try await core.conflicts(syncId: nil, openOnly: true, after: nil, limit: 50).conflicts.first)
        let trashed = try await core.syncTrashSummary(syncId: 5).entries
        for choice in [ConflictChoice.keepHub, .keepTarget, .keepBoth] {
            let error = await refusal { _ = try await core.resolveConflict(id: conflict.id, choice: choice) }
            #expect(error?.code == "sync.locked.skipping_unreadable" && error?.kind() == .locked)
        }
        let emptying = await refusal { _ = try await core.emptySyncTrash(syncId: 5) }
        #expect(emptying?.code == "sync.locked.skipping_unreadable")
        #expect(
            await refusal {
                _ = try await core.exclude(syncId: 5, pairId: nil, path: "Music", isFolder: true, removeCopies: true)
            }?.code == "sync.locked.skipping_unreadable")
        #expect(
            await refusal { try await core.removeSync(id: 5, emptyTrash: true) }?.code
                == "sync.locked.skipping_unreadable")
        #expect(try await core.syncTrashSummary(syncId: 5).entries == trashed, "nothing left the trash")
        #expect(
            try await core.conflicts(syncId: nil, openOnly: true, after: nil, limit: 50).conflicts.contains {
                $0.id == conflict.id
            })

        // The screen that asks anyway says why, in the refusal's own words.
        let model = ConflictsModel(core: core, syncId: nil)
        await model.load()
        await model.resolve(conflict, .keepBoth)
        let said = try #require(model.problem)
        #expect(said.error?.code == "sync.locked.skipping_unreadable")

        // Leaving out while keeping the copies removes nothing, and works.
        let kept = try await core.exclude(syncId: 5, pairId: nil, path: "Music", isFolder: true, removeCopies: false)
        #expect(kept.removed == 0)
    }
}

@Suite("The diagnostic report (SPEC §16.2, §22.4)")
@MainActor
struct DiagnosticReportTests {
    @Test("It says what this copy of Ferry is and the state it is in, and names nothing of the person's")
    func namesNothing() async throws {
        let core = BrowseFixture.core()
        let report = await DiagnosticReport.gather(
            core: core, coreState: .running, network: "wifi", iCloudSignedIn: false,
            checks: [.init(name: "runtime", outcome: "passed")])
        let text = report.text
        #expect(text.contains(core.build.version))
        #expect(text.contains("core: running") && text.contains("network: wifi") && text.contains("runtime: passed"))
        let locations = try await core.locations()
        let connections = try await core.connections()
        let vaults = try await core.vaults()
        let syncs = try await core.syncs()
        #expect(text.contains("Locations (\(locations.count))") && text.contains("Syncs (\(syncs.count))"))
        #expect(!locations.isEmpty && !connections.isEmpty && !vaults.isEmpty && !syncs.isEmpty)

        // Every name, path and address the sample world holds is absent.
        var secrets = locations.flatMap { [$0.name, $0.path] } + connections.map(\.name) + vaults.map(\.vault.name)
        secrets += syncs.map(\.sync.settings.name)
        secrets += ["cloud.example", "Attic", "sam", "Films", "/Users/", "/var/"]
        for secret in secrets where secret.count > 2 {
            #expect(!text.contains(secret), "the report names “\(secret)”")
        }
        #expect(text.contains("No names, paths, addresses or file contents"))
    }

    @Test("What cannot be read is named by its code, and the rest is still written")
    func gaps() async throws {
        let core = BrowseFixture.core()
        core.syncWorld.failNext(
            with: .Internal(detail: ErrorDetail(code: "db.broken", retryable: false, path: nil, message: nil)))
        let report = await DiagnosticReport.gather(
            core: core, coreState: .failed(.unexpected(CocoaError(.fileNoSuchFile))), network: "offline",
            iCloudSignedIn: true)
        #expect(report.gaps == ["syncs: db.broken"])
        #expect(report.text.contains("Could not be read") && report.text.contains("not running (app.unexpected)"))
        #expect(!report.locations.isEmpty, "the rest is still there")
        #expect(report.text.contains("Self-test\n  not run in this session"))

        let file = try report.file()
        defer { try? FileManager.default.removeItem(at: file) }
        #expect(file.lastPathComponent.hasPrefix("Ferry-report-") && file.pathExtension == "txt")
        #expect(try String(contentsOf: file, encoding: .utf8) == report.text)
    }
}

@Suite("The core's licence notices (SPEC §19.8)")
struct CoreNoticesTests {
    private func sample() throws -> CoreNotices {
        let json = """
            {"format": 1,
             "crates": [
               {"name": "tokio", "version": "1.0.0", "licence": "MIT", "source": "https://github.com/tokio-rs/tokio", "texts": [0]},
               {"name": "uniffi", "version": "0.33.0", "licence": "MPL-2.0", "source": "https://github.com/mozilla/uniffi-rs", "texts": [1]}],
             "texts": [
               {"licence": "MIT", "name": "MIT License", "text": "Permission is hereby granted"},
               {"licence": "MPL-2.0", "name": "Mozilla Public License 2.0", "text": "Mozilla Public License Version 2.0"}]}
            """
        return try JSONDecoder().decode(CoreNotices.self, from: Data(json.utf8))
    }

    @Test("Each crate has its licence's text; an MPL crate says where its source is; crates are found by name")
    func shape() throws {
        let notices = try sample()
        let tokio = try #require(notices.crates.first { $0.name == "tokio" })
        #expect(notices.texts(of: tokio).map(\.licence) == ["MIT"])
        #expect(!CoreNotices.asksForSource(tokio))
        let uniffi = try #require(notices.crates.first { $0.name == "uniffi" })
        #expect(CoreNotices.asksForSource(uniffi) && !uniffi.source.isEmpty)
        #expect(notices.crates(matching: "TOK").map(\.name) == ["tokio"])
        #expect(notices.crates(matching: "").count == 2)
        let many = CoreNotices(
            crates: ["opendal-executor-tokio", "tokio", "tokio-util"].map {
                CoreNotices.Crate(name: $0, version: "1", licence: "MIT", source: "https://example.org", texts: [0])
            }, texts: notices.texts)
        #expect(
            many.crates(matching: "tokio").map(\.name) == ["tokio", "tokio-util", "opendal-executor-tokio"],
            "the crate of the name first, then those that begin with it")
        #expect(notices.crates(matching: "mpl").map(\.name) == ["uniffi"], "and by licence")
    }

    @Test("The app carries the generated notices: every crate with a text, tokio among them, MPL crates with a source")
    func bundled() throws {
        // `make ios-notices` writes the file before every build (project.sh).
        let notices = try #require(CoreNotices.load(), "CoreAcknowledgements.json is not in the app")
        #expect(notices.crates.count > 100)
        #expect(notices.crates.contains { $0.name == "tokio" })
        #expect(notices.crates.allSatisfy { !notices.texts(of: $0).isEmpty })
        let mpl = notices.crates.filter { CoreNotices.asksForSource($0) }
        #expect(!mpl.isEmpty && mpl.allSatisfy { $0.source.hasPrefix("https://") })
        #expect(!notices.crates.contains { $0.licence.contains("GPL") && !$0.licence.contains("MPL") })
    }

    @Test("libgit2's own licence ships whole: the exception, the GPL, and what is bundled with it")
    func libgit2() throws {
        let text = try #require(LibGit2Notice.text()?.text, "Acknowledgements-libgit2.txt is not in the app")
        for part in ["LINKING EXCEPTION", "GNU GENERAL PUBLIC LICENSE", "ZLib license", "PCRE", "llhttp"] {
            #expect(text.contains(part), "\(part)")
        }
        // A new libgit2 brings a new COPYING.
        let notices = try #require(CoreNotices.load())
        let binding = try #require(notices.crates.first { $0.name == "libgit2-sys" })
        #expect(binding.version.hasSuffix("+\(LibGit2Notice.version)"))
    }
}
