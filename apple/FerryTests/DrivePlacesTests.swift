import FerryCore
import Foundation
import Testing

@testable import Ferry

@Suite("Google Drive in Browse: documents open at Google, deleting goes to Drive's trash (SPEC §8.5)")
@MainActor
struct DrivePlacesTests {
    @MainActor private struct Browsing {
        let core: PreviewCore
        let services: BrowseServices
        let folder: FolderModel
        let pane = BrowsePane()

        var actions: ItemActions {
            var prompts = FolderPrompts()
            return ItemActions(
                model: folder, services: services, pane: pane, prompts: .init(get: { prompts }, set: { prompts = $0 }))
        }
        func row(_ name: String) throws -> BrowseItem {
            try #require(folder.items.first { $0.name == name })
        }
    }

    private func browsing() async -> Browsing {
        let core = PreviewCore(setup: PreviewSetup(scenario: .drive, delay: .zero))
        let services = BrowseServices(core: core, drafts: MemoryDrafts(), lastPlace: nil)
        await services.reloadDefinitions()
        return Browsing(core: core, services: services, folder: await BrowseFixture.folder(core, 10))
    }

    @Test(
        "A Google document and a shortcut open on Google's page, not in a viewer",
        arguments: [
            ("Harbour plan", "https://drive.google.com/open?id=sample-document"),
            ("Budget shortcut", "https://drive.google.com/open?id=sample-shortcut"),
        ])
    func opensAtGoogle(name: String, address: String) async throws {
        let browsing = await browsing()
        var opened: [String] = []
        browsing.services.openPage = { opened.append($0.absoluteString) }
        browsing.actions.open(try browsing.row(name), among: browsing.folder.items)
        #expect(opened == [address])
        #expect(browsing.pane.viewer == nil && browsing.pane.path.isEmpty)
    }

    @Test("A file and a folder on Drive open in Ferry")
    func opensHere() async throws {
        let browsing = await browsing()
        var opened = 0
        browsing.services.openPage = { _ in opened += 1 }
        browsing.actions.open(try browsing.row("Berths.pdf"), among: browsing.folder.items)
        let names = try #require(browsing.pane.viewer).items.map(\.name)
        #expect(names.contains("Berths.pdf") && !names.contains("Harbour plan"))
        browsing.actions.open(try browsing.row("Plans"), among: browsing.folder.items)
        #expect(browsing.pane.path.count == 1)
        #expect(opened == 0)
    }

    @Test("A link anywhere but on Drive has no page at Google")
    func onlyDrive() async throws {
        let browsing = await browsing()
        #expect(browsing.services.drives == [10])
        let link = BrowseItem(
            locationId: 2, path: "link", name: "link", kind: .link, size: nil, modifiedMs: nil, version: nil,
            storeId: "42", hidden: false, readOnly: false, extension: "", mark: nil, source: nil)
        #expect(browsing.services.drivePage(of: link) == nil)
    }

    @Test("Copy, Move, Share and Compress take what has content; a drag and a slideshow too")
    func leftOut() async throws {
        let browsing = await browsing()
        let all = browsing.folder.items
        #expect(all.count == 5)
        let named = Set(["Plans", "Berths.pdf", "Moorings.pdf"])
        #expect(Set(browsing.services.withContent(all).map(\.name)) == named)
        #expect(Set(DraggedItems.each(of: all.map(\.path), in: all).map(\.name)) == named)
        let shortcut = BrowseItem(
            locationId: 10, path: "a.jpg", name: "a.jpg", kind: .link, size: nil, modifiedMs: nil, version: nil,
            storeId: "s", hidden: false, readOnly: false, extension: "jpg", mark: nil, source: nil)
        #expect(SlideshowItems.of([shortcut]).isEmpty)
        #expect(browsing.services.withContent([shortcut]).isEmpty)
    }

    @Test("Nor does a Google document go to the other pane, by a key or a menu")
    func leftOutBetweenPanes() async throws {
        let browsing = await browsing()
        let deck = browsing.services.deck
        let other = deck.openOther()
        other.push(.folder(FolderRef(locationId: 1, path: "Notes", locationName: "Here")))
        let carry = PaneCarry(deck: deck, pane: deck[.main], services: browsing.services)
        #expect(carry.folder?.path == "Notes")
        #expect(carry.paths([try browsing.row("Harbour plan")]) == nil)
        #expect(carry.paths([try browsing.row("Budget shortcut")]) == nil)
        let all = try #require(carry.paths(browsing.folder.items))
        #expect(Set(all) == ["Plans", "Berths.pdf", "Moorings.pdf"])
    }

    @Test("The question before deleting says where it goes")
    func deleteWords() {
        func words(_ count: Int, _ onDrive: Bool) -> String {
            String(localized: DrivePlaces.deleteWords(count: count, onDrive: onDrive))
        }
        #expect(words(1, false) == words(3, false))
        #expect(!words(1, false).contains("trash"))
        #expect(words(1, true).hasPrefix("It goes to Google Drive's trash") && words(1, true).contains("30 days"))
        #expect(words(3, true).hasPrefix("They go to Google Drive's trash"))
    }
}
