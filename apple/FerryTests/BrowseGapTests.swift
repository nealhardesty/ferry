import FerryCore
import Foundation
import Testing
import UIKit
import UniformTypeIdentifiers

@testable import Ferry

@Suite("Ferry's own files stay out of Browse")
@MainActor
struct OwnFilesTests {
    @Test("The rows the core marks as Ferry's own are left out; the ignore file and everything else are the user's")
    func marked() async throws {
        let core = BrowseFixture.core()
        let marker = try await BrowseFixture.item(core, 1, "Music/.sync-trash")
        #expect(marker.isFerryInternal)
        _ = try? core.world.write(BrowseFixture.place(1, "Music/.syncignore"), content: Data(), replace: false)
        let ignore = try await BrowseFixture.item(core, 1, "Music/.syncignore")
        let song = try await BrowseFixture.item(core, 1, "Music/Harbour bell.wav")
        #expect(!ignore.isFerryInternal, "the ignore file is the user's to edit")
        let shown = OwnFiles.visible([marker, ignore, song])
        #expect(shown.items.map(\.name) == [".syncignore", "Harbour bell.wav"])
        #expect(shown.left == 1)
    }

    @Test("The two refusals about Ferry's own things have words of their own")
    func words() {
        func error(_ code: String) -> FerryError {
            .Conflict(detail: ErrorDetail(code: code, retryable: false, path: nil, message: nil))
        }
        let plain = String(localized: error("something.else").headline)
        #expect(String(localized: error("files.ferry-own").headline) != plain)
        #expect(String(localized: error("location.hidden").headline) != plain)
        #expect(String(localized: error("files.ferry-own").advice) != String(localized: error("something.else").advice))
    }

    @Test("A folder never lists them, hidden files shown or not, and does not count them as hidden")
    func listing() async {
        let core = BrowseFixture.core()
        #expect(core.world.node(BrowseFixture.place(1, "Music/.sync-trash")) != nil, "the sample has a trash")
        let music = await BrowseFixture.folder(core, 1, "Music")
        #expect(music.view.showHidden)
        #expect(!music.names.contains(".sync-trash"))
        #expect(music.names.contains("Harbour bell.wav"))
        #expect(music.total == music.items.count)
        await music.setShowHidden(false)
        #expect(music.hiddenCount == 0, "what is never shown is not offered as hidden")
        await music.setShowHidden(true)

        _ = try? core.world.write(
            BrowseFixture.place(1, "Music/.syncignore"), content: Data("*.tmp\n".utf8), replace: false)
        await music.load(.refresh)
        #expect(music.names.contains(".syncignore"))
    }

    @Test("Search does not find them either")
    func search() async {
        let core = BrowseFixture.core()
        let search = FolderSearchModel(ref: BrowseFixture.ref(1), core: core)
        search.debounce = .zero
        search.includeHidden = true
        search.query = "Old tune"
        await search.finished()
        #expect(search.hits.isEmpty)
    }
}

@Suite("Placeholders open what they stand for (SPEC §6.9, §17.1)")
@MainActor
struct PlaceholderTests {
    @Test("A placeholder row carries its source, and opening a file placeholder opens the real file where it is kept")
    func opensSource() async throws {
        let core = BrowseFixture.core()
        // "Timetable 2026.pdf" on the phone stands for the film on the NAS.
        let here = BrowseFixture.place(1, "Timetable 2026.pdf")
        let there = BrowseFixture.place(2, "Films/The Crossing (1962).mp4")
        core.world.setPlaceholder(here, source: there)
        let folder = await BrowseFixture.folder(core, 1)
        let row = try #require(folder.items.first { $0.path == here.path })
        #expect(row.mark == .notOnThisDevice)
        #expect(row.source == there)

        let services = BrowseServices(core: core, drafts: MemoryDrafts(), lastPlace: nil)
        try await services.openSource(of: row)
        let shown = try #require(services.viewer)
        #expect(shown.items.map(\.locationId) == [2])
        #expect(shown.items.map(\.path) == [there.path])
        #expect(shown.items.first?.source == nil, "what opens is the real file, not another placeholder")
    }

