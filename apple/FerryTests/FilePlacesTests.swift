import FerryCore
import Foundation
import Testing

@testable import Ferry

/// A file opened from Recents, Favorites or a search, and the way to its
/// folder (SPEC §16.2, "The next file").
@Suite("Files opened from outside their folder")
@MainActor
struct FilePlacesTests {
    private func services(_ core: PreviewCore) async -> BrowseServices {
        let services = BrowseServices(core: core, lastPlace: nil)
        await services.reloadDefinitions()
        _ = core.world.takeAsked()
        return services
    }

    private func names(_ pane: BrowsePane) -> [String] { pane.viewer?.items.map(\.name) ?? [] }

    private func shown(_ pane: BrowsePane) -> String? { pane.viewer.map { $0.items[$0.index].name } }

    // MARK: The next file

    @Test("The files of its folder are a swipe away, in the folder's own order, and no server is asked for them")
    func order() async throws {
        let core = BrowseFixture.core()
        let services = await services(core)
        let pane = services.deck.main
        try await services.open(BrowseFixture.place(1, "Photos/Lighthouse.png"), in: pane)
        let folder = await BrowseFixture.folder(core, 1, "Photos")
        #expect(names(pane) == folder.items.map(\.name))
        #expect(names(pane).count == 9)
        #expect(shown(pane) == "Lighthouse.png")

        await folder.setSort(.size)
        _ = core.world.takeAsked()
        try await services.open(BrowseFixture.place(1, "Photos/Lighthouse.png"), in: pane)
        #expect(names(pane) == folder.items.map(\.name), "the folder's order is another now")
        #expect(shown(pane) == "Lighthouse.png")
        #expect(core.world.takeAsked() == [.cacheOnly])
    }

    @Test("Folders, texts, damaged files and what is not on this device are passed over")
    func passedOver() async throws {
        let core = BrowseFixture.core()
        core.world.setDamaged(BrowseFixture.place(2, "Documents/Insurance.pdf"))
        core.world.setPlaceholder(
            BrowseFixture.place(2, "Documents/Letter.docx"), source: BrowseFixture.place(1, "Letter.docx"))
        let services = await services(core)
        let pane = services.deck.main
        try await services.open(BrowseFixture.place(2, "Documents/Lease 2026.pdf"), in: pane)
        #expect(names(pane) == ["Budget.xlsx", "Lease 2026.pdf"])
        // A text opens by itself, as from its folder.
        try await services.open(BrowseFixture.place(2, "Documents/Notes.txt"), in: pane)
        #expect(names(pane) == ["Notes.txt"])
    }

    @Test(
        "A folder on a server that was never listed is not asked about: the file opens alone. One on this device is read"
    )
    func neverListed() async throws {
        let core = BrowseFixture.core()
        let services = await services(core)
        let pane = services.deck.main
        core.world.setUnlisted(BrowseFixture.place(2, "Documents"))
        try await services.open(BrowseFixture.place(2, "Documents/Lease 2026.pdf"), in: pane)
        #expect(names(pane) == ["Lease 2026.pdf"])
        #expect(!core.world.takeAsked().contains(.refresh))

        core.world.setUnlisted(BrowseFixture.place(1, "Photos"))
        try await services.open(BrowseFixture.place(1, "Photos/Fog.png"), in: pane)
        #expect(names(pane).count == 9)
        #expect(shown(pane) == "Fog.png")
    }

    @Test("A list that does not come does not hold the file back")
    func slow() async throws {
        let core = BrowseFixture.core()
        let services = await services(core)
        core.world.listDelay = .seconds(30)
        let clock = ContinuousClock()
        let took = try await clock.measure {
            try await services.open(BrowseFixture.place(2, "Documents/Lease 2026.pdf"), in: services.deck.main)
        }
        #expect(names(services.deck.main) == ["Lease 2026.pdf"])
        #expect(took < .seconds(5), "it took \(took)")
    }

    @Test("A file that is gone and one in a locked vault say so, and nothing is opened")
    func gone() async throws {
        let core = BrowseFixture.core()
        let services = await services(core)
        let pane = services.deck.main
        func kind(_ place: ItemPlace) async -> ErrorKind? {
            do {
                try await services.open(place, in: pane)
                return nil
            } catch { return FerryError.from(error).kind() }
        }
        #expect(await kind(BrowseFixture.place(1, "Photos/Not here.png")) == .notFound)
        #expect(await kind(BrowseFixture.place(3, "Passport.pdf")) == .locked)
        #expect(pane.viewer == nil)
    }

