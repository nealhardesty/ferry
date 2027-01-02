import FerryCore
import Observation
import SwiftUI

/// What a sync shows as its state (SPEC §16.3). Never a bare failure for
/// something that is only waiting.
enum SyncStatus: Equatable, Sendable {
    /// Switched off: it never runs.
    case off
    case syncing
    /// A guard stopped the run. The plan is ready to review.
    case needsApproval
    /// A condition is unmet; the detail names it.
    case waiting(String?)
    /// A scheduled run has been owed for longer than its margin
    /// (SPEC §5.7). With what it waits for, when that is known: "Overdue,
    /// waiting for power" tells the truth where "Overdue" alone would
    /// blame the system.
    case overdue(String?)
    /// A run is owed and starts at the next chance.
    case due
    /// It could not be carried out; the code says why.
    case failed(String?)
    /// The user stopped the last run.
    case cancelled
    /// Finished, with conflicts, skipped or failed files.
    case issues
    case upToDate
    /// Never run.
    case notRunYet

    var title: LocalizedStringResource {
        switch self {
        case .off: "Off"
        case .syncing: "Syncing"
        case .needsApproval: "Needs approval"
        case .waiting(let detail): SyncWaiting.words(detail)
        case .overdue: "Overdue"
        case .due: "Due"
        case .failed: "Could not run"
        case .cancelled: "Stopped"
        case .issues: "Done, with problems"
        case .upToDate: "Up to date"
        case .notRunYet: "Not run yet"
        }
    }

    var symbol: String {
        switch self {
        case .off: "pause.circle"
        case .syncing: "arrow.triangle.2.circlepath"
        case .needsApproval: "hand.raised.fill"
        case .waiting(let detail): SyncWaiting.symbol(detail)
        case .overdue: "clock.badge.exclamationmark"
        case .due: "clock"
        case .failed: "exclamationmark.octagon.fill"
        case .cancelled: "stop.circle"
        case .issues: "exclamationmark.triangle.fill"
        case .upToDate: "checkmark.circle.fill"
        case .notRunYet: "sparkles"
        }
    }

    /// Colour is decoration: the symbol and the words carry it (SPEC §22.7).
    var tint: Color {
        switch self {
        case .off, .cancelled, .notRunYet: .secondary
        case .syncing: .accentColor
        case .needsApproval, .issues, .overdue: .orange
        case .waiting, .due: .secondary
        case .failed: .red
        case .upToDate: .green
        }
    }
}

/// How far a run has got, pieced together from the core's events.
struct LiveRun: Equatable, Sendable {
    enum Phase: Equatable, Sendable {
        case scanning
        case planned
        case applying
        case finished(RunResult)
    }

    struct Pair: Equatable, Sendable {
        var phase: Phase = .scanning
        var summary: PlanSummary?
        var guards: [SyncGuard] = []
        var itemsDone: UInt64 = 0
        var itemsFailed: UInt64 = 0
        var bytesDone: UInt64 = 0
        var detail: String?

        var itemsTotal: UInt64 { summary?.changes ?? 0 }
        var bytesTotal: UInt64 { (summary?.bytesToTarget ?? 0) + (summary?.bytesToHub ?? 0) }
    }

    /// The file being worked on.
    struct Item: Equatable, Sendable {
        var id: Int64
        var pairId: Int64
        var path: String
        var action: SyncAction
        var side: SyncSide?
        var bytes: UInt64
        var bytesDone: UInt64 = 0
    }

    var runId: Int64
    var syncId: Int64
    var pairs: [Int64: Pair] = [:]
    /// The pairs in the order they were first heard of.
    var order: [Int64] = []
    var items: [Int64: Item] = [:]
    var latest: Item?
    var conflicts = 0

    var itemsDone: UInt64 { pairs.values.reduce(0) { $0 + $1.itemsDone } }
    var itemsTotal: UInt64 { pairs.values.reduce(0) { $0 + $1.itemsTotal } }
    var bytesTotal: UInt64 { pairs.values.reduce(0) { $0 + $1.bytesTotal } }
    var bytesDone: UInt64 {
        pairs.values.reduce(0) { $0 + $1.bytesDone } + items.values.reduce(0) { $0 + $1.bytesDone }
    }

