import FerryCore
import Observation
import SwiftUI

/// A screen inside the Repository sheet.
enum GitRoute: Hashable, Sendable {
    case changes
    case history
    case branches
    case commit(GitCommit)
    case diff(GitFileChange, GitDiffScope)
    case conflict
    case pullRequests
    case pullRequest(Int64)
    case newPullRequest
    case settings
}

/// The Repository sheet: which repository, and how far in it opens.
struct GitSheet: Identifiable, Equatable {
    let id = UUID()
    var repositoryId: Int64
    var path: [GitRoute] = []
}

/// What the app knows of its repositories above any one screen (SPEC §11):
/// the list, each one's status, which folder belongs to which, and the
/// Sync button's work. One is made at the root by `GitHost`:
///
///     @Environment(GitSession.self) private var git
@MainActor
@Observable
final class GitSession {
    let core: any CoreClient

    private(set) var repositories: [GitRepository] = []
    private(set) var statuses: [Int64: GitStatus] = [:]
    private(set) var account: GitHubAccount?
    private(set) var loaded = false
    /// Repositories whose Sync button is at work.
    private(set) var syncing: Set<Int64> = []
    /// How the last sync ended, for a few seconds.
    private(set) var notices: [Int64: String] = [:]
    /// Commit messages being written, by repository.
    var messages: [Int64: String] = [:]
    /// The Repository sheet, over whatever is on screen.
    var sheet: GitSheet?
    var problem: Problem?
    /// A commit waits for a name and an email.
    var identityAsk: IdentityAsk?

    private var marks: [Int64: [String: GitMark]] = [:]
    /// The top of each repository, by every way it has been reached.
    private var tops: [ItemPlace: Int64] = [:]
    /// Folders known to be in no repository.
    private var outside: Set<ItemPlace> = []
    private var followers: [Task<Void, Never>] = []
    private var refreshes: [Int64: Task<Void, Never>] = [:]
    /// How long a line about how a sync ended stays.
    var noticeTime: Duration = .seconds(5)

    init(core: any CoreClient) {
        self.core = core
    }

    // MARK: Life

    /// Reads everything and follows the core. Safe to call again.
    func start() async {
        guard followers.isEmpty else { return }
        let changes = core.gitChanges()
        let events = core.events()
        followers = [
            Task { [weak self] in
                for await id in changes { self?.refreshSoon(id) }
            },
            Task { [weak self] in
                for await event in events { await self?.apply(event) }
            },
        ]
        await reload()
        await readAccount()
    }

    func reload() async {
        guard let found = try? await core.gitRepositories() else { return }
        repositories = found
        let ids = Set(found.map(\.id))
        statuses = statuses.filter { ids.contains($0.key) }
        marks = marks.filter { ids.contains($0.key) }
        tops = tops.filter { ids.contains($0.value) }
        for repository in found { tops[ItemPlace(locationId: repository.locationId, path: "")] = repository.id }
        outside = []
        if let open = sheet, !ids.contains(open.repositoryId) { sheet = nil }
        loaded = true
    }

    func readAccount() async {
        account = (try? await core.gitHubAccount()) ?? nil
    }

    private func apply(_ event: Event) async {
        switch event {
        case .definitionsChanged(.repositories), .definitionsChanged(.locations), .missed:
            await reload()
        case .folderChanged(let location, let path):
            // Files changed under a repository: its status with them.
            if let id = known(ItemPlace(locationId: location, path: path))?.repositoryId { refreshSoon(id) }
        default:
            break
        }
    }

