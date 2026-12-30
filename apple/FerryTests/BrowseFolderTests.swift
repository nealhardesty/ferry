import FerryCore
import Foundation
import Testing

@testable import Ferry

@Suite("The folder screen's model")
@MainActor
struct BrowseFolderTests {
    @Test("A folder lists folders first, by name, hidden files included (SPEC §17.4)")
    func listing() async {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1)
        #expect(model.phase == .loaded)
        #expect(model.items.prefix(4).map(\.name) == ["Music", "Notes", "Photos", "Projects"])
        #expect(model.items.dropFirst(4).allSatisfy { $0.kind != .folder })
        #expect(model.items.first { $0.name == ".tidewatch" }?.hidden == true)
        #expect(model.view.showHidden)
        #expect(model.hiddenCount == 0)
        #expect(model.total == model.items.count)
    }

    @Test("Hiding hidden files is one switch for the whole location, and the folder says how many it hides")
    func hiddenFiles() async {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1)
        await model.setShowHidden(false)
        #expect(!model.names.contains(".tidewatch"))
        #expect(!model.view.showHidden)
        #expect(model.hiddenCount == 1)

        // Another folder of the same location follows.
        let other = await BrowseFixture.folder(core, 1, "Projects/ferry")
        #expect(!other.names.contains(".gitignore"))
        #expect(other.hiddenCount == 1)
        // Another location does not.
        _ = try? core.world.write(BrowseFixture.place(2, ".cache"), content: Data(), replace: false)
        let nas = await BrowseFixture.folder(core, 2)
        #expect(nas.names.contains(".cache"))

        await model.setShowHidden(true)
        #expect(model.names.contains(".tidewatch"))
        #expect(model.hiddenCount == 0)
    }

    @Test("A folder remembers its own view and sort; choosing the same sort again reverses it")
    func viewSettings() async {
        let core = BrowseFixture.core()
        let photos = await BrowseFixture.folder(core, 1, "Photos")
        await photos.setView(.icons)
        await photos.setSort(.size)
        #expect(photos.view.view == .icons)
        #expect(photos.view.sort.key == .size)
        #expect(photos.view.sort.descending, "size starts with the largest")
        #expect(photos.items.first?.name == "Lighthouse.png")

        await photos.setSort(.size)
        #expect(!photos.view.sort.descending)
        #expect(photos.items.first?.name == "Fog.png")

        // A new model for the same folder finds the settings; a different
        // folder keeps the defaults.
        let again = await BrowseFixture.folder(core, 1, "Photos")
        #expect(again.view.view == .icons)
        #expect(again.view.sort.key == .size)
        let notes = await BrowseFixture.folder(core, 1, "Notes")
        #expect(notes.view.view == .list)
        #expect(notes.view.sort.key == .name)
    }

    @Test("An empty folder is loaded and empty, not an error")
    func emptyFolder() async {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1, "Notes/Empty")
        #expect(model.phase == .loaded)
        #expect(model.isEmpty)
    }

    @Test("A long folder arrives in pages")
    func paging() async throws {
        let core = BrowseFixture.core()
        for index in 61...450 {
            _ = try core.world.write(
                BrowseFixture.place(6, "Receipt \(index).pdf"), content: Data("x".utf8), replace: false)
        }
        let model = await BrowseFixture.folder(core, 6)
        #expect(model.total == 450)
        #expect(model.items.count == 200)
        #expect(model.hasMore)
        // Nothing is fetched until the end of the list is near.
        await model.loadMoreIfNeeded(after: try #require(model.items.first))
        #expect(model.items.count == 200)
        await model.loadMoreIfNeeded(after: try #require(model.items.last))
        #expect(model.items.count == 400)
        await model.loadMoreIfNeeded(after: try #require(model.items.last))
        #expect(model.items.count == 450)
        #expect(!model.hasMore)
        #expect(Set(model.items.map(\.path)).count == 450, "no row twice")
    }

    @Test("A locked vault shows nothing until it is unlocked, and nothing again once locked")
    func lockedVault() async throws {
        let core = BrowseFixture.core()
        let model = FolderModel(ref: BrowseFixture.ref(3), core: core)
        await model.appear()
        #expect(model.phase == .locked)
        #expect(model.items.isEmpty)

        let vault = try #require(try await core.vaults().first { $0.vault.locationId == 3 })
        _ = try await core.unlockVault(id: vault.vault.id, password: PreviewSetup.vaultPassword)
        await BrowseFixture.eventually("the folder appears when the vault opens") { model.phase == .loaded }
        #expect(model.names.contains("Passport.pdf"))

        model.selection = ["Passport.pdf"]
        _ = try await core.lockVault(id: vault.vault.id)
        await BrowseFixture.eventually("the folder empties when the vault locks") { model.phase == .locked }
        #expect(model.items.isEmpty)
        #expect(model.selection.isEmpty)
        model.disappear()
    }

    @Test("A location that is not answering lists from the cache and says why")
    func offline() async {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 5)
        #expect(model.phase == .loaded)
        #expect(!model.items.isEmpty)
        #expect(model.staleBecause != nil)
    }

    @Test("A folder that cannot be read is an error; one already on screen keeps its rows")
    func failures() async {
        let core = BrowseFixture.core()
        let place = BrowseFixture.place(2, "Documents")
        core.world.fail(place, with: .previewUnreachable)
        let fresh = await BrowseFixture.folder(core, 2, "Documents")
        guard case .failed(let error) = fresh.phase else {
            Issue.record("expected a failure, got \(fresh.phase)")
            return
        }
        #expect(error.kind() == .unreachable)

        core.world.fail(place, with: nil)
        await fresh.refresh()
        #expect(fresh.phase == .loaded)
        let count = fresh.items.count
        core.world.fail(place, with: .previewUnreachable)
        await fresh.refresh()
        #expect(fresh.phase == .loaded)
        #expect(fresh.items.count == count, "what was listed stays")
        #expect(fresh.staleBecause != nil)
    }

    @Test("Rename changes the name at once; a name that is taken is refused and nothing is replaced")
    func rename() async throws {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1)
        let shopping = try #require(model.items.first { $0.name == "Shopping.txt" })
        #expect(await model.rename(shopping, to: "  Chandlery.txt "))
        #expect(model.names.contains("Chandlery.txt"))
        #expect(!model.names.contains("Shopping.txt"))

        let renamed = try #require(model.items.first { $0.name == "Chandlery.txt" })
        let before = core.world.node(BrowseFixture.place(1, "Crossing log.md"))?.content
        #expect(await model.rename(renamed, to: "Crossing log.md") == false)
        #expect(model.problem?.error.kind() == .conflict)
        #expect(model.names.contains("Chandlery.txt"))
        #expect(core.world.node(BrowseFixture.place(1, "Crossing log.md"))?.content == before)
    }

    @Test("Rename from a search result renames the file in its own folder, not into the folder searched from")
    func renameFromElsewhere() async throws {
        let core = BrowseFixture.core()
        // The folder searched from is the top; the file is one folder down.
        let top = await BrowseFixture.folder(core, 2)
        let inside = await BrowseFixture.folder(core, 2, "Documents")
        let notes = try #require(inside.items.first { $0.name == "Notes.txt" })
        #expect(await top.rename(notes, to: "Minutes.txt"))
        #expect(core.world.node(BrowseFixture.place(2, "Documents/Minutes.txt")) != nil)
        #expect(core.world.node(BrowseFixture.place(2, "Documents/Notes.txt")) == nil)
        #expect(core.world.node(BrowseFixture.place(2, "Minutes.txt")) == nil, "it did not move to the top")
        // The names taken where the sheet is shown are the file's own folder's, or none known.
        #expect(top.names(besides: notes) == nil)
        #expect(inside.names(besides: notes) == inside.names)
    }

    @Test("New folder and new file appear in the folder; a new file never replaces one")
    func newThings() async throws {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1, "Notes")
        #expect(await model.newFolder(named: "Drafts"))
        #expect(model.items.first { $0.name == "Drafts" }?.kind == .folder)

        let made = try #require(await model.newFile(named: "Log.md", content: Data("# Log\n".utf8)))
        #expect(made.path == "Notes/Log.md")
        #expect(model.names.contains("Log.md"))

        #expect(await model.newFile(named: "Ideas.txt") == nil)
        #expect(model.problem != nil)
        #expect(core.world.node(BrowseFixture.place(1, "Notes/Ideas.txt"))?.content?.isEmpty == false)
    }

    @Test("Delete goes through the queue and the rows leave when it has run")
    func delete() async throws {
        let core = BrowseFixture.core()
        let model = FolderModel(ref: BrowseFixture.ref(1, "Photos"), core: core)
        await model.appear()
        model.isSelecting = true
        model.selection = ["Photos/Fog.png", "Photos/Nets.png"]
        #expect(model.selectedItems.count == 2)
        await model.delete(model.selectedItems)
        #expect(!model.isSelecting)
        await core.world.settle()
        await BrowseFixture.eventually("the listing follows the job") { !model.names.contains("Fog.png") }
        #expect(!model.names.contains("Nets.png"))
        #expect(model.names.contains("Gulls.png"))
        #expect(model.selection.isEmpty, "a row that is gone is no longer selected")
        model.disappear()
    }

    @Test("Copy and move run through the queue; a move takes the source away")
    func copyAndMove() async {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1)
        await model.transfer(["Shopping.txt"], from: 1, to: BrowseFixture.place(2, "Shared"), move: false)
        await core.world.settle()
        #expect(core.world.names(in: BrowseFixture.place(2, "Shared")) == ["Shopping.txt"])
        #expect(core.world.node(BrowseFixture.place(1, "Shopping.txt")) != nil)

        await model.transfer(["Notes"], from: 1, to: BrowseFixture.place(2, "Shared"), move: true)
        await core.world.settle()
        #expect(core.world.names(in: BrowseFixture.place(2, "Shared")) == ["Notes", "Shopping.txt"])
        #expect(core.world.node(BrowseFixture.place(2, "Shared/Notes/Ideas.txt")) != nil)
        #expect(core.world.node(BrowseFixture.place(1, "Notes")) == nil)
    }

    @Test("Duplicate and compress make a new item beside the old; nothing is replaced")
    func duplicateAndCompress() async throws {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1)
        let shopping = try #require(model.items.first { $0.name == "Shopping.txt" })
        await model.duplicate(shopping)
        await model.compress([shopping])
        await core.world.settle()
        let names = core.world.names(in: BrowseFixture.place(1, ""))
        #expect(names.contains("Shopping.txt"))
        #expect(names.filter { $0.hasPrefix("Shopping") }.count == 3, "\(names)")
        #expect(names.contains { $0.hasPrefix("Shopping") && $0.hasSuffix(".zip") })
    }

    @Test("Files from outside are added; a name that is taken gets a number")
    func importing() async throws {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1, "Notes")
        let folder = FileManager.default.temporaryDirectory.appending(path: "ferry-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let outside = folder.appending(path: "Ideas.txt")
        try Data("from outside\n".utf8).write(to: outside)

        await model.importFiles([outside])
        #expect(model.problem == nil)
        #expect(model.names.contains("Ideas.txt"))
        #expect(model.names.contains("Ideas 2.txt"), "\(model.names)")
        #expect(
            core.world.node(BrowseFixture.place(1, "Notes/Ideas 2.txt"))?.content == Data("from outside\n".utf8))
        #expect(core.world.node(BrowseFixture.place(1, "Notes/Ideas.txt"))?.content != Data("from outside\n".utf8))
    }

    @Test("A folder is added to Favourites and taken out again")
    func favourites() async throws {
        let core = BrowseFixture.core()
        let model = FolderModel(ref: BrowseFixture.ref(1, "Notes"), core: core)
        await model.appear()
        #expect(!model.isFavourite)
        await model.toggleFavourite()
        #expect(model.isFavourite)
        #expect(try await core.favourites().contains { $0.locationId == 1 && $0.path == "Notes" })
        await model.toggleFavourite()
        #expect(!model.isFavourite)

        // Opening a folder puts it in Recents.
        #expect(try await core.recents(folders: true, limit: 10).first?.path == "Notes")
        model.disappear()
    }

    @Test("A location that takes no writes says so, so the screen offers nothing that would change it")
    func readOnly() async {
        let core = BrowseFixture.core()
        let archive = FolderModel(ref: BrowseFixture.ref(4), core: core)
        await archive.appear()
        #expect(!archive.canWrite)
        archive.disappear()
        let phone = FolderModel(ref: BrowseFixture.ref(1), core: core)
        await phone.appear()
        #expect(phone.canWrite)
        phone.disappear()
    }

    @Test("Select All selects what is listed; toggling a row takes it out")
    func selection() async throws {
        let core = BrowseFixture.core()
        let model = await BrowseFixture.folder(core, 1, "Photos")
        model.selectAll()
        #expect(model.isSelecting)
        #expect(model.selection.count == model.items.count)
        model.toggle(try #require(model.items.first))
        #expect(model.selection.count == model.items.count - 1)
        model.isSelecting = false
        #expect(model.selection.isEmpty, "leaving selection clears it")
    }
}

