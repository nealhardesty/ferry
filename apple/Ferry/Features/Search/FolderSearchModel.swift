import FerryCore
import Observation
import SwiftUI

/// Search by name under a folder (SPEC §9.4): matches stream in as the
/// store is walked, cached folders answering first, and a hit that turns
/// out stale is taken back.
@MainActor
@Observable
final class FolderSearchModel {
    /// Where to look.
    enum Scope: Hashable, Sendable {
        /// This folder and everything below it.
        case folder
        /// The whole location.
        case location
    }

    let ref: FolderRef
    private let core: any CoreClient
    /// How long typing must pause before a search starts.
    var debounce: Duration = .milliseconds(300)

    var query = "" {
        didSet { if query != oldValue { restart() } }
    }
    var scope = Scope.folder {
        didSet { if scope != oldValue { restart() } }
    }
    var includeHidden = false

    private(set) var hits: [BrowseItem] = []
    private(set) var isSearching = false
    /// A folder that could not be searched; the hits found so far stand.
    private(set) var failure: FerryError?

    private var task: Task<Void, Never>?
    private var run: (any SearchRunProtocol)?

    init(ref: FolderRef, core: any CoreClient) {
        self.ref = ref
        self.core = core
    }

    private var trimmed: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// Whether results should be on screen instead of the folder.
    var isActive: Bool { !trimmed.isEmpty }

    /// Cancels the search in progress and, once typing pauses, starts the
    /// new one.
    private func restart() {
        cancel()
        hits = []
        failure = nil
        let wanted = trimmed
        guard !wanted.isEmpty else {
            isSearching = false
            return
        }
        isSearching = true
        let path = scope == .folder ? ref.path : ""
        let pause = debounce
        task = Task { [weak self] in
            if pause > .zero { try? await Task.sleep(for: pause) }
            guard !Task.isCancelled else { return }
            await self?.search(wanted, under: path)
        }
    }

    private func search(_ wanted: String, under path: String) async {
        do {
            let run = try await core.search(
                locationId: ref.locationId, path: path, query: wanted, includeHidden: includeHidden)
            guard !Task.isCancelled else {
                run.cancel()
                return
            }
            self.run = run
            while let batch = await run.nextBatch() {
                guard !Task.isCancelled else { return }
                if !batch.retracted.isEmpty {
                    let gone = Set(batch.retracted)
                    hits.removeAll { gone.contains($0.path) }
                }
                let known = Set(hits.map(\.path))
                // Ferry's own files, and what is inside them, are not found (OwnFiles).
                hits += batch.hits.map(\.item).filter { !known.contains($0.path) && !OwnFiles.isOwn(path: $0.path) }
                if let error = batch.error { failure = error }
                if batch.done { break }
            }
            guard !Task.isCancelled else { return }
            isSearching = false
        } catch let error as FerryError {
            failure = error
            isSearching = false
        } catch {
            failure = .unexpected(error)
            isSearching = false
        }
    }

    /// Stops the search in progress. The hits found so far stay.
    func cancel() {
        task?.cancel()
        task = nil
        run?.cancel()
        run = nil
    }

    /// Waits for the search in progress to end. For tests.
    func finished() async {
        await task?.value
    }
}
