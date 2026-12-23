import FerryCore
import Observation
import SwiftUI

/// One run (SPEC §16.2, "Run detail"): live while it runs, then its result
/// file by file, with the failures in words.
@MainActor
@Observable
final class RunDetailModel {
    /// Which items are listed.
    enum Filter: Hashable, CaseIterable {
        case all
        case failed
        case skipped

        var state: SyncItemState? {
            switch self {
            case .all: nil
            case .failed: .failed
            case .skipped: .skipped
            }
        }

        var title: LocalizedStringResource {
            switch self {
            case .all: "All"
            case .failed: "Failed"
            case .skipped: "Skipped"
            }
        }
    }

    let core: any CoreClient
    let runId: Int64

    private(set) var run: RunRecord?
    private(set) var failure: FerryError?
    /// How the run ended for each target, in order. Empty for a run made
    /// before the core kept that.
    private(set) var pairs: [PairOutcome] = []
    private(set) var items: [RunItemRecord] = []
    private(set) var next: Int64?
    private(set) var loadedItems = false
    var filter: Filter = .all {
        didSet { if filter != oldValue { Task { await loadItems(reset: true) } } }
    }

    init(core: any CoreClient, runId: Int64) {
        self.core = core
        self.runId = runId
    }

    func load() async {
        do {
            run = try await core.syncRun(id: runId)
            failure = nil
            pairs = (try? await core.syncRunPairs(runId: runId)) ?? []
            await loadItems(reset: true)
        } catch {
            failure = FerryError.from(error)
        }
    }

    func loadItems(reset: Bool) async {
        if !reset && next == nil { return }
        guard
            let page = try? await core.syncRunItems(
                runId: runId, state: filter.state, pairId: nil, after: reset ? nil : next, limit: 100)
        else { return }
        items = reset ? page.items : items + page.items
        next = page.next
        loadedItems = true
    }
}