    /// The furthest the run has been seen to get: what is shown never
    /// goes back, although a folder planned again starts its count again.
    private(set) var furthest: Double = 0

    /// Between 0 and 1 once there is a plan; `nil` while the folders are
    /// still being compared. By bytes where the plan has any, else by
    /// files. It only goes forward.
    var fraction: Double? {
        current.map { max($0, furthest) }
    }

    /// The same, as the counts stand at this moment.
    private var current: Double? {
        guard pairs.values.contains(where: { $0.summary != nil }) else { return nil }
        if bytesTotal > 0 { return min(1, Double(bytesDone) / Double(bytesTotal)) }
        if itemsTotal > 0 { return min(1, Double(itemsDone) / Double(itemsTotal)) }
        return nil
    }

    var isScanning: Bool {
        pairs.isEmpty || pairs.values.allSatisfy { $0.phase == .scanning }
    }

    mutating func pair(_ id: Int64, _ change: (inout Pair) -> Void) {
        if pairs[id] == nil {
            pairs[id] = Pair()
            order.append(id)
        }
        if var pair = pairs[id] {
            change(&pair)
            pairs[id] = pair
        }
    }

    /// Takes one event of this run. Returns false for an event of another.
    mutating func apply(_ event: Event) {
        switch event {
        case .syncPairScanning(_, let pairId):
            pair(pairId) { $0.phase = .scanning }
        case .syncPairPlanned(_, let pairId, let summary, let guards):
            pair(pairId) {
                $0.phase = .planned
                $0.summary = summary
                $0.guards = guards
                // A pair planned again (SPEC §6.11) starts its count again.
                $0.itemsDone = 0
                $0.bytesDone = 0
            }
        case .syncItemStarted(_, let pairId, let itemId, let path, let action, let side, let bytes):
            let item = Item(id: itemId, pairId: pairId, path: path, action: action, side: side, bytes: bytes)
            items[itemId] = item
            latest = item
            pair(pairId) { $0.phase = .applying }
        case .syncItemProgress(_, let itemId, let bytesDone, _):
            items[itemId]?.bytesDone = bytesDone
            if latest?.id == itemId { latest?.bytesDone = bytesDone }
        case .syncItemFinished(_, let pairId, let itemId, _, let state, _):
            let bytes = items.removeValue(forKey: itemId)?.bytes ?? 0
            pair(pairId) {
                if state == .failed { $0.itemsFailed += 1 }
                if state == .done {
                    $0.itemsDone += 1
                    $0.bytesDone += bytes
                }
            }
        case .syncConflictRaised:
            conflicts += 1
        case .syncPairFinished(_, let pairId, let result, let detail):
            pair(pairId) {
                $0.phase = .finished(result)
                $0.detail = detail
            }
        default:
            break
        }
        if let current { furthest = max(furthest, current) }
    }
}

extension Event {
    /// The run a sync event belongs to.
    var syncRunId: Int64? {
        switch self {
        case .syncRunStarted(let runId, _, _), .syncPairScanning(let runId, _),
            .syncPairPlanned(let runId, _, _, _), .syncItemStarted(let runId, _, _, _, _, _, _),
            .syncItemProgress(let runId, _, _, _), .syncItemFinished(let runId, _, _, _, _, _),
            .syncConflictRaised(let runId, _, _, _, _), .syncPairFinished(let runId, _, _, _),
            .syncRunFinished(let runId, _, _, _):
            runId
        default: nil
        }
    }
}

/// What the Syncs place knows above any one screen: every sync as the core
/// has it, the runs under way with their progress, and the names of the
/// places they join. Kept current from the core's events.
///
/// One is made at the root (`SyncsHost`) and read from the environment:
///
///     @Environment(SyncsSession.self) private var syncs
///
/// **Every run is started through here** (`run`, `approve`, and the app's
/// hook `cameForward`), so that there is one place holding the handle to
/// cancel it and one place that hears how it ended.
@MainActor
@Observable
final class SyncsSession {
    enum Phase: Equatable {
        case loading
        case loaded
        case failed(FerryError)
    }