@Suite("Names, kinds and drops")
struct BrowseNamesTests {
    @Test("Paths join, split and break into crumbs")
    func paths() {
        #expect(FileNames.join("", "a.txt") == "a.txt")
        #expect(FileNames.join("Notes", "a.txt") == "Notes/a.txt")
        #expect(FileNames.parent(of: "Notes/Old/a.txt") == "Notes/Old")
        #expect(FileNames.parent(of: "a.txt") == "")
        #expect(FileNames.name(of: "Notes/Old/a.txt") == "a.txt")
        #expect(FileNames.crumbs(of: "Notes/Old").map(\.path) == ["Notes", "Notes/Old"])
        #expect(FileNames.crumbs(of: "").isEmpty)
        #expect(FileNames.extension(of: "Archive.TAR.GZ") == "gz")
        #expect(FileNames.extension(of: ".gitignore") == "")
        #expect(FileNames.split("Report.final.pdf").stem == "Report.final")
        #expect(FileNames.split("Report.final.pdf").dotExtension == ".pdf")
    }

    @Test("A numbered name keeps its extension; a conflict copy follows SPEC §6.7")
    func numbering() {
        #expect(FileNames.numbered("Ideas.txt", 1) == "Ideas.txt")
        #expect(FileNames.numbered("Ideas.txt", 2) == "Ideas 2.txt")
        #expect(FileNames.numbered("Makefile", 3) == "Makefile 3")
        let date = Date(timeIntervalSince1970: 1_781_000_000)
        let copy = FileNames.conflictCopy(of: "Ideas.txt", side: "iPhone", at: date)
        #expect(copy.hasPrefix("Ideas (conflict, iPhone, 2026-"))
        #expect(copy.hasSuffix(").txt"))
    }