struct RunDetailView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var app
    let runId: Int64
    let syncId: Int64

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: RunDetailModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        let live = syncs.live[syncId].flatMap { $0.runId == runId ? $0 : nil }
        Group {
            if let failure = model.failure {
                ErrorState(title: "Could not read this run", error: failure) { Task { await model.load() } }
            } else if let run = model.run, let sync = syncs.sync(syncId) {
                content(model, run, sync, live)
            } else {
                LoadingState()
            }
        }
        .navigationTitle("Run")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: live == nil) { await model.load() }
        .accessibilityIdentifier("run")
    }

    private func make() -> RunDetailModel {
        let model = RunDetailModel(core: app.core, runId: runId)
        holder.model = model
        return model
    }

    @ViewBuilder
    private func content(_ model: RunDetailModel, _ run: RunRecord, _ sync: SyncOverview, _ live: LiveRun?) -> some View
    {
        @Bindable var model = model
        let names = syncs.names(sync)
        List {
            Section {
                RunHeadline(run: run, names: names, live: live != nil)
                if let live {
                    ForEach(live.order, id: \.self) { pairId in
                        if let pair = live.pairs[pairId] {
                            LivePairRow(pair: pair, names: syncs.names(sync, pair: pairId))
                        }
                    }
                    LiveProgress(run: live, names: names)
                    if syncs.canCancel(syncId) {
                        Button("Cancel Run", role: .destructive) { syncs.cancel(syncId) }
                            .accessibilityIdentifier("run.cancel")
                    }
                } else {
                    explanation(run, sync)
                }
            }

            if live == nil, run.result != .waiting, run.result != .stoppedByGuard {
                Section("What it did") {
                    count(run.counts.filesToTarget, bytes: run.counts.bytesToTarget) {
                        SyncFormat.inflected("^[\($0) file](inflect: true) copied to \(names.target)")
                    }
                    count(run.counts.filesToHub, bytes: run.counts.bytesToHub) {
                        SyncFormat.inflected("^[\($0) file](inflect: true) copied to \(names.hub)")
                    }
                    count(run.counts.trashed) { SyncFormat.inflected("^[\($0) file](inflect: true) moved to trash") }
                    count(run.counts.renamed) { SyncFormat.inflected("^[\($0) file](inflect: true) renamed") }
                    count(run.counts.conflicts) { SyncFormat.inflected("^[\($0) conflict](inflect: true)") }
                    count(run.counts.failed) { SyncFormat.inflected("^[\($0) file](inflect: true) failed") }
                    count(run.counts.skipped) { SyncFormat.inflected("^[\($0) item](inflect: true) skipped") }
                    if run.counts == emptyCounts {
                        Text("Nothing needed doing. Both sides already agreed.")
                            .foregroundStyle(.secondary)
                    }
                }
            }

            // A sync with several places: how the run went in each.
            if live == nil, model.pairs.count > 1 {
                Section {
                    ForEach(model.pairs, id: \.pairId) { pair in
                        RunPairRow(pair: pair, name: placeName(pair.pairId, sync), wasCancelled: run.wasCancelled)
                    }
                } header: {
                    Text("Place by place")
                }
            }

            if live == nil, model.loadedItems, !(model.items.isEmpty && model.filter == .all) {
                Section {
                    Picker("Show", selection: $model.filter) {
                        ForEach(RunDetailModel.Filter.allCases, id: \.self) { filter in
                            Text(filter.title).tag(filter)
                        }
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("run.filter")
                    ForEach(model.items, id: \.id) { item in
                        RunItemRow(item: item, names: syncs.names(sync, pair: item.pairId))
                    }
                    if model.items.isEmpty {
                        Text("None.").foregroundStyle(.secondary)
                    }
                    if model.next != nil {
                        Button("Show More") { Task { await model.loadItems(reset: false) } }
                    }
                } header: {
                    Text("File by file")
                }
            } else if run.itemsPruned {
                Section {
                    Text(
                        "The file-by-file detail of this run is no longer kept. Ferry keeps it for the last 50 runs of each sync."
                    )
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                }
            }
        }
        .refreshable { await model.load() }
    }

    /// A target's name; a target taken out of the sync since has none.
    private func placeName(_ pairId: Int64, _ sync: SyncOverview) -> String {
        guard let target = sync.targets.first(where: { $0.pairId == pairId }) else {
            return String(localized: "A place no longer in this sync")
        }
        return syncs.name(of: target.locationId)
    }

    private var emptyCounts: RunCounts {
        RunCounts(
            filesToTarget: 0, filesToHub: 0, trashed: 0, renamed: 0, conflicts: 0, skipped: 0, failed: 0,
            bytesToTarget: 0, bytesToHub: 0)
    }

    /// Why a run that did not simply finish ended as it did, and what to do.
    @ViewBuilder
    private func explanation(_ run: RunRecord, _ sync: SyncOverview) -> some View {
        switch run.result {
        case .waiting:
            VStack(alignment: .leading, spacing: 4) {
                Text(SyncWaiting.advice(run.detail)).font(.subheadline).foregroundStyle(.secondary)
            }
            if let vault = syncs.lockedVault(of: sync), let setup {
                Button("Unlock “\(vault.vault.name)”") { setup.present(.unlock(vaultId: vault.vault.id)) }
            }
        case .stoppedByGuard:
            Text("Ferry stopped before changing anything, because the plan needs a look first.")
                .font(.subheadline).foregroundStyle(.secondary)
            NavigationLink(value: SyncRoute.preview(syncId)) {
                Label("Review the Plan", systemImage: "list.bullet.rectangle")
            }
            .accessibilityIdentifier("run.review")
        case .failed where !run.wasCancelled:
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: SyncReason.failure(code: run.errorCode))
                    .font(.subheadline)
                Text(
                    "What was already copied is kept and will not be copied again. Run it again when the cause is dealt with."
                )
                .font(.footnote).foregroundStyle(.secondary)
                if let code = run.errorCode {
                    Text(verbatim: code).font(.footnote.monospaced()).foregroundStyle(.secondary).textSelection(
                        .enabled)
                }
            }
        case .failed:
            Text("You stopped this run. What it had already copied is kept; the next run carries on from there.")
                .font(.subheadline).foregroundStyle(.secondary)
        case .doneWithIssues:
            if sync.openConflicts > 0 {
                NavigationLink(value: SyncRoute.conflicts(syncId)) {
                    Label(
                        "^[\(sync.openConflicts) conflict](inflect: true) to decide",
                        systemImage: "arrow.triangle.branch")
                }
            }
        default:
            EmptyView()
        }
    }

    @ViewBuilder
    private func count(_ value: UInt64, bytes: UInt64 = 0, _ words: (UInt64) -> String) -> some View {
        if value > 0 {
            HStack(alignment: .firstTextBaseline) {
                Text(verbatim: words(value))
                Spacer(minLength: 8)
                if bytes > 0 {
                    Text(verbatim: SyncFormat.bytes(bytes)).foregroundStyle(.secondary).monospacedDigit()
                }
            }
            .accessibilityElement(children: .combine)
        }
    }
}

