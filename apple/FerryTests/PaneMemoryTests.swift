import FerryCore
import Foundation
import Testing

@testable import Ferry

/// What a window opens with (SPEC §16.1): both panes, each where it was,
/// and each window its own.
@Suite("A window's panes are kept")
@MainActor
struct PaneMemoryTests {
    private func window(_ memory: WindowMemory? = nil) -> (PaneDeck, BrowseServices) {
        let defaults = UserDefaults(suiteName: "panes-\(UUID().uuidString)") ?? .standard
        let deck = PaneDeck(defaults: defaults)
        return (deck, BrowseServices(core: PreviewCore(), deck: deck, lastPlace: nil, lastWindow: memory))
    }

    private func ref(_ location: Int64, _ path: String) -> FolderRef {
        FolderRef(locationId: location, path: path, locationName: "Somewhere")
    }

    @Test("Two windows at once show each their own places")
    func twoWindows() {
        let (one, first) = window()
        let (two, second) = window()
        one.inUse.show(ref(1, "Photos"))
        two.inUse.show(ref(1, "Notes"))
        two.inUse.place = .syncs
        #expect(one.inUse.current?.path == "Photos" && two.inUse.current?.path == "Notes")
        #expect(one.inUse.place == .browse, "a place chosen in one window changed the other")
        one.openOther()
        #expect(!two.hasTwo)
        #expect(first.memory.panes.count == 2 && second.memory.panes.count == 1)
        #expect(second.memory.panes.first?.last.place == "syncs")
    }

    @Test("Both panes, their order and the one in use come through the text that is kept")
    func roundTrip() async throws {
        let (deck, services) = window()
        // A folder is only remembered in a location that is known.
        await services.reloadDefinitions()
        deck.inUse.show(ref(1, "Photos"))
        deck.openOther { $0.show(self.ref(1, "Notes")) }
        deck.swap()
        let kept = try #require(WindowMemory(text: services.memory.text))
        #expect(kept.panes.map(\.id) == [.second, .main])
        #expect(kept.active == deck.active)
        #expect(kept.panes.map(\.last.path) == ["Notes", "Photos"])
        #expect(WindowMemory(text: "") == nil && WindowMemory(text: "{}") == nil)
    }
}