    @Test("A name is refused when it is empty, has a slash, is dots, or is taken by another item")
    func nameProblems() {
        let taken: Set<String> = ["Ideas.txt", "Notes"]
        #expect(FileNames.problem(with: "  ", taken: taken) == .empty)
        #expect(FileNames.problem(with: "a/b", taken: taken) == .slash)
        #expect(FileNames.problem(with: "..", taken: taken) == .dots)
        #expect(FileNames.problem(with: "Ideas.txt", taken: taken) == .taken)
        #expect(FileNames.problem(with: "Ideas.txt", taken: taken, renaming: "Ideas.txt") == nil)
        #expect(FileNames.problem(with: "New.txt", taken: taken) == nil)
    }

    @Test("Kinds come from the extension, whatever its case")
    func kinds() {
        #expect(FileKind(extension: "PNG") == .image)
        #expect(FileKind(extension: "mkv") == .video)
        #expect(FileKind(extension: "wav") == .audio)
        #expect(FileKind(extension: "pdf") == .pdf)
        #expect(FileKind(extension: "md") == .markdown)
        #expect(FileKind(extension: "swift") == .code)
        #expect(FileKind(extension: "zip") == .archive)
        #expect(FileKind(extension: "xlsx") == .spreadsheet)
        #expect(FileKind(extension: "") == .other)
    }