    @Test("A folder reached through a placeholder says so all the way down")
    func viaPlaceholder() {
        var ref = FolderRef(locationId: 2, path: "Films", locationName: "NAS")
        #expect(!ref.viaPlaceholder)
        ref.viaPlaceholder = true
        #expect(ref.child("1962").viaPlaceholder)
        #expect(ref.at("").viaPlaceholder)
    }

    @Test("A source that is gone is an error, not a blank viewer")
    func sourceGone() async throws {
        let core = BrowseFixture.core()
        let here = BrowseFixture.place(1, "Shopping.txt")
        core.world.setPlaceholder(here, source: BrowseFixture.place(2, "Films/No such film.mp4"))
        let folder = await BrowseFixture.folder(core, 1)
        let row = try #require(folder.items.first { $0.path == here.path })
        let services = BrowseServices(core: core, drafts: MemoryDrafts(), lastPlace: nil)
        await #expect(throws: (any Error).self) { try await services.openSource(of: row) }
        #expect(services.viewer == nil)
    }

    @Test("Sync This Again takes back the exclusion that left the item out, and only that one")
    func syncAgain() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let before = try await core.exclusions(syncId: 5)
        #expect(before.map(\.path) == ["Films"])
        let others = try await core.exclusions(syncId: 2)

        let taken = await SyncEntry.syncAgain(locationId: 2, path: "Films", syncs: session, core: core)
        #expect(taken == 1)
        #expect(try await core.exclusions(syncId: 5).isEmpty)
        #expect(try await core.exclusions(syncId: 2) == others, "another sync's exclusions are left alone")
        #expect(await SyncEntry.syncAgain(locationId: 2, path: "Films", syncs: session, core: core) == 0)
    }

    @Test("Command R finds the syncs a folder is part of")
    func carrying() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let onPhone = SyncEntry.syncs(carrying: 1, path: "Photos", in: session).map(\.sync.id)
        #expect(onPhone.contains(2), "Photos to NAS has the phone as its hub")
        #expect(!onPhone.contains(5), "Travel plans does not touch the phone")
        #expect(SyncEntry.syncs(carrying: 99, path: "", in: session).isEmpty)
    }
}

@Suite("Dragging several rows (SPEC §22.8)")
@MainActor
struct MultiDragTests {
    @Test("Each selected row is dragged as an item of its own, so another app is given every file")
    func each() async {
        let core = BrowseFixture.core()
        let folder = await BrowseFixture.folder(core, 1, "Photos")
        let all = folder.items.filter { $0.kind != .folder }
        #expect(all.count >= 2)
        let dragged = DraggedItems.each(of: all.map(\.path), in: folder.items)
        #expect(dragged.count == all.count)
        #expect(dragged.allSatisfy { $0.paths.count == 1 })
        #expect(Set(dragged.map(\.id)) == Set(all.map(\.path)), "each has an identity of its own")
        #expect(dragged.map(\.name) == all.map(\.name), "and its own file name for the other app")
        #expect(DraggedItems.each(of: ["Photos/No such.png"], in: folder.items).isEmpty)
    }

    @Test("Dropped together in Ferry they are still one job, in order, each once")
    func oneJob() {
        let rows: [DroppedThing] = ["Photos/Fog.png", "Notes", "Photos/Fog.png", "Shopping.txt"].map {
            .items(DraggedItems(locationId: 1, paths: [$0], name: FileNames.name(of: $0)))
        }
        #expect(
            DropPlan.plan(for: rows, onto: ItemPlace(locationId: 2, path: ""))
                == [.transfer(location: 1, paths: ["Photos/Fog.png", "Notes", "Shopping.txt"], move: false)])
        // Rows of two locations in one drop are a job for each.
        let mixed = rows + [.items(DraggedItems(locationId: 2, paths: ["Films"], name: "Films"))]
        let plan = DropPlan.plan(for: mixed, onto: ItemPlace(locationId: 3, path: ""))
        #expect(plan.count == 2)
    }
}