/// How a run ended, when, and what started it.
struct RunHeadline: View {
    let run: RunRecord
    let names: SideNames
    var live = false

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.title3.weight(.semibold))
                Text(verbatim: when)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint).font(.title2)
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("run.result")
    }

    private var title: LocalizedStringResource {
        if live || run.result == nil { return "Syncing" }
        if run.wasCancelled { return "Cancelled" }
        if run.result == .waiting { return SyncWaiting.words(run.detail) }
        return run.result?.title ?? "Syncing"
    }

    private var when: String {
        let trigger = String(localized: run.trigger.title)
        var parts = [SyncFormat.stamp(run.startedMs), trigger]
        if let took = run.took, run.result == .done || run.result == .doneWithIssues {
            parts.append(SyncFormat.duration(took))
        }
        return parts.joined(separator: " · ")
    }

    private var symbol: String {
        if live || run.result == nil { return "arrow.triangle.2.circlepath" }
        if run.wasCancelled { return "stop.circle" }
        switch run.result {
        case .done: return "checkmark.circle.fill"
        case .doneWithIssues: return "exclamationmark.triangle.fill"
        case .waiting: return SyncWaiting.symbol(run.detail)
        case .stoppedByGuard: return "hand.raised.fill"
        case .failed: return "exclamationmark.octagon.fill"
        case nil: return "arrow.triangle.2.circlepath"
        }
    }

    private var tint: Color {
        if live || run.wasCancelled { return .secondary }
        switch run.result {
        case .done: return .green
        case .doneWithIssues, .stoppedByGuard: return .orange
        case .failed: return .red
        default: return .secondary
        }
    }
}

/// One target of a run under way: scanning, planned, copying, finished.
struct LivePairRow: View {
    let pair: LiveRun.Pair
    let names: SideNames

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(verbatim: names.target)
            Spacer(minLength: 8)
            Text(verbatim: words)
                .foregroundStyle(.secondary)
                .monospacedDigit()
        }
        .font(.subheadline)
        .accessibilityElement(children: .combine)
    }

    private var words: String {
        switch pair.phase {
        case .scanning: String(localized: "Looking at both sides")
        case .planned: SyncFormat.inflected("^[\(pair.itemsTotal) change](inflect: true) planned")
        case .applying: String(localized: "\(pair.itemsDone) of \(pair.itemsTotal)")
        case .finished(.waiting): String(localized: SyncWaiting.words(pair.detail))
        case .finished(.stoppedByGuard): String(localized: "Stopped to ask")
        case .finished(let result): String(localized: result.title)
        }
    }
}

/// One target of a finished run: the place, how the run ended there, and
/// what it did there in numbers.
struct RunPairRow: View {
    let pair: PairOutcome
    let name: String
    var wasCancelled = false

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: name)
                Text(verbatim: Self.result(pair, wasCancelled: wasCancelled)).font(.subheadline)
                if let numbers = Self.numbers(pair) {
                    Text(verbatim: numbers)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
            }
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("run.pair.\(name)")
    }

    /// How it ended here, in words: what it waits for, or that it stopped
    /// to ask, never a bare "failed" for either.
    static func result(_ pair: PairOutcome, wasCancelled: Bool = false) -> String {
        switch pair.result {
        case .waiting: String(localized: SyncWaiting.words(pair.detail))
        case .stoppedByGuard: String(localized: "Stopped to ask")
        case .failed where wasCancelled: String(localized: "Cancelled")
        case .failed: String(localized: "Could not finish here")
        case .done where pair.done == 0 && pair.failed == 0 && pair.skipped == 0 && pair.conflicts == 0:
            String(localized: "Nothing needed doing")
        case .done, .doneWithIssues: String(localized: pair.result.title)
        }
    }

    /// "47 done, 1 failed, 2 skipped, 1 conflict"; for a run that stopped
    /// to ask, what its plan held. `nil` when there is nothing to count.
    static func numbers(_ pair: PairOutcome) -> String? {
        var parts: [String] = []
        if pair.result == .stoppedByGuard {
            if pair.summary.changes > 0 {
                parts.append(SyncFormat.inflected("^[\(pair.summary.changes) change](inflect: true) planned"))
            }
        } else {
            if pair.done > 0 { parts.append(String(localized: "\(pair.done) done")) }
            if pair.failed > 0 { parts.append(String(localized: "\(pair.failed) failed")) }
            if pair.skipped > 0 { parts.append(String(localized: "\(pair.skipped) skipped")) }
        }
        if pair.conflicts > 0 {
            parts.append(SyncFormat.inflected("^[\(pair.conflicts) conflict](inflect: true)"))
        }
        if pair.issues > 0 {
            parts.append(SyncFormat.inflected("^[\(pair.issues) file](inflect: true) it cannot handle"))
        }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }

    private var symbol: String {
        if wasCancelled, pair.result == .failed { return "stop.circle" }
        switch pair.result {
        case .done: return "checkmark.circle.fill"
        case .doneWithIssues: return "exclamationmark.triangle.fill"
        case .waiting: return SyncWaiting.symbol(pair.detail)
        case .stoppedByGuard: return "hand.raised.fill"
        case .failed: return "exclamationmark.octagon.fill"
        }
    }

    private var tint: Color {
        if wasCancelled, pair.result == .failed { return .secondary }
        switch pair.result {
        case .done: return .green
        case .doneWithIssues, .stoppedByGuard: return .orange
        case .failed: return .red
        case .waiting: return .secondary
        }
    }
}