    @Test("The question before a delete says what a folder holds, and says nothing it does not know")
    @MainActor func deleteWarning() async throws {
        let core = BrowseFixture.core()
        let folder = try await BrowseFixture.item(core, 1, "Notes")
        var request = DeleteRequest(items: [folder])
        #expect(request.warning() == "This cannot be undone.")
        var sizes: [SelectionSize?] = []
        for await size in ItemActions.sizes(of: [folder], core: core, patience: .seconds(60)) { sizes.append(size) }
        let size = try #require(sizes.first ?? nil)
        #expect(sizes.count == 1 && size.files > 1 && size.bytes > 0, "in time: known when it is asked")
        request.size = SelectionSize(files: 12, folders: 2, bytes: 34_000_000)
        #expect(request.warning() == "12 files, 34 MB. This cannot be undone.")
        request.size = SelectionSize(files: 1, folders: 1, bytes: 2_000)
        #expect(request.warning() == "1 file, 2 kB. This cannot be undone.")
        request.size = SelectionSize(files: 0, folders: 1, bytes: 0)
        #expect(request.warning() == "This cannot be undone.", "an empty folder")
    }

    @Test("A server that is slow to count does not hold the question back")
    @MainActor func deleteWarningLate() async throws {
        let core = BrowseFixture.core()
        let folder = try await BrowseFixture.item(core, 1, "Notes")
        core.world.listDelay = .milliseconds(400)
        var sizes: [SelectionSize?] = []
        for await size in ItemActions.sizes(of: [folder], core: core, patience: .milliseconds(1)) {
            sizes.append(size)
        }
        #expect(sizes.count == 2)
        #expect(sizes.first == .some(nil) && (sizes.last ?? nil) != nil)
    }