    @Test("From a folder of which only the first rows are on screen, every file is a swipe away")
    func longFolder() async throws {
        let core = BrowseFixture.core()
        _ = try core.world.createFolder(BrowseFixture.place(1, "Many"))
        for number in 1...430 {
            _ = try core.world.write(
                BrowseFixture.place(1, "Many/\(String(format: "%03d", number)).png"), content: Data(), replace: false)
        }
        let services = await services(core)
        let pane = services.deck.main
        let folder = await BrowseFixture.folder(core, 1, "Many")
        #expect(folder.hasMore)
        let actions = ItemActions(model: folder, services: services, pane: pane, prompts: .constant(FolderPrompts()))
        actions.open(folder.items[9], among: folder.items)
        await BrowseFixture.eventually("the file opens") { pane.viewer != nil }
        #expect(names(pane).count == 430)
        #expect(shown(pane) == "010.png")
    }

    @Test("A search hit goes on through its folder, not through the hits")
    func fromASearch() async throws {
        let core = BrowseFixture.core()
        let services = await services(core)
        let pane = services.deck.main
        let root = await BrowseFixture.folder(core, 1)
        let actions = ItemActions(model: root, services: services, pane: pane, prompts: .constant(FolderPrompts()))
        actions.open(try await BrowseFixture.item(core, 1, "Photos/Buoy 7.png"), among: nil)
        await BrowseFixture.eventually("the hit opens") { pane.viewer != nil }
        #expect(names(pane).count == 9)
        #expect(shown(pane) == "Buoy 7.png")
    }