/// One item of a run: the file, what was done, and when it failed or was
/// skipped, why, in words with the code beside them.
struct RunItemRow: View {
    let item: RunItemRecord
    let names: SideNames

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: item.path).lineLimit(3)
                Text(verbatim: what).font(.subheadline)
                if item.state == .failed || item.state == .skipped {
                    Text(verbatim: SyncReason.failure(code: item.errorCode, message: item.errorMessage))
                        .font(.footnote)
                        .foregroundStyle(item.state == .failed ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                    if let code = item.errorCode {
                        Text(verbatim: item.attempts > 1 ? "\(code) · ×\(item.attempts)" : code)
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                    }
                } else if let detail = item.detail {
                    Text(verbatim: detail).font(.footnote).foregroundStyle(.secondary)
                }
            }
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("run.item")
    }

    private var what: String {
        var words = item.action.words(side: item.side, names)
        if item.bytes > 0 { words += " · " + SyncFormat.bytes(item.bytes) }
        switch item.state {
        case .failed: return String(localized: "Failed: \(words)")
        case .skipped: return String(localized: "Skipped")
        case .planned, .running: return String(localized: "Not done: \(words)")
        case .done: return words
        }
    }

    private var symbol: String {
        switch item.state {
        case .failed: "xmark.octagon.fill"
        case .skipped: "forward"
        default: item.action.symbol
        }
    }

    private var tint: Color {
        item.state == .failed ? .red : .secondary
    }
}

/// A sync's history (SPEC §5.6): one plain line a run, newest first.
struct SyncHistoryView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let syncId: Int64

    @State private var runs: [RunRecord] = []
    @State private var next: Int64?
    @State private var loaded = false
    @State private var failure: FerryError?

    var body: some View {
        Group {
            if let failure {
                ErrorState(title: "Could not read the history", error: failure) { Task { await load(reset: true) } }
            } else if !loaded {
                LoadingState()
            } else if runs.isEmpty {
                ContentUnavailableView(
                    "No runs yet", systemImage: "clock",
                    description: Text("Each run of this sync leaves one line here, with the detail a tap deeper."))
            } else {
                List {
                    ForEach(runs, id: \.id) { run in
                        NavigationLink(value: SyncRoute.run(runId: run.id, syncId: syncId)) {
                            HistoryRow(run: run, names: syncs.sync(syncId).map { syncs.names($0) })
                        }
                        .accessibilityIdentifier("history.run")
                    }
                    if next != nil {
                        Button("Show Older Runs") { Task { await load(reset: false) } }
                    }
                }
            }
        }
        .navigationTitle("History")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: syncs.live[syncId] == nil) { await load(reset: true) }
        .accessibilityIdentifier("history")
    }

    private func load(reset: Bool) async {
        do {
            let page = try await app.core.syncRuns(syncId: syncId, after: reset ? nil : next, limit: 30)
            runs = reset ? page.runs : runs + page.runs
            next = page.next
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }
}

struct HistoryRow: View {
    let run: RunRecord
    let names: SideNames?

    var body: some View {
        let names = names ?? SideNames(hub: "", target: "")
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: run.line(names))
                Text(verbatim: SyncFormat.stamp(run.startedMs))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint)
        }
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        if run.wasCancelled { return "stop.circle" }
        switch run.result {
        case .done: return "checkmark.circle.fill"
        case .doneWithIssues: return "exclamationmark.triangle.fill"
        case .waiting: return SyncWaiting.symbol(run.detail)
        case .stoppedByGuard: return "hand.raised.fill"
        case .failed: return "exclamationmark.octagon.fill"
        case nil: return "arrow.triangle.2.circlepath"
        }
    }

    private var tint: Color {
        if run.wasCancelled { return .secondary }
        switch run.result {
        case .done: return .green
        case .doneWithIssues, .stoppedByGuard: return .orange
        case .failed: return .red
        default: return .secondary
        }
    }
}