    let core: any CoreClient

    private(set) var phase: Phase = .loading
    private(set) var syncs: [SyncOverview] = []
    private(set) var locations: [LocationRecord] = []
    private(set) var vaults: [VaultStatus] = []
    /// Runs under way, by sync.
    private(set) var live: [Int64: LiveRun] = [:]
    /// How the last run of each sync ended, for the runs this launch saw.
    private(set) var outcomes: [Int64: RunOutcome] = [:]
    private(set) var openConflicts: UInt64 = 0
    /// What each sync is doing about its triggers, as the core's one rule
    /// says (SPEC §5.8): waiting and for what, overdue, due, when next, and
    /// whether it can run with Ferry closed.
    private(set) var standings: [Int64: SyncStanding] = [:]
    /// How many times the standings have been asked for (`refreshStandings`).
    @ObservationIgnored private var standingsAsked = 0
    /// The runs whose end this session has already heard from their
    /// handles: the event saying one of them started may still be on its
    /// way, and must not show it as running again.
    @ObservationIgnored private var ended: [Int64] = []
    /// Called when the syncs or their standings have been read again:
    /// the next background wake, the overdue notices and the badge follow
    /// from them (`AppRuntime`). Not set in a preview or a unit test.
    @ObservationIgnored var afterRefresh: (@MainActor ([SyncStanding], [Int64: String]) -> Void)?
    /// When the core next wants to be asked what is due, while Ferry is open.
    @ObservationIgnored private var nextWakeMs: Int64?
    @ObservationIgnored private var lastTimedRun: Date?
    @ObservationIgnored private var environmentTask: Task<Void, Never>?
    /// Something a row's button could not do.
    var problem: Problem?
    /// A sync to open at launch, for screenshots and the interface tests.
    var launchRoute: SyncRoute? {
        get { deck.inUse.syncRoute }
        set { deck.inUse.syncRoute = newValue }
    }
    /// What the pane in use has pushed over the list of syncs, oldest first.
    var path: [SyncRoute] {
        get { deck.inUse.syncPath }
        set { deck.inUse.syncPath = newValue }
    }
    /// The window's panes: where a sync is shown.
    @ObservationIgnored let deck: PaneDeck
    var launched = false
    /// A link asked for this sync to be run: its screen asks first
    /// (SPEC §21.3, "a link only navigates").
    var asksToRun: Int64?
    /// Whether the wake a launch argument asked for has been run.
    @ObservationIgnored var woke = false
    /// Whether New Sync is up, and what it starts from.
    var showsNewSync = false
    /// Whether the list of what is syncing now is up (the strip opens it).
    var showsRunning = false
    /// How the last run to end ended, for the status strip (SPEC §16.1).
    var stripEnding: SyncStrip.Ending?
    /// What the strip last said of a run that is over, until `stripEnding`
    /// takes its place.
    private var stripLeaving: [Int64: SyncStrip.Running] = [:]
    /// What one tap just did, said at the foot of the screen (SPEC §16.2).
    var quickNotice: QuickSyncNotice?
    var newSyncStart: NewSyncStart?
    /// The sync whose settings are being edited.
    var editing: Int64?
    /// A sync whose removal is being asked, and one being renamed: asked
    /// from a row's menu, shown over the whole app (`SyncQuestions`).
    var removing: Int64?
    var renaming: Int64?
    /// An item on its way to being left out of a sync (Don't Sync This).
    var excluding: ExcludeRequest?
    /// A folder about which there is something to ask before it is
    /// skipped, and one whose copies may be removed (SPEC §6.15).
    var skipping: SkipRequest?
    var removingCopies: SkippedItem?
    /// What Don't Sync This just did to a folder, with Undo.
    var skipNotice: SkipNotice?
    /// Counted up as runs end: what the haptic at the root follows.
    private(set) var runsFinished = 0