    @Test("A zip opens as a folder, over the one it is in")
    func zip() async throws {
        let services = await services(BrowseFixture.core())
        let pane = services.deck.main
        try await services.open(BrowseFixture.place(1, "Charts.zip"), in: pane)
        #expect(pane.viewer == nil)
        guard case .archive(let zip)? = pane.path.last else { return #expect(Bool(false), "no zip on screen") }
        #expect(zip.title == "Charts.zip")
        #expect(pane.root == services.ref(BrowseFixture.place(1, "")))
    }

    @Test("Text that is not saved is asked about before another file takes its place")
    func unsaved() async throws {
        let services = await services(BrowseFixture.core())
        let pane = services.deck.main
        try await services.open(BrowseFixture.place(1, "Notes/Ideas.txt"), in: pane)
        pane.chrome.holdsClose = true
        try await services.open(BrowseFixture.place(1, "Photos/Fog.png"), in: pane)
        #expect(shown(pane) == "Ideas.txt")
        #expect(pane.chrome.closeRequested)
        pane.chrome.afterClose?()
        #expect(shown(pane) == "Fog.png")
    }

    // MARK: Show in Folder

    @Test(
        "Show in Folder is offered where the folder can be opened, and not for a locked vault or a place that is gone")
    func offered() async {
        let services = await services(BrowseFixture.core())
        #expect(services.canShowInFolder(BrowseFixture.place(1, "Photos/Fog.png")))
        #expect(services.canShowInFolder(BrowseFixture.place(7, "Passport scan.png")), "this vault is unlocked")
        #expect(!services.canShowInFolder(BrowseFixture.place(3, "Passport.pdf")), "this one is locked")
        #expect(!services.canShowInFolder(BrowseFixture.place(99, "Gone.pdf")))
    }

    @Test("It leads to the folder in the pane it was asked in, and to no other folder later")
    func leadsThere() async {
        let services = await services(BrowseFixture.core())
        let pane = services.deck.second
        pane.place = .recents
        let fog = BrowseFixture.place(1, "Photos/Fog.png")
        services.showInFolder(fog, in: pane)
        #expect(pane.place == .browse)
        #expect(pane.current == services.ref(BrowseFixture.place(1, "Photos")))
        #expect(pane.showing == fog)
        #expect(services.deck.main.current == nil)
        pane.show(services.ref(BrowseFixture.place(1, "Notes")))
        #expect(pane.showing == nil)
    }

    @Test("A file far down a long folder is found and marked, until something is opened")
    func farDown() async throws {
        let core = BrowseFixture.core()
        _ = try core.world.createFolder(BrowseFixture.place(1, "Many"))
        for number in 1...430 {
            _ = try core.world.write(
                BrowseFixture.place(1, "Many/\(String(format: "%03d", number)).png"), content: Data(), replace: false)
        }
        let services = await services(core)
        let folder = FolderModel(ref: BrowseFixture.ref(1, "Many"), core: core)
        // Asked for before the folder is listed, as when its screen opens.
        await folder.bring("Many/420.png")
        #expect(folder.marked == nil)
        await folder.load(.cacheThenRefresh)
        #expect(folder.marked == "Many/420.png")
        #expect(folder.sight?.path == "Many/420.png")
        #expect(folder.items.contains { $0.path == "Many/420.png" })
        // Listed anew, the folder begins with its first rows: it is found again.
        await folder.load(.refresh)
        #expect(folder.items.contains { $0.path == "Many/420.png" })
        #expect(folder.sight?.count == 2)

        let actions = ItemActions(
            model: folder, services: services, pane: services.deck.main, prompts: .constant(FolderPrompts()))
        actions.open(folder.items[0], among: folder.items)
        #expect(folder.marked == nil)
    }

    @Test("A hidden file is shown where hidden files are not, for as long as the person does not say otherwise")
    func hidden() async {
        let core = BrowseFixture.core()
        core.world.setShowHidden(false, location: 1)
        let folder = await BrowseFixture.folder(core, 1)
        #expect(!folder.names.contains(".tidewatch"))
        await folder.bring(".tidewatch")
        #expect(folder.marked == ".tidewatch")
        #expect(!core.world.resolvedShowHidden(1), "the location's own switch stays as it was")
        await folder.setShowHidden(false)
        #expect(folder.marked == nil)
        #expect(!folder.names.contains(".tidewatch"))
    }

    @Test("A file that is gone is said to be gone; one deleted there is not spoken of")
    func notThere() async throws {
        let core = BrowseFixture.core()
        core.world.setShowHidden(false, location: 1)
        let folder = await BrowseFixture.folder(core, 1)
        await folder.bring("Gone.pdf")
        #expect(folder.notThere == "Gone.pdf")
        #expect(folder.marked == nil)
        #expect(!folder.view.showHidden, "looked for among the hidden ones, which are put away again")

        await folder.bring("Shopping.txt")
        #expect(folder.marked == "Shopping.txt")
        #expect(folder.notThere == nil)
        _ = try core.world.rename(locationId: 1, from: "Shopping.txt", to: "Bought.txt")
        await folder.load(.refresh)
        #expect(folder.marked == nil)
        #expect(folder.notThere == nil)
    }

    // MARK: A computer over SSH

    @Test("A computer over SSH is like any other location in Recents and Favorites, and its terminal is in neither")
    func overSSH() async throws {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        core.world.pace = .zero
        _ = try core.world.write(
            BrowseFixture.place(11, "Drawings/Mast.pdf"), content: Data("%PDF".utf8), replace: false)
        let services = await services(core)
        let pane = services.deck.main
        let hull = BrowseFixture.place(11, "Drawings/Hull.pdf")
        pane.show(services.ref(BrowseFixture.place(11, "Drawings")))
        let folder = FolderModel(ref: services.ref(BrowseFixture.place(11, "Drawings")), core: core)
        await folder.appear()
        _ = core.world.takeAsked()

        try await services.open(hull, in: pane)
        #expect(names(pane) == ["Hull.pdf", "Mast.pdf"])
        #expect(core.world.takeAsked().allSatisfy { $0 == .cacheOnly }, "the computer was asked for the list")
        _ = try await core.addFavourite(locationId: 11, path: hull.path)
        #expect(try await core.favourites().contains { $0.locationId == 11 && $0.path == hull.path })
        #expect(services.canShowInFolder(hull))

        func recents() async throws -> [String] {
            try await core.recents(folders: nil, limit: 50).filter { $0.locationId == 11 }.map(\.path)
        }
        for _ in 0..<200 where try await recents().count < 2 { try await Task.sleep(for: .milliseconds(10)) }
        let before = try await recents()
        #expect(Set(before) == ["Drawings", hull.path])

        pane.viewer = nil
        services.terminals.open(try #require(services.location(11)), in: pane)
        let terminal = try #require(services.terminals.terminals.first)
        #expect(pane.path.last == .terminal(terminal.id))
        try await Task.sleep(for: .milliseconds(200))
        #expect(try await recents() == before, "a terminal is no file and no folder")

        // From a terminal to a file's folder: it goes on running.
        services.showInFolder(hull, in: pane)
        #expect(pane.path == [.folder(services.ref(BrowseFixture.place(11, "Drawings")))])
        #expect(services.terminals.terminals.count == 1)
        services.terminals.close(terminal)
    }
}
