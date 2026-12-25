import FerryCore
import SwiftUI

/// Where the Syncs place can go.
enum SyncRoute: Hashable, Sendable {
    case detail(Int64)
    /// What a run would do, with Approve (SPEC §16.2, "Plan preview").
    case preview(Int64)
    case run(runId: Int64, syncId: Int64)
    case history(Int64)
    /// The conflict inbox: one sync's, or everyone's.
    case conflicts(Int64?)
    /// One conflict, with both versions and the line comparison.
    case conflict(id: Int64, syncId: Int64?)
    case trash(Int64)
    /// What a sync could not carry: one sync's, or everyone's.
    case issues(Int64?)
    case exclusions(Int64)
}

extension View {
    /// The screens every sync route leads to. Applied once, at the top of
    /// the Syncs place.
    func syncDestinations() -> some View {
        navigationDestination(for: SyncRoute.self) { route in
            switch route {
            case .detail(let id): SyncDetailView(syncId: id)
            case .preview(let id): PlanPreviewView(syncId: id)
            case .run(let runId, let syncId): RunDetailView(runId: runId, syncId: syncId)
            case .history(let id): SyncHistoryView(syncId: id)
            case .conflicts(let id): ConflictsView(syncId: id)
            case .conflict(let id, let syncId): ConflictDetailView(conflictId: id, syncId: syncId)
            case .trash(let id): SyncTrashView(syncId: id)
            case .issues(let id): SyncIssuesView(syncId: id)
            case .exclusions(let id): SyncExclusionsView(syncId: id)
            }
        }
    }
}

/// What the sync screens put around the whole app, applied once at the
/// root: the `SyncsSession` in the environment, and the app's three hooks
/// (ARCHITECTURE §9.7):
///
/// - the time zone, before the first sync call and whenever it changes;
/// - `run_due(true)` at launch and each time the app comes forward, **after
///   the app lock is lifted**: a sync never starts behind the lock screen;
/// - the core's sync events, followed for as long as the app runs.
///
/// Applied inside `SetupChrome`, whose app lock it reads.
struct SyncsHost: ViewModifier {
    @Environment(AppModel.self) private var model
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var session: SyncsSession?

        func session(for core: any CoreClient) -> SyncsSession {
            if let session { return session }
            let made = SyncsSession(core: core)
            session = made
            return made
        }
    }

    func body(content: Content) -> some View {
        let session = holder.session(for: model.core)
        Hooks(session: session, running: model.coreState == .running) { content }
            .environment(session)
    }

    private struct Hooks<Content: View>: View {
        let session: SyncsSession
        let running: Bool
        @ViewBuilder var content: Content
        @Environment(\.scenePhase) private var scenePhase
        @Environment(SetupSession.self) private var setup: SetupSession?
        @Environment(AppModel.self) private var model

        /// The core runs, the app is in front, and nothing is locked.
        private var ready: Bool {
            running && scenePhase == .active && setup?.appLock.isLocked != true
        }

        var body: some View {
            @Bindable var session = session
            content
                .sheet(item: $session.excluding) { request in
                    DontSyncThisSheet(request: request)
                        .environment(session)
                }
                .task(id: ready) {
                    session.isForward = ready
                    guard ready else { return }
                    #if DEBUG
                        await SyncTestSeed.apply(core: model.core)
                    #endif
                    await session.cameForward()
                    applyLaunchArguments()
                }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .background { session.wentToBackground() }
                }
                .sensoryFeedback(.success, trigger: session.runsFinished)
                .onReceive(NotificationCenter.default.publisher(for: .NSSystemTimeZoneDidChange)) { _ in
                    Task { await session.tellTimeZone() }
                }
        }

        /// `-FerrySyncs list|new|<id>|preview:<id>|conflicts|trash:<id>|run:<id>`
        /// opens the Syncs place on that screen, for `make ios-screenshot`
        /// and the interface tests. A person never sets it.
        private func applyLaunchArguments() {
            guard let text = LaunchArguments.string("FerrySyncs"), session.launchRoute == nil,
                !session.launched
            else { return }
            session.launched = true
            model.place = .syncs
            let parts = text.split(separator: ":", maxSplits: 1)
            let id = parts.count > 1 ? Int64(parts[1]) : nil
            switch parts.first.map(String.init) {
            case "new": session.showsNewSync = true
            case "preview": session.launchRoute = id.map { .preview($0) }
            case "conflicts": session.launchRoute = .conflicts(id)
            case "trash": session.launchRoute = id.map { .trash($0) }
            case "history": session.launchRoute = id.map { .history($0) }
            case "issues": session.launchRoute = .issues(id)
            case "conflict": session.launchRoute = id.map { .conflict(id: $0, syncId: nil) }
            case "exclusions": session.launchRoute = id.map { .exclusions($0) }
            case "edit": session.editing = id
            case "run":
                if let id, let sync = session.syncs.first(where: { $0.lastRun?.id == id }) {
                    session.launchRoute = .run(runId: id, syncId: sync.sync.id)
                } else if let id {
                    // An older run: the core says whose it is.
                    let core = model.core
                    Task {
                        guard let run = try? await core.syncRun(id: id) else { return }
                        session.launchRoute = .run(runId: id, syncId: run.syncId)
                    }
                }
            case let other?: session.launchRoute = Int64(other).map { .detail($0) }
            case nil: break
            }
        }
    }
}