    /// The handle that cancels each sync's run, whoever started the run.
    private var handles: [Int64: any SyncRunProtocol] = [:]
    private var runs: [Int64: Int64] = [:]
    private var follower: Task<Void, Never>?
    /// Wakes when the next schedule falls due while the app is open.
    private var timer: Task<Void, Never>?
    private var timedFor: Int64?
    /// A schedule fell due while the app was behind its lock or in the
    /// background: it is asked about when the app is forward again.
    private var owed = false
    /// The app is in front and unlocked, so a sync may start. `SyncsHost`
    /// keeps it: **a sync never starts behind the lock screen.**
    var isForward = true
    private var started = false
    private var wentBack = false

    init(core: any CoreClient, deck: PaneDeck? = nil) {
        self.deck = deck ?? PaneDeck()
        self.core = core
    }

    // MARK: Life: the app's hooks (ARCHITECTURE §9.7)

    /// Called once the core runs and the app is unlocked: tells the core the
    /// time zone, starts what is due at launch, and follows events.
    func start() async {
        guard !started else { return }
        started = true
        follow()
        await tellTimeZone()
        await refresh()
        await runDue()
    }

    /// The app went to the background: the next time it is active counts as
    /// coming forward.
    func wentToBackground() {
        wentBack = true
    }

    /// The app is active and unlocked. On the first call this is `start`;
    /// after a spell in the background it runs the "on open" syncs again.
    func cameForward() async {
        guard started else { return await start() }
        guard wentBack || owed else { return }
        // Only a spell in the background counts as opening the app again.
        let opened = wentBack
        wentBack = false
        owed = false
        await tellTimeZone()
        await runDue(appOpened: opened)
        await refresh()
    }

    /// Conflict copies and trash folders are named in local time, so the
    /// core is told the offset before the first sync call and whenever the
    /// time zone changes.
    func tellTimeZone() async {
        let minutes = Int32(TimeZone.current.secondsFromGMT() / 60)
        try? await core.setUtcOffset(minutes: minutes)
    }

    /// Starts what is due. `appOpened`: the app has just come forward,
    /// which is when the "on open" syncs run; without it, only schedules.
    private func runDue(appOpened: Bool = true) async {
        guard let due = try? await core.runDue(appOpened: appOpened) else { return }
        // Each handle says which sync it is; its outcome is waited for.
        for handle in due { watch(handle) }
    }

    private func follow() {
        follower?.cancel()
        let events = core.events()
        follower = Task { [weak self] in
            for await event in events {
                await self?.apply(event)
            }
        }
    }

    private func apply(_ event: Event) async {
        switch event {
        case .syncsChanged, .missed:
            await refresh()
        case .definitionsChanged:
            await reloadPlaces()
        case .environmentChanged:
            environmentChanged()
        case .noticesWaiting:
            // The standings that a notice is about have changed with it.
            await refreshStandings()
        case .vaultLocked:
            await reloadPlaces()
            // Whether a sync's vault is open skipping unreadable entries
            // is asked again whenever one locks or unlocks (SPEC §10.4).
            if let found = try? await core.syncs() { syncs = found }
        case .vaultUnlocked:
            await reloadPlaces()
            if let found = try? await core.syncs() { syncs = found }
            await resumeWaiting()
        case .syncRunStarted(let runId, let syncId, _):
            guard !ended.contains(runId) else { return }
            runs[runId] = syncId
            live[syncId] = LiveRun(runId: runId, syncId: syncId)
            if stripEnding?.syncId == syncId { stripEnding = nil }
            outcomes[syncId] = nil
            stripLeaving[syncId] = nil
            // A run this session did not start still gets its Cancel.
            if handles[syncId] == nil { await adoptRunning() }
        case .syncRunFinished(let runId, let syncId, let result, let counts):
            runsFinished += 1
            runs[runId] = nil
            keepOnStrip(syncId)
            live[syncId] = nil
            handles[syncId] = nil
            await refresh()
            stripLeaving[syncId] = nil
            noteEnded(syncId, result: result, counts: counts)
        default:
            guard let runId = event.syncRunId, let syncId = runs[runId] else { return }
            live[syncId]?.apply(event)
        }
    }