    /// Several changes close together are read once.
    private func refreshSoon(_ id: Int64) {
        guard repository(id) != nil else {
            Task { await reload() }
            return
        }
        refreshes[id]?.cancel()
        refreshes[id] = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            await self?.refresh(id)
        }
    }

    func refresh(_ id: Int64) async {
        do {
            let record = try await core.gitRepository(id: id)
            if let index = repositories.firstIndex(where: { $0.id == id }) {
                repositories[index] = record
            } else {
                repositories.append(record)
            }
            tops[ItemPlace(locationId: record.locationId, path: "")] = id
            let status = try await core.gitStatus(id: id)
            statuses[id] = status
            marks[id] = GitMark.all(in: status)
        } catch {
            // Gone, or not to be read now: the list says which.
            await reload()
        }
    }

    // MARK: Which folder is whose

    func repository(_ id: Int64) -> GitRepository? { repositories.first { $0.id == id } }
    func status(_ id: Int64) -> GitStatus { statuses[id] ?? GitStatus() }

    func repository(inLocation location: Int64) -> GitRepository? {
        repositories.first { $0.locationId == location }
    }

    /// The repository a folder is in, from what has been learned so far.
    func known(_ place: ItemPlace) -> GitPlace? {
        var path = place.path
        while true {
            if let id = tops[ItemPlace(locationId: place.locationId, path: path)] {
                let inside = path.isEmpty ? place.path : String(place.path.dropFirst(path.count + 1))
                return GitPlace(repositoryId: id, path: place.path == path ? "" : inside)
            }
            if path.isEmpty { return nil }
            path = FileNames.parent(of: path)
        }
    }

    /// Learns which repository a folder is in, and reads its status when
    /// that has not been done.
    func look(at place: ItemPlace) async {
        if known(place) == nil {
            guard !outside.contains(place) else { return }
            guard let found = (try? await core.gitRepository(at: place)) ?? nil else {
                outside.insert(place)
                return
            }
            let depth = found.path.isEmpty ? 0 : found.path.count + 1
            let top = found.path.isEmpty ? place.path : String(place.path.dropLast(depth))
            tops[ItemPlace(locationId: place.locationId, path: top)] = found.repositoryId
            await refresh(found.repositoryId)
        } else if let id = known(place)?.repositoryId, statuses[id] == nil {
            await refresh(id)
        }
    }

    /// Git's status of a row, when it is in a repository and has one.
    func mark(of item: BrowseItem) -> GitMark? {
        guard !tops.isEmpty, let place = known(ItemPlace(locationId: item.locationId, path: item.path)),
            !place.path.isEmpty
        else { return nil }
        return marks[place.repositoryId]?[place.path]
    }

    // MARK: Sync (SPEC §11.2)

    func isSyncing(_ id: Int64) -> Bool { syncing.contains(id) || repository(id)?.syncing == true }

    func sync(_ id: Int64) async {
        guard !syncing.contains(id), let record = repository(id) else { return }
        // Nothing the button could do: say what is the matter instead.
        if record.unusual != nil {
            open(id)
            return
        }
        syncing.insert(id)
        notices[id] = nil
        defer { syncing.remove(id) }
        do {
            let outcome = try await core.gitSync(id: id)
            await refresh(id)
            if let ending = GitWords.ending(outcome) { say(ending, for: id) }
            switch outcome {
            case .conflict: open(id, .conflict)
            case .needsSignIn, .unusual: open(id)
            case .done, .stopped: break
            }
        } catch {
            await refresh(id)
            let error = FerryError.from(error)
            guard error.kind() != .cancelled else { return }
            if error.kind() == .auth {
                open(id)
            } else if error.code == GitCode.identityMissing {
                identityAsk = IdentityAsk { [weak self] in await self?.sync(id) }
            } else {
                tell(
                    Problem(error, title: "Could not sync “\(record.name)”", in: nil) { [weak self] in
                        await self?.sync(id)
                    })
            }
        }
    }

    /// "OK" to what another app saved meanwhile. Only what was on screen is
    /// told: a file that came since is still to be read. During a long run
    /// the core cannot note it, and the message stays.
    func dismissGivenBack(_ shown: [GitGivenBack], of id: Int64) async {
        do {
            try await core.gitGivenBackSeen(id: id, shown)
        } catch {
            let error = FerryError.from(error)
            if error.code != GitCode.busy {
                tell(Problem(error, title: "That did not work", in: nil))
            }
        }
        await refresh(id)
    }

    func stop(_ id: Int64) {
        Task { await core.gitCancelSync(id: id) }
    }

    func say(_ text: String, for id: Int64) {
        notices[id] = text
        let time = noticeTime
        Task { [weak self] in
            try? await Task.sleep(for: time)
            if self?.notices[id] == text { self?.notices[id] = nil }
        }
    }

    // MARK: The sheet

    /// Opens a repository's screen, or goes further in when it is open.
    func open(_ id: Int64, _ route: GitRoute? = nil) {
        if var open = sheet, open.repositoryId == id {
            if let route, open.path.last != route {
                open.path.append(route)
                sheet = open
            }
        } else {
            sheet = GitSheet(repositoryId: id, path: route.map { [$0] } ?? [])
        }
    }

    /// Shows a problem where it can be seen: over the sheet when it is up.
    func tell(_ problem: Problem) { self.problem = problem }

    /// Told by the screens that sign in or out.
    func signedIn(_ account: GitHubAccount?) { self.account = account }

    /// Keeps the name and email for every repository, as Settings does,
    /// and goes on with what waited for them.
    func answer(_ ask: IdentityAsk, name: String, email: String) async {
        identityAsk = nil
        // Asked again when either is missing: git takes neither alone.
        guard let name = name.nilWhenBlank, let email = email.nilWhenBlank else {
            identityAsk = ask
            return
        }
        do {
            for (key, value) in [("git.author_name", name), ("git.author_email", email)] {
                let json = String(decoding: try JSONEncoder().encode(value), as: UTF8.self)
                try await core.setSetting(key: key, json: json)
            }
        } catch {
            tell(Problem(FerryError.from(error)))
            return
        }
        await ask.goOn()
    }

    /// Does something to a repository, and says so when it fails. `again`
    /// is what to do once a missing name and email are known.
    @discardableResult
    func attempt(
        _ title: LocalizedStringResource, on id: Int64, again: (() async -> Void)? = nil,
        _ work: () async throws -> Void
    ) async -> Bool {
        do {
            try await work()
            await refresh(id)
            return true
        } catch {
            await refresh(id)
            let error = FerryError.from(error)
            if error.code == GitCode.identityMissing, let again {
                identityAsk = IdentityAsk(goOn: again)
            } else {
                tell(Problem(error, title: title, in: nil))
            }
            return false
        }
    }
}
