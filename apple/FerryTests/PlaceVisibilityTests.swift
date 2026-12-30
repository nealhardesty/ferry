import FerryCore
import Foundation
import Testing

@testable import Ferry

/// Which locations Browse and the pickers leave out, and what a folder
/// standing in as a sync's side is called (SPEC §16.5).
@MainActor
@Suite("Places left out of Browse")
struct PlaceVisibilityTests {
    private func core() -> PreviewCore {
        PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
    }

    /// A folder of `parent` as the core records it for a sync's side.
    private func side(_ id: Int64, of parent: LocationRecord, _ path: String?) -> LocationRecord {
        LocationRecord(
            id: id, name: "sync folder \(id)", kind: parent.kind, connectionId: parent.connectionId,
            path: parent.path + "/" + (path ?? ""), vaultId: nil, hasBookmark: false, abilities: nil, probedMs: nil,
            createdMs: 0, updatedMs: 0, hidden: true, parentLocationId: parent.id, parentPath: path)
    }

    @Test("A folder standing in as a sync's side is never listed, whatever the setting")
    func hidden() async throws {
        let core = core()
        var all = try await core.locations()
        let nas = try #require(all.first { $0.connectionId != nil })
        let before = await PlaceVisibility.tuckedAway(core: core, locations: all, vaults: try await core.vaults())
        all.append(side(9_001, of: nas, "Photos/2026"))

        let vaults = try await core.vaults()
        #expect(await PlaceVisibility.tuckedAway(core: core, locations: all, vaults: vaults) == before.union([9_001]))
        try await core.setSetting(key: PlaceVisibility.showAllKey, json: "true")
        #expect(await PlaceVisibility.tuckedAway(core: core, locations: all, vaults: vaults) == [9_001])
    }

    @Test("A vault's encrypted files are left out until Show Vaults' Encrypted Files is on")
    func storage() async throws {
        let core = core()
        let all = try await core.locations()
        let vaults = try await core.vaults()
        let storage = try #require(vaults.first).vault.storageLocationId
        // As Create Vault notes it when it makes the location.
        try await core.setSetting(key: SetupSession.vaultStorageKey, json: "[\(storage)]")

        #expect(await PlaceVisibility.tuckedAway(core: core, locations: all, vaults: vaults) == [storage])
        try await core.setSetting(key: PlaceVisibility.showAllKey, json: "true")
        #expect(await PlaceVisibility.tuckedAway(core: core, locations: all, vaults: vaults).isEmpty)
        // A location that holds no vault any more is a place again.
        try await core.setSetting(key: PlaceVisibility.showAllKey, json: "false")
        #expect(await PlaceVisibility.tuckedAway(core: core, locations: all, vaults: []).isEmpty)
    }

    @Test("A repository kept inside another place is a place of its own, under its own name")
    func repository() async throws {
        let core = core()
        let request = GitCloneRequest(
            address: "https://github.com/sam-example/timetable.git", name: "timetable",
            parent: ItemPlace(locationId: 1, path: ""), shallow: false, credentials: .gitHub, certificate: nil)
        let cloned = try await core.gitClone(request).wait()
        let all = try await core.locations()
        let location = try #require(all.first { $0.id == cloned.locationId })
        #expect(location.hidden && location.parentLocationId == 1, "as the core records it")

        // Ferry opened again: everything is read anew.
        let services = BrowseServices(core: core, drafts: MemoryDrafts(), lastPlace: nil)
        await services.reloadDefinitions()
        #expect(services.places.contains { $0.id == cloned.locationId })
        #expect(services.locationName(cloned.locationId) == "timetable")

        try await core.removeGitRepository(id: cloned.id)
        await services.reloadDefinitions()
        #expect(!services.places.contains { $0.id == cloned.locationId })
    }

    @Test("A sync's folder is named as the place and path it stands for")
    func names() async throws {
        let all = try await core().locations()
        let nas = try #require(all.first { $0.connectionId != nil })

        #expect(PlaceVisibility.name(of: nas, among: all) == nas.name)
        #expect(
            PlaceVisibility.name(of: side(9_001, of: nas, "Photos/2026"), among: all) == "\(nas.name) › Photos/2026")
        #expect(PlaceVisibility.name(of: side(9_002, of: nas, "/Photos/"), among: all) == "\(nas.name) › Photos")
        #expect(PlaceVisibility.name(of: side(9_003, of: nas, nil), among: all) == nas.name)
        // Its place gone from the list: its own name is all there is.
        let orphan = side(9_004, of: nas, "Photos")
        #expect(PlaceVisibility.name(of: orphan, among: all.filter { $0.id != nas.id }) == orphan.name)
    }
}