    // MARK: The status strip

    /// The runs under way, for the strip: in the order of the list.
    var stripRuns: [SyncStrip.Running] {
        syncs.compactMap { sync in
            let run = live[sync.sync.id]
            // A run the core says is under way, of which nothing has been
            // heard yet, is running all the same.
            guard run != nil || sync.running else { return stripLeaving[sync.sync.id] }
            return SyncStrip.Running(
                syncId: sync.sync.id, name: sync.sync.settings.name, done: run?.itemsDone ?? 0,
                total: run?.itemsTotal ?? 0, fraction: run?.fraction)
        }
    }

    /// The strip keeps a run's last line until it can say how the run
    /// ended. Gone for a moment in between, it moved what is above it,
    /// twice, from under a finger (SPEC §27, 2026-12-30).
    private func keepOnStrip(_ syncId: Int64) {
        if let line = stripRuns.first(where: { $0.syncId == syncId }) { stripLeaving[syncId] = line }
    }

    /// Says how a run ended: for three seconds, or until it is seen when
    /// it needs the person.
    private func noteEnded(_ syncId: Int64, result: RunResult, counts: RunCounts) {
        guard let sync = sync(syncId) else { return }
        var waiting: String?
        if case .waiting(let detail) = status(of: sync) { waiting = String(localized: SyncWaiting.words(detail)) }
        var ending = SyncStrip.ending(
            syncId: syncId, name: sync.sync.settings.name, result: result, counts: counts, waiting: waiting)
        // A run the person stopped is not a problem to look at.
        if status(of: sync) == .cancelled {
            ending = SyncStrip.Ending(
                syncId: syncId, text: String(localized: "\(sync.sync.settings.name): stopped"), symbol: "stop.circle",
                stays: false)
        }
        // One that stays is not pushed out by one that does not.
        if let shown = stripEnding, shown.stays, !ending.stays, shown.syncId != syncId { return }
        stripEnding = ending
        guard !ending.stays else { return }
        Task {
            try? await Task.sleep(for: .seconds(3))
            if stripEnding?.id == ending.id { stripEnding = nil }
        }
    }

    // MARK: Lists

    func refresh() async {
        do {
            syncs = try await core.syncs()
            openConflicts = (try? await core.openConflictCount(syncId: nil)) ?? 0
            if locations.isEmpty { await reloadPlaces() }
            phase = .loaded
            await adoptRunning()
            await refreshStandings()
            keepTime()
        } catch {
            if syncs.isEmpty { phase = .failed(FerryError.from(error)) }
        }
    }

    /// Reads every sync's standing again: one database read a sync.
    func refreshStandings() async {
        // Several things ask at once (an event, a run ending, a change of
        // circumstances), and the answers come back in any order: only the
        // answer to the latest question is shown, or an older one, read
        // before a run ended, would put "needs approval" back.
        standingsAsked += 1
        let asked = standingsAsked
        guard let found = try? await core.syncStandings(), asked == standingsAsked else { return }
        standings = Dictionary(found.map { ($0.syncId, $0) }, uniquingKeysWith: { first, _ in first })
        let request = DueRequest.wake(.timer, deadline: nil, inBackground: false)
        nextWakeMs = (try? await core.dueReport(request: request))?.nextWakeMs
        let names = Dictionary(
            syncs.map { ($0.sync.id, $0.sync.settings.name) }, uniquingKeysWith: { first, _ in first })
        afterRefresh?(found, names)
    }

    func standing(of syncId: Int64) -> SyncStanding? { standings[syncId] }

