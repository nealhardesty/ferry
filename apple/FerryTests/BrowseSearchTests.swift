import FerryCore
import Foundation
import Testing

@testable import Ferry

@Suite("Search under a folder")
@MainActor
struct BrowseSearchTests {
    private func model(_ core: PreviewCore, _ location: Int64, _ path: String = "") -> FolderSearchModel {
        let model = FolderSearchModel(ref: BrowseFixture.ref(location, path), core: core)
        model.debounce = .zero
        return model
    }

    @Test("Hits come from the folder and everything under it, whatever the case")
    func finds() async {
        let core = BrowseFixture.core()
        let search = model(core, 1)
        #expect(!search.isActive)
        search.query = "BUOY"
        #expect(search.isActive)
        #expect(search.isSearching)
        await search.finished()
        #expect(!search.isSearching)
        #expect(search.hits.map(\.name).sorted() == ["Buoy 12.png", "Buoy 7.png"])
        #expect(search.failure == nil)
    }

    @Test("The scope is this folder or the whole location")
    func scopes() async {
        let core = BrowseFixture.core()
        let search = model(core, 1, "Notes")
        search.query = "buoy"
        await search.finished()
        #expect(search.hits.isEmpty)
        search.scope = .location
        await search.finished()
        #expect(search.hits.count == 2)
    }

    @Test("Hidden files are found only when asked for")
    func hidden() async {
        let core = BrowseFixture.core()
        let search = model(core, 1)
        search.query = "ferry-settings"
        await search.finished()
        #expect(search.hits.isEmpty)
        search.includeHidden = true
        search.query = "ferry-setting"
        await search.finished()
        #expect(search.hits.map(\.name) == [".ferry-settings"])
    }

    @Test("Clearing the query ends the search and empties the results")
    func clearing() async {
        let core = BrowseFixture.core()
        let search = model(core, 1)
        search.query = "png"
        await search.finished()
        #expect(search.hits.count == 9)
        search.query = "   "
        #expect(!search.isActive)
        #expect(!search.isSearching)
        #expect(search.hits.isEmpty)
    }

    @Test("A new query replaces the one in progress; a cancelled search adds nothing more")
    func replacesAndCancels() async {
        let core = BrowseFixture.core()
        let search = model(core, 1)
        search.debounce = .milliseconds(30)
        search.query = "png"
        search.query = "wav"
        await search.finished()
        #expect(search.hits.map(\.name).sorted() == ["Engine room.wav", "Harbour bell.wav"])

        search.query = "png"
        search.cancel()
        try? await Task.sleep(for: .milliseconds(80))
        #expect(search.hits.isEmpty)
    }

    @Test("A locked vault cannot be searched, and says so")
    func lockedVault() async {
        let core = BrowseFixture.core()
        let search = model(core, 3)
        search.query = "passport"
        await search.finished()
        #expect(search.hits.isEmpty)
        #expect(search.failure?.kind() == .locked)
    }
}
