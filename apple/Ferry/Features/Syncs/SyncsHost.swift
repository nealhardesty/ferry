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
    @Environment(PaneDeck.self) private var deck
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var session: SyncsSession?

        func session(for core: any CoreClient, deck: PaneDeck) -> SyncsSession {
            if let session { return session }
            let made = SyncsSession(core: core, deck: deck)
            // The app's own session, not a preview's: what it learns of
            // the syncs drives the next background wake, the overdue
            // notices and the badge (SPEC §19.4, §21.4).
            if AppRuntime.isLive(core) {
                made.afterRefresh = { standings, names in
                    AppRuntime.shared.syncsChanged(standings: standings, names: names)
                }
            }
            session = made
            return made
        }
    }

    func body(content: Content) -> some View {
        let session = holder.session(for: model.core, deck: deck)
        Hooks(session: session, running: model.coreState == .running) { content }
            .environment(session)
    }

    private struct Hooks<Content: View>: View {
        let session: SyncsSession
        let running: Bool
        @ViewBuilder var content: Content
        @Environment(\.scenePhase) private var scenePhase
        @Environment(SetupSession.self) private var setup: SetupSession?
        @Environment(BrowseServices.self) private var browse: BrowseServices?
        @Environment(AppModel.self) private var model
        @Environment(GitSession.self) private var git: GitSession?

        /// The core runs, the app is in front, and nothing is locked.
        private var ready: Bool {
            running && scenePhase == .active && setup?.appLock.isLocked != true
        }

        var body: some View {
            @Bindable var session = session
            content
                .overlay(alignment: .bottom) { QuickSyncBanner().environment(session) }
                .overlay(alignment: .bottom) { SkipBanner().environment(session) }
                .sheet(item: $session.excluding) { request in
                    DontSyncThisSheet(request: request)
                        .environment(session)
                }
                .sheet(item: $session.skipping) { request in
                    SkipFolderSheet(request: request).environment(session)
                }
                .sheet(item: $session.removingCopies) { item in
                    RemoveCopiesSheet(item: item).environment(session)
                }
                // Over the whole app, and not on the Syncs screen: the
                // iPad's sidebar and a folder's menu in Browse ask for
                // them while that screen is not showing (SPEC §16.1).
                .paneSheet("new-sync", isPresented: $session.showsNewSync, isForm: true) {
                    NewSyncView(start: session.newSyncStart)
                        .environment(session)
                }
                .paneSheet(
                    item: Binding(
                        get: { session.editing.map(EditTarget.init) }, set: { session.editing = $0?.id }),
                    isForm: true
                ) { target in
                    SyncEditView(syncId: target.id)
                        .environment(session)
                }
                .modifier(SyncQuestions(session: session, core: model.core))
                .sheet(isPresented: $session.showsRunning) {
                    RunningSyncsSheet().environment(session).environment(model)
                }
                .problemAlert($session.problem)
                .task(id: ready) {
                    session.isForward = ready
                    guard ready else { return }
                    #if DEBUG
                        await SyncTestSeed.apply(core: model.core)
                    #endif
                    await session.cameForward()
                    applyLaunchArguments()
                    go(AppRouter.shared.pending)
                    // A copy of the configuration, when one is due (SPEC
                    // §13). Beside everything else: nothing waits for it.
                    if let backups = setup?.backups {
                        Task(priority: .utility) { await backups.makeIfDue(.opened) }
                    }
                    #if DEBUG
                        await wakeIfAsked()
                    #endif
                }
                .onChange(of: scenePhase) { old, phase in
                    // Leaving the screen with a run under way: now is when
                    // the system's continued task is asked for, and not
                    // at the run's start, where its display covered the
                    // top of the screen (SPEC §15.1).
                    if old == .active, phase == .inactive, AppRuntime.isLive(model.core) {
                        Task { await ContinuedRuns.leaving() }
                    }
                    guard phase == .background else { return }
                    session.wentToBackground()
                    // While there is still time: ask the system for the
                    // next wake (SPEC §19.4).
                    if AppRuntime.isLive(model.core) { AppRuntime.shared.enteredBackground() }
                }
                .onChange(of: AppRouter.shared.pending) { _, destination in
                    if ready { go(destination) }
                }
                .sensoryFeedback(.success, trigger: session.runsFinished)
                .onReceive(NotificationCenter.default.publisher(for: .NSSystemTimeZoneDidChange)) { _ in
                    Task { await session.tellTimeZone() }
                }
        }

        private struct EditTarget: Identifiable {
            let id: Int64
        }

        /// Goes where a notification, a link or a Shortcuts action asked,
        /// once the app is in front and unlocked: never behind the lock.
        private func go(_ destination: AppDestination?) {
            guard let destination else { return }
            AppRouter.shared.pending = nil
            switch destination {
            case .syncs:
                session.deck.inUse.place = .syncs
            case .sync(let id):
                model.showsSettings = false
                session.deck.inUse.place = .syncs
                session.launchRoute = .detail(id)
            case .askToRun(let id):
                model.showsSettings = false
                session.deck.inUse.place = .syncs
                session.launchRoute = .detail(id)
                session.asksToRun = id
            case .preview(let id):
                model.showsSettings = false
                session.deck.inUse.place = .syncs
                session.launchRoute = .preview(id)
            case .conflicts(let id):
                model.showsSettings = false
                session.deck.inUse.place = .syncs
                session.launchRoute = .conflicts(id)
            case .connection(let id):
                model.settingsPath = [.connection(id)]
                model.showsSettings = true
            case .restore(let file):
                model.showsSettings = false
                setup?.present(.restore(file: file))
            case .unlockVault(let id):
                setup?.present(.unlock(vaultId: id))
            case .repository(let id):
                model.showsSettings = false
                setup?.sheet = nil
                Task {
                    await git?.reload()
                    git?.open(id)
                }
            case .folder(let locationId, let path):
                model.showsSettings = false
                session.deck.inUse.place = .browse
                browse?.pane.show(
                    FolderRef(locationId: locationId, path: path, locationName: session.name(of: locationId)))
            case .backgroundRuns:
                model.settingsPath = [.diagnostics, .backgroundRuns]
                model.showsSettings = true
            case .driveSetup(let clientID):
                // The wizard takes it from the inbox when it is on screen,
                // which it may already be.
                DriveClientInbox.shared.pending = clientID
                model.showsSettings = false
                if setup?.sheet != .addConnection, setup?.sheet != .driveSetup { setup?.present(.driveSetup) }
            case .noClientID:
                session.problem = Problem(
                    "That file holds no Google client ID.",
                    advice:
                        "Ferry opens a property list only to read a Google client ID from it. Choose the file Google offered for your iOS client."
                )
            }
        }

        #if DEBUG
            /// `-FerryWake refresh|processing|shortcut|notification`: runs
            /// one wake at launch exactly as the system's background task
            /// would, since a test cannot make the system start one.
            private func wakeIfAsked() async {
                guard let name = LaunchArguments.string("FerryWake"), let source = WakeSource(rawValue: name),
                    !session.woke
                else { return }
                session.woke = true
                await AppRuntime.shared.wakeNow(source)
                await session.refresh()
            }
        #endif

        /// `-FerrySyncs list|new|<id>|preview:<id>|conflicts|trash:<id>|run:<id>`
        /// opens the Syncs place on that screen, for `make ios-screenshot`
        /// and the interface tests. A person never sets it.
        private func applyLaunchArguments() {
            guard let text = LaunchArguments.string("FerrySyncs"), session.launchRoute == nil,
                !session.launched
            else { return }
            session.launched = true
            session.deck.inUse.place = .syncs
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