@Suite("Paste, the last place, quick actions, and what a folder says of its store")
@MainActor
struct BrowsePolishTests {
    @Test("What the clipboard holds decides what is pasted: a file before a picture before text")
    func clipboardKinds() {
        #expect(Clipboard.kind(of: [.fileURL, .png]) == .file)
        #expect(Clipboard.kind(of: [.png, .utf8PlainText]) == .image(.png))
        #expect(Clipboard.kind(of: [.utf8PlainText]) == .text)
        #expect(Clipboard.kind(of: [.url]) == .text)
        #expect(Clipboard.kind(of: [.pdf]) == .file)
        #expect(Clipboard.kind(of: []) == .nothing)
    }

    @Test("A pasted thing with no name gets one that is free")
    func clipboardNames() {
        #expect(Clipboard.name(base: "Pasted Text", extension: "txt", taken: []) == "Pasted Text.txt")
        #expect(
            Clipboard.name(base: "Pasted Text", extension: "txt", taken: ["Pasted Text.txt", "Pasted Text 2.txt"])
                == "Pasted Text 3.txt")
        #expect(Clipboard.name(base: "Notes", extension: "", taken: ["Notes"]) == "Notes 2")
    }

    @Test("Copied text and a copied picture become files, and land in the folder through the queue")
    func paste() async throws {
        let text = NSItemProvider(object: "Rope, 20 m" as NSString)
        let png = PreviewContent.picture(named: "Fog.png", side: 32)
        let picture = NSItemProvider()
        picture.registerDataRepresentation(for: .png, visibility: .all) { done in
            done(png, nil)
            return nil
        }
        let urls = await Clipboard.files(from: [text, picture], taken: ["Pasted Text.txt"])
        #expect(urls.map(\.lastPathComponent) == ["Pasted Text 2.txt", "Pasted Image.png"])
        #expect(try String(contentsOf: #require(urls.first), encoding: .utf8) == "Rope, 20 m")

        let core = BrowseFixture.core()
        let folder = await BrowseFixture.folder(core, 1, "Notes/Empty")
        await folder.importFiles(urls)
        await BrowseFixture.eventually("the pasted files arrive") {
            core.world.node(BrowseFixture.place(1, "Notes/Empty/Pasted Text 2.txt")) != nil
                && core.world.node(BrowseFixture.place(1, "Notes/Empty/Pasted Image.png")) != nil
        }
        #expect(
            core.world.node(BrowseFixture.place(1, "Notes/Empty/Pasted Text 2.txt"))?.content == Data("Rope, 20 m".utf8)
        )
    }

    @Test("The app remembers the place and the folder, and never a folder inside a vault")
    func restoration() throws {
        let name = "ferry.test." + UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        #expect(Restoration.load(from: defaults) == nil)

        let plain = Restoration.record(place: .browse, folder: (1, "Photos"), keepsFolder: true)
        Restoration.save(plain, to: defaults)
        #expect(Restoration.load(from: defaults) == LastPlace(place: "browse", locationId: 1, path: "Photos"))

        let vault = Restoration.record(place: .browse, folder: (3, "Tax/2026"), keepsFolder: false)
        Restoration.save(vault, to: defaults)
        let kept = try #require(Restoration.load(from: defaults))
        #expect(kept.locationId == nil && kept.path == nil, "a vault's folder names are not written down")
        let written = try #require(defaults.data(forKey: "FerryLastPlace"))
        #expect(!String(decoding: written, as: UTF8.self).contains("Tax"))

        Restoration.save(Restoration.record(place: .syncs, folder: nil, keepsFolder: false), to: defaults)
        #expect(Restoration.load(from: defaults)?.place == "syncs")
        Restoration.forget(in: defaults)
        #expect(Restoration.load(from: defaults) == nil)
    }

    @Test("Browse goes back to the folder it was left in; a vault's inside is neither remembered nor returned to")
    func restoring() async {
        let core = BrowseFixture.core()
        let back = BrowseServices(
            core: core, drafts: MemoryDrafts(), lastPlace: LastPlace(place: "browse", locationId: 1, path: "Photos"))
        await back.reloadDefinitions()
        back.restoreLastFolder()
        #expect(back.pane.current?.locationId == 1)
        #expect(back.pane.current?.path == "Photos")
        #expect(back.pane.current.map(back.mayRemember) == true)

        // Papers (3) is the inside of a vault.
        let vault = BrowseServices(
            core: core, drafts: MemoryDrafts(), lastPlace: LastPlace(place: "browse", locationId: 3, path: "Tax"))
        await vault.reloadDefinitions()
        vault.restoreLastFolder()
        #expect(vault.pane.current == nil)
        #expect(!vault.mayRemember(BrowseFixture.ref(3, "Tax")))

        // A location that has since been removed.
        let gone = BrowseServices(
            core: core, drafts: MemoryDrafts(), lastPlace: LastPlace(place: "browse", locationId: 404, path: ""))
        await gone.reloadDefinitions()
        gone.restoreLastFolder()
        #expect(gone.pane.current == nil)
    }

    @Test("Each action on the icon opens a place, and an unknown one is refused")
    func quickActions() {
        #expect(QuickAction.syncs.place == .syncs)
        #expect(QuickAction.recents.place == .recents)
        #expect(QuickAction.transfers.place == .browse)
        let inbox = QuickActionInbox()
        #expect(inbox.take(UIApplicationShortcutItem(type: QuickAction.recents.rawValue, localizedTitle: "Recents")))
        #expect(inbox.pending == .recents)
        #expect(!inbox.take(UIApplicationShortcutItem(type: "com.example.other", localizedTitle: "Other")))
        #expect(inbox.pending == .recents)

        // The ones Info.plist declares are the ones the app answers.
        let declared = Bundle.main.object(forInfoDictionaryKey: "UIApplicationShortcutItems") as? [[String: Any]] ?? []
        let types = declared.compactMap { $0["UIApplicationShortcutItemType"] as? String }
        #expect(Set(types) == Set(QuickAction.allCases.map(\.rawValue)))
    }

    @Test("The background modes and task identifiers declared are the ones the code registers (SPEC §19.4)")
    func backgroundModes() {
        let modes = Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String] ?? []
        #expect(Set(modes) == ["fetch", "processing", "audio"])
        let permitted =
            Bundle.main.object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String] ?? []
        #expect(
            Set(permitted) == [
                BackgroundTaskID.refresh, BackgroundTaskID.processing, BackgroundTaskID.continuedWildcard,
            ])
    }

    @Test("A folder says how much room its store has left, when the store says")
    func freeSpace() async {
        let core = BrowseFixture.core()
        let folder = await BrowseFixture.folder(core, 1)
        await folder.appear()
        #expect(folder.freeBytes == 86_800_000_000)
        folder.disappear()
    }

    @Test("A job that ends is counted once, for the tap in the hand")
    func haptics() async throws {
        let core = BrowseFixture.core()
        let transfers = TransfersModel(core: core)
        core.world.pace = .milliseconds(5)
        transfers.start()
        await transfers.reload()
        let before = transfers.finishedWell
        _ = try await core.queueDuplicate(locationId: 1, path: "Shopping.txt")
        await BrowseFixture.eventually("the copy finishes") { transfers.finishedWell == before + 1 }
        #expect(transfers.finishedBadly == 0)
    }
}
