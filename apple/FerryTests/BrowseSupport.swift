import FerryCore
import Foundation
import Testing

@testable import Ferry

/// What Browse's tests share: a stand-in core with no delays, and the few
/// lookups every test needs.
@MainActor
enum BrowseFixture {
    /// The sample world (PreviewSeed.swift), answering at once.
    static func core() -> PreviewCore {
        let core = PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
        core.world.pace = .zero
        return core
    }

    static func ref(_ location: Int64, _ path: String = "") -> FolderRef {
        FolderRef(locationId: location, path: path, locationName: PreviewSeed.name(of: location))
    }

    static func place(_ location: Int64, _ path: String) -> ItemPlace {
        ItemPlace(locationId: location, path: path)
    }

    /// A folder model, loaded.
    static func folder(_ core: PreviewCore, _ location: Int64, _ path: String = "") async -> FolderModel {
        let model = FolderModel(ref: ref(location, path), core: core)
        await model.load(.cacheThenRefresh)
        return model
    }

    /// The row for a file, as a listing gives it.
    static func item(_ core: PreviewCore, _ location: Int64, _ path: String) async throws -> BrowseItem {
        let page = try await core.browse(
            request: BrowseRequest(
                locationId: location, path: FileNames.parent(of: path), sort: nil, showHidden: true, mode: .cacheOnly,
                offset: 0, limit: 500))
        return try #require(page.items.first { $0.path == path }, "no \(path) in the sample files")
    }

    /// Waits for something an event will bring about.
    static func eventually(
        _ what: Comment, within limit: Duration = .seconds(5), _ condition: @MainActor () -> Bool
    ) async {
        let clock = ContinuousClock()
        let end = clock.now + limit
        while !condition(), clock.now < end {
            try? await Task.sleep(for: .milliseconds(10))
        }
        #expect(condition(), what)
    }
}