    @Test("Rows dropped in their own location move, onto another they copy, and onto themselves do nothing")
    func drops() {
        let rows = DroppedThing.items(
            DraggedItems(locationId: 1, paths: ["Photos/Fog.png", "Notes"], name: "2 items"))
        #expect(
            DropPlan.plan(for: [rows], onto: ItemPlace(locationId: 1, path: "Projects"))
                == [.transfer(location: 1, paths: ["Photos/Fog.png", "Notes"], move: true)])
        #expect(
            DropPlan.plan(for: [rows], onto: ItemPlace(locationId: 2, path: ""))
                == [.transfer(location: 1, paths: ["Photos/Fog.png", "Notes"], move: false)])
        // Onto the folder it is already in: only the other row moves.
        #expect(
            DropPlan.plan(for: [rows], onto: ItemPlace(locationId: 1, path: "Photos"))
                == [.transfer(location: 1, paths: ["Notes"], move: true)])
        // A folder is never moved into itself.
        #expect(
            DropPlan.plan(for: [rows], onto: ItemPlace(locationId: 1, path: "Notes/Empty"))
                == [.transfer(location: 1, paths: ["Photos/Fog.png"], move: true)])
        #expect(
            DropPlan.plan(
                for: [.items(DraggedItems(locationId: 1, paths: ["Notes"], name: "Notes"))],
                onto: ItemPlace(locationId: 1, path: "")
            ).isEmpty)
        let outside = URL(filePath: "/tmp/a.txt")
        #expect(
            DropPlan.plan(for: [.file(outside)], onto: ItemPlace(locationId: 1, path: "")) == [.importing([outside])])
    }
}