/// The files a sync cannot handle (SPEC §6.5): each listed once, with why.
struct SyncIssuesView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let syncId: Int64

    @State private var issues: [SyncIssue] = []
    @State private var loaded = false

    var body: some View {
        Group {
            if !loaded {
                LoadingState()
            } else if issues.isEmpty {
                ContentUnavailableView(
                    "No issues", systemImage: "checkmark.circle",
                    description: Text("Files this sync cannot carry across are listed here, with the reason."))
            } else {
                List {
                    Section {
                        ForEach(issues, id: \.id) { issue in
                            Label {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(verbatim: issue.path)
                                    Text(verbatim: SyncReason.failure(code: issue.code))
                                        .font(.subheadline)
                                    Text(verbatim: where_(issue))
                                        .font(.footnote)
                                        .foregroundStyle(.secondary)
                                }
                            } icon: {
                                Image(systemName: "exclamationmark.circle").foregroundStyle(.orange)
                            }
                            .accessibilityElement(children: .combine)
                            .accessibilityIdentifier("issues.row")
                        }
                    } footer: {
                        Text(
                            "Ferry never renames a file to make it fit. These stay where they are and are left out, until the name or the file changes."
                        )
                    }
                }
            }
        }
        .navigationTitle("Issues")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            issues = (try? await app.core.syncIssues(syncId: syncId, after: nil, limit: 500))?.issues ?? []
            loaded = true
        }
        .accessibilityIdentifier("issues")
    }

    private func where_(_ issue: SyncIssue) -> String {
        let seen = SyncFormat.ago(issue.firstSeenMs)
        guard let sync = syncs.sync(syncId), let side = issue.side else {
            return String(localized: "First seen \(seen) · \(issue.code)")
        }
        let name = syncs.names(sync, pair: issue.pairId).name(side)
        return String(localized: "In \(name) · first seen \(seen) · \(issue.code)")
    }
}

/// What is left out of a sync (SPEC §6.15), and the way back in.
struct SyncExclusionsView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let syncId: Int64

    @State private var exclusions: [ExclusionRecord] = []
    @State private var loaded = false
    @State private var problem: Problem?

    var body: some View {
        Group {
            if !loaded {
                LoadingState()
            } else if exclusions.isEmpty {
                ContentUnavailableView(
                    "Everything syncs", systemImage: "checkmark.circle",
                    description: Text(
                        "To leave a folder or a file out of this sync, use Don't Sync This on it in Browse."))
            } else {
                List {
                    Section {
                        ForEach(exclusions, id: \.id) { exclusion in
                            HStack {
                                Label {
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(verbatim: exclusion.path)
                                        Text(verbatim: detail(exclusion))
                                            .font(.footnote)
                                            .foregroundStyle(.secondary)
                                    }
                                } icon: {
                                    Image(systemName: exclusion.isFolder ? "folder.badge.minus" : "doc.badge.ellipsis")
                                }
                                .accessibilityElement(children: .combine)
                                Spacer(minLength: 8)
                                Button("Include Again") { include(exclusion) }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                    .accessibilityIdentifier("exclusions.include")
                            }
                        }
                    } footer: {
                        Text(
                            "Nothing ever happens to these on the first folder. Including one again brings it back on the next run, as on a first run: what is there is matched, the rest is copied, nothing is deleted."
                        )
                    }
                }
            }
        }
        .navigationTitle("Left Out")
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .problemAlert($problem)
        .accessibilityIdentifier("exclusions")
    }

    private func load() async {
        exclusions = (try? await app.core.exclusions(syncId: syncId)) ?? []
        loaded = true
    }

    private func detail(_ exclusion: ExclusionRecord) -> String {
        let scope: String
        if let pair = exclusion.pairId, let sync = syncs.sync(syncId),
            let target = sync.targets.first(where: { $0.pairId == pair })
        {
            scope = String(localized: "Left out of \(syncs.name(of: target.locationId))")
        } else {
            scope = String(localized: "Left out everywhere")
        }
        let copies =
            exclusion.keptCopies
            ? String(localized: "copies kept, no longer updated") : String(localized: "copies removed")
        return "\(scope) · \(copies)"
    }

    private func include(_ exclusion: ExclusionRecord) {
        Task {
            do {
                try await app.core.include(exclusionId: exclusion.id)
            } catch {
                problem = Problem(FerryError.from(error))
            }
            await load()
        }
    }
}

#if DEBUG
    #Preview("Run") {
        NavigationStack { RunDetailView(runId: 501, syncId: 5) }.syncPreview()
    }
#endif