    /// The device's circumstances changed: a sync that waited for one of
    /// them may run now (SPEC §5.7, "as soon as the device reports the
    /// condition met"). Several changes close together are one question.
    private func environmentChanged() {
        environmentTask?.cancel()
        environmentTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled, let self else { return }
            await self.refreshStandings()
            guard self.isForward, self.started,
                self.standings.values.contains(where: { $0.state == .due || $0.state == .overdue })
            else { return }
            await self.runDue(appOpened: false)
            await self.refresh()
        }
    }

    func reloadPlaces() async {
        if let found = try? await core.locations() { locations = found }
        if let found = try? await core.vaults() { vaults = found }
        tuckedAway = await PlaceVisibility.tuckedAway(core: core, locations: locations, vaults: vaults)
        shareTops = await ShareLevel.tops(core: core, among: locations)
    }

    /// Locations whose top is a server's list of shares: a sync's folder is
    /// inside one, never the top itself (SPEC §8.11).
    private(set) var shareTops: Set<Int64> = []

    /// Locations a picker leaves out besides the hidden ones: a vault's
    /// encrypted files (`PlaceVisibility`). They stay in `locations`, where
    /// names are looked up.
    private(set) var tuckedAway: Set<Int64> = []
    /// The locations a side of a sync can be chosen from. `locations` also
    /// holds the folders syncs have as sides (`hidden`, SPEC §6.21): those
    /// are no places, and are never offered.
    var places: [LocationRecord] { locations.filter { !$0.hidden && !tuckedAway.contains($0.id) } }

    func sync(_ id: Int64) -> SyncOverview? {
        syncs.first { $0.sync.id == id }
    }

    func location(_ id: Int64) -> LocationRecord? {
        locations.first { $0.id == id }
    }

    /// How a side of a sync is named, on every screen: a place by its name,
    /// a folder inside one as "NAS › Photos/2026" (`SyncPlaces.label`).
    func name(of locationId: Int64) -> String {
        guard let location = location(locationId) else { return String(localized: "A removed location") }
        return SyncPlaces.label(location, among: locations)
    }

    /// The listed place a side is, or is a folder of.
    func place(of locationId: Int64) -> LocationRecord? {
        location(locationId).flatMap { SyncPlaces.place(of: $0, among: locations) }
    }

    /// The vault a location is the inside of, or is a folder inside.
    func vault(inside locationId: Int64) -> VaultStatus? {
        let inside = place(of: locationId)?.id ?? locationId
        return vaults.first { $0.vault.locationId == inside }
    }

    /// The names of the two sides of one of a sync's pairs.
    func names(_ sync: SyncOverview, target locationId: Int64? = nil) -> SideNames {
        let target = locationId ?? sync.targets.first?.locationId
        let targetName: String =
            if locationId == nil, sync.targets.count > 1 {
                String(localized: "\(sync.targets.count) folders")
            } else {
                target.map(name(of:)) ?? String(localized: "nowhere yet")
            }
        return SideNames(hub: name(of: sync.sync.settings.hubLocationId), target: targetName)
    }

    func names(_ sync: SyncOverview, pair pairId: Int64) -> SideNames {
        names(sync, target: sync.targets.first { $0.pairId == pairId }?.locationId)
    }

    /// A folder of a sync that came from a backup and was not chosen on
    /// this device yet: the sync cannot run until it is (SPEC §13).
    func unpickedFolder(of sync: SyncOverview) -> LocationRecord? {
        let ids = [sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)
        return ids.lazy.compactMap { self.place(of: $0)?.id ?? $0 }.compactMap(location).first(where: \.waitsToBePicked)
    }

    /// The locked vault a sync is waiting for, if that is why it waits.
    func lockedVault(of sync: SyncOverview) -> VaultStatus? {
        let ids = [sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)
        return ids.lazy.compactMap { self.vault(inside: $0) }.first { !$0.unlocked }
    }

    /// The first vault of a sync's that is unlocked to skip what it cannot
    /// read. No sync runs through it until it is unlocked normally.
    func skippingVault(of sync: SyncOverview) -> VaultStatus? {
        let ids = [sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)
        return ids.lazy.compactMap { self.vault(inside: $0) }.first { $0.unlocked && $0.skippingUnreadable }
    }

    func status(of sync: SyncOverview) -> SyncStatus {
        if !sync.sync.settings.enabled { return .off }
        if sync.running || live[sync.sync.id] != nil { return .syncing }
        if unpickedFolder(of: sync) != nil { return .waiting("folder_not_picked") }
        let standing = standings[sync.sync.id]
        if standing?.state == .needsApproval { return .needsApproval }
        // A sync that has never run shows its plan first, owed or not.
        guard let last = sync.lastRun, let result = last.result else { return .notRunYet }
        if result == .stoppedByGuard { return .needsApproval }
        if let standing {
            let detail = standing.waitingFor ?? (result == .waiting ? last.detail : nil)
            switch standing.state {
            case .overdue: return .overdue(nil)
            case .waiting: return standing.overdue ? .overdue(detail) : .waiting(detail)
            case .due: return .due
            case .off, .running, .needsApproval, .scheduled, .idle: break
            }
        }
        switch result {
        case .done:
            return sync.openConflicts > 0 || sync.issues > 0 ? .issues : .upToDate
        case .doneWithIssues:
            return .issues
        case .waiting:
            return .waiting(standing?.waitingFor ?? last.detail ?? sync.targets.compactMap(\.lastDetail).first)
        case .stoppedByGuard:
            return .needsApproval
        case .failed:
            return last.wasCancelled ? .cancelled : .failed(last.errorCode)
        }
    }

    /// Whether a sync can run with Ferry closed, and why not when it
    /// cannot (SPEC §5.8, §19.6). `nil` until the core has said.
    func runsInBackground(_ sync: SyncOverview) -> Bool? {
        standings[sync.sync.id]?.runsInBackground
    }

    // MARK: Runs

    /// Whether a run of this sync can be cancelled from here: it can
    /// whenever one is under way, whoever started it.
    func canCancel(_ syncId: Int64) -> Bool {
        handles[syncId] != nil
    }

    /// Starts a run by hand. One a guard stops changes nothing and ends
    /// as "needs approval" (SPEC §6.9).
    @discardableResult
    func run(_ syncId: Int64, trigger: RunTrigger = .manual) async -> RunOutcome? {
        do {
            let handle = try await core.startSync(id: syncId, trigger: trigger)
            return await finish(handle)
        } catch {
            problem = Problem(FerryError.from(error))
            return nil
        }
    }

    /// Shows a sync's own screen and runs it: what making a sync ends in
    /// (SPEC §16.2, D-19). The run is seen from its first moment. Only if
    /// it stops to ask is its plan shown, with why.
    func showAndRun(_ syncId: Int64, app: AppModel) {
        app.showsSettings = false
        // The pane it was begun in, whichever is in use by the end.
        let pane = deck.inUse
        pane.showSyncs([.detail(syncId)])
        Task {
            guard let outcome = await run(syncId), outcome.needsApproval else { return }
            // Still on that sync's screen: the question comes to the person.
            if pane.syncPath == [.detail(syncId)], pane.syncRoute == nil { pane.syncPath.append(.preview(syncId)) }
        }
    }

    /// Goes ahead with a run a guard stopped.
    @discardableResult
    func approve(runId: Int64, syncId: Int64) async throws -> RunOutcome? {
        let handle = try await core.approveRun(runId: runId)
        return await finish(handle)
    }

    func cancel(_ syncId: Int64) {
        handles[syncId]?.cancel()
    }

    /// Holds a run's handle while it runs, and hears how it ended.
    private func finish(_ handle: any SyncRunProtocol) async -> RunOutcome? {
        let syncId = handle.syncId()
        handles[syncId] = handle
        let outcome = try? await handle.wait()
        if handles[syncId] === handle { handles[syncId] = nil }
        // The finishing event may be a moment behind the handle.
        keepOnStrip(syncId)
        if let shown = live[syncId], handle.runId() == nil || shown.runId == handle.runId() { live[syncId] = nil }
        if let outcome { outcomes[syncId] = outcome }
        if let runId = handle.runId() {
            ended.append(runId)
            if ended.count > 32 { ended.removeFirst(ended.count - 32) }
        }
        await refresh()
        Task { [weak self] in
            // For a run whose finishing event is never heard.
            try? await Task.sleep(for: .seconds(2))
            if self?.live[syncId] == nil { self?.stripLeaving[syncId] = nil }
        }
        return outcome
    }

    /// Waits for a run this session did not start by hand.
    private func watch(_ handle: any SyncRunProtocol) {
        guard handles[handle.syncId()] == nil else { return }
        handles[handle.syncId()] = handle
        Task { [weak self] in await self?.finish(handle) }
    }

    /// Takes up the runs under way that this session holds no handle for:
    /// a scheduled run, one `run_due` started, one started before this
    /// session was. Each then shows as running, with its Cancel.
    func adoptRunning() async {
        for handle in await core.runningSyncs() where !handle.isFinished() {
            let syncId = handle.syncId()
            guard handles[syncId] == nil else { continue }
            // Its start may have been announced before anyone listened.
            if live[syncId] == nil, let runId = handle.runId() {
                runs[runId] = syncId
                live[syncId] = LiveRun(runId: runId, syncId: syncId)
            }
            watch(handle)
        }
    }

    // MARK: Schedules (SPEC §5.3)

    /// When a sync's schedule next asks for a run. `nil`: nobody can know
    /// (no schedule, or switched off), and nothing is shown.
    func nextRun(of sync: SyncOverview) -> Int64? {
        sync.sync.settings.enabled ? sync.nextRunMs : nil
    }

    /// While the app is open, the core is asked to start what is due at the
    /// moment it next wants to be asked (`DueReport.next_wake_ms`: the next
    /// scheduled firing, or the next try of a run that is owed; SPEC §15.4).
    /// A time that has come is asked about once and then not again for
    /// half a minute, so a sync whose conditions are unmet is not asked
    /// about over and over.
    private func keepTime() {
        let now = Date()
        let nowMs = Int64(now.timeIntervalSince1970 * 1000)
        let soonest = [nextWakeMs, syncs.compactMap { nextRun(of: $0) }.filter { $0 > nowMs }.min()]
            .compactMap { $0 }.min()
        guard soonest != timedFor else { return }
        timer?.cancel()
        timedFor = soonest
        guard let soonest else { return }
        var wait = Double(soonest - nowMs) / 1000 + 0.5
        if let lastTimedRun { wait = max(wait, 30 - now.timeIntervalSince(lastTimedRun)) }
        timer = Task { [weak self] in
            try? await Task.sleep(for: .seconds(max(0.5, wait)))
            guard !Task.isCancelled, let self else { return }
            self.timedFor = nil
            guard self.isForward else {
                self.owed = true
                return
            }
            self.lastTimedRun = Date()
            await self.runDue(appOpened: false)
            await self.refresh()
        }
    }

    /// A vault was unlocked: the syncs that were waiting for it, and that
    /// run by themselves when Ferry opens, run now.
    private func resumeWaiting() async {
        await refresh()
        for sync in syncs where sync.sync.settings.enabled && sync.sync.settings.triggers.contains(.onOpen) {
            guard case .waiting(let detail) = status(of: sync), SyncWaiting.code(in: detail) == "locked",
                lockedVault(of: sync) == nil, skippingVault(of: sync) == nil
            else { continue }
            let id = sync.sync.id
            Task { await self.run(id, trigger: .onOpen) }
        }
    }

    // MARK: Changing syncs

    func setEnabled(_ syncId: Int64, _ enabled: Bool) async {
        await attempt { try await self.core.setSyncEnabled(id: syncId, enabled: enabled) }
    }

    func move(from source: IndexSet, to destination: Int) async {
        var order = syncs
        order.move(fromOffsets: source, toOffset: destination)
        syncs = order
        await attempt { try await self.core.reorderSyncs(order: order.map(\.sync.id)) }
    }

    /// Does something, shows what went wrong if it did, and reads the list
    /// again either way.
    func attempt(_ work: @escaping () async throws -> Void) async {
        do {
            try await work()
        } catch {
            problem = Problem(FerryError.from(error))
        }
        await refresh()
    }
}
