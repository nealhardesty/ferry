import FerryCore
import SwiftUI

/// Plan preview (SPEC §16.2): what a run would do, target by target, with
/// the reason beside every item, the guards that tripped in plain words,
/// and Approve. Nothing is changed by looking.
struct PlanPreviewView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var app
    let syncId: Int64

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: PlanPreviewModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        Group {
            switch model.phase {
            case .loading:
                LoadingState(title: "Reading both folders")
            case .failed(let error):
                ErrorState(title: "Could not work out the changes", error: error) {
                    Task { await model.load() }
                }
            case .loaded:
                if let sync = syncs.sync(syncId) {
                    content(model, sync)
                } else {
                    ContentUnavailableView("This sync is no longer there", systemImage: "questionmark.folder")
                }
            }
        }
        .navigationTitle("Changes")
        .navigationBarTitleDisplayMode(.inline)
        .task { if model.phase == .loading { await model.load() } }
    }

    private func make() -> PlanPreviewModel {
        let model = PlanPreviewModel(core: app.core, syncId: syncId)
        holder.model = model
        return model
    }

    @ViewBuilder
    private func content(_ model: PlanPreviewModel, _ sync: SyncOverview) -> some View {
        @Bindable var model = model
        let live = syncs.live[syncId]
        List {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text(verbatim: sync.sync.settings.name).font(.title3.weight(.semibold))
                    SyncSidesLine(sync: sync)
                    Text(headline(model))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("plan.headline")
                }
                .padding(.vertical, 2)
                if let live {
                    LiveProgress(run: live, names: syncs.names(sync))
                }
                if let ending = model.ending { endingRow(ending, sync) }
            }

            if model.firstRun && model.ending == nil {
                Section {
                    Label {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("A first run deletes nothing")
                                .font(.body.weight(.semibold))
                            Text(
                                "Files that are already the same in both folders are matched. The rest are copied. Nothing is removed or replaced in either folder."
                            )
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        }
                    } icon: {
                        Image(systemName: "checkmark.shield.fill").foregroundStyle(.green)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("plan.firstrun")
                }
            }

            // Every reason is said, each with its numbers (D-19: a run that
            // stops says exactly why). But "the sync changed since it last
            // ran" would be untrue of one that never ran.
            let stops = model.stops.filter { stop in
                !(model.firstRun && stop.guard.code == "needs_preview")
            }
            if !stops.isEmpty {
                Section {
                    ForEach(Array(stops.enumerated()), id: \.offset) { _, stop in
                        GuardRow(sentinel: stop.guard, names: syncs.names(sync, pair: stop.pairId))
                    }
                } header: {
                    Text("Why it needs approval")
                } footer: {
                    Text(
                        "Nothing has been changed. If this is what you meant, approve it. If not, go back: the run stays stopped."
                    )
                }
            }

            ForEach(model.pairs, id: \.pairId) { pair in
                Section {
                    PairSummary(pair: pair, names: syncs.names(sync, pair: pair.pairId), mode: sync.sync.settings.mode)
                    if pair.waiting != nil, let vault = syncs.vault(inside: pair.locationId), !vault.unlocked, let setup
                    {
                        Button("Unlock “\(vault.vault.name)”") {
                            setup.unlock(vault.vault.id) { await model.load() }
                        }
                    }
                } header: {
                    Text(verbatim: syncs.name(of: pair.locationId))
                }
            }

            if let pairId = model.pairId, let pair = model.pairs.first(where: { $0.pairId == pairId }),
                pair.waiting == nil, pair.items > 0
            {
                Section {
                    if model.pairs.count > 1 {
                        Picker("Folder", selection: $model.pairId) {
                            ForEach(model.pairs, id: \.pairId) { pair in
                                Text(verbatim: syncs.name(of: pair.locationId)).tag(Optional(pair.pairId))
                            }
                        }
                    }
                    Toggle("Changes Only", isOn: $model.changesOnly)
                        .accessibilityIdentifier("plan.changesonly")
                    if model.actions.count > 1 {
                        Picker("Show", selection: $model.action) {
                            Text("Everything").tag(SyncAction?.none)
                            ForEach(model.actions, id: \.self) { action in
                                Text(action.filterTitle).tag(Optional(action))
                            }
                        }
                        .accessibilityIdentifier("plan.filter")
                    }
                    let names = syncs.names(sync, pair: pairId)
                    ForEach(Array(model.visibleItems.enumerated()), id: \.offset) { _, item in
                        PlanItemRow(item: item, names: names)
                    }
                    if model.nextOffset != nil {
                        Button("Show More") { Task { await model.loadItems(reset: false) } }
                            .accessibilityIdentifier("plan.more")
                    }
                    if model.visibleItems.isEmpty {
                        Text(
                            model.changesOnly ? "No changes. Both folders are already the same here." : "Nothing here."
                        )
                        .foregroundStyle(.secondary)
                    }
                } header: {
                    Text("^[\(model.total) item](inflect: true), each with its reason")
                }
            }
        }
        .safeAreaInset(edge: .bottom) {
            if !model.allWaiting && (model.needsApproval || !model.isEmpty) && live == nil {
                Button {
                    Task { await model.approve(through: syncs) }
                } label: {
                    Group {
                        if model.approving {
                            ProgressView()
                        } else {
                            Text(model.needsApproval ? "Approve" : "Sync Now")
                        }
                    }
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(model.approving)
                .accessibilityIdentifier("plan.approve")
                .padding()
                .background(.bar)
            } else if live != nil, syncs.canCancel(syncId) {
                Button(role: .cancel) {
                    syncs.cancel(syncId)
                } label: {
                    Text("Stop").font(.headline).frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                .controlSize(.large)
                .accessibilityIdentifier("plan.cancel")
                .padding()
                .background(.bar)
            }
        }
        .refreshable { await model.load() }
        .problemAlert($model.problem)
    }

    private func headline(_ model: PlanPreviewModel) -> LocalizedStringResource {
        if model.allWaiting {
            return "This sync is waiting. Its changes cannot be listed until it can read both folders."
        }
        if model.isEmpty && !model.needsApproval { return "Nothing to do. Both folders are the same." }
        return "Nothing has been changed. This is what a run would do now."
    }

    @ViewBuilder
    private func endingRow(_ ending: PlanPreviewModel.Ending, _ sync: SyncOverview) -> some View {
        switch ending {
        case .planChanged:
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text("This is no longer what the run would do").font(.body.weight(.semibold))
                    Text("Nothing was done. These are the changes now: look again, then approve.")
                        .font(.subheadline).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: "arrow.triangle.2.circlepath").foregroundStyle(.orange)
            }
            .accessibilityIdentifier("plan.changed")
        case .ran(let run):
            NavigationLink(value: SyncRoute.run(runId: run.id, syncId: syncId)) {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(run.wasCancelled ? "Stopped" : run.result?.title ?? "Finished")
                            .font(.body.weight(.semibold))
                        Text(verbatim: run.line(syncs.names(sync)))
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                } icon: {
                    Image(systemName: run.result == .done ? "checkmark.circle.fill" : "info.circle.fill")
                        .foregroundStyle(run.result == .done ? .green : .orange)
                }
            }
            .accessibilityIdentifier("plan.result")
        }
    }
}

/// One guard: what tripped, in a sentence that names the side.
struct GuardRow: View {
    let sentinel: SyncGuard
    let names: SideNames

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 4) {
                Text(sentinel.title).font(.body.weight(.semibold))
                Text(verbatim: sentinel.sentence(names))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } icon: {
            Image(systemName: sentinel.symbol).foregroundStyle(.orange)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("plan.guard.\(sentinel.code)")
    }
}

/// One target's plan in numbers: copies each way, what goes to trash,
/// conflicts, and the bytes.
struct PairSummary: View {
    let pair: PairPlan
    let names: SideNames
    let mode: SyncMode

    var body: some View {
        let summary = pair.summary
        if let waiting = pair.waiting {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(SyncWaiting.words(waiting)).font(.body.weight(.medium))
                    Text(SyncWaiting.advice(waiting)).font(.footnote).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: SyncWaiting.symbol(waiting))
            }
            .accessibilityIdentifier("plan.waiting")
        } else if pair.changes == 0 && summary.openConflicts == 0 {
            Label("Nothing to do here", systemImage: "checkmark.circle")
                .foregroundStyle(.secondary)
        } else {
            line(summary.copyToTarget, "arrow.right.circle", bytes: summary.bytesToTarget) {
                SyncFormat.inflected("^[\($0) file](inflect: true) to copy to \(names.target)")
            }
            line(summary.copyToHub, "arrow.left.circle", bytes: summary.bytesToHub) {
                SyncFormat.inflected("^[\($0) file](inflect: true) to copy to \(names.hub)")
            }
            line(summary.removesOnTarget, "trash") {
                SyncFormat.inflected("^[\($0) file](inflect: true) to move to trash in \(names.target)")
            }
            line(summary.removesOnHub, "trash") {
                SyncFormat.inflected("^[\($0) file](inflect: true) to move to trash in \(names.hub)")
            }
            line(summary.renames, "pencil") { SyncFormat.inflected("^[\($0) file](inflect: true) to rename") }
            line(summary.conflicts, "arrow.triangle.branch") {
                SyncFormat.inflected(
                    "^[\($0) conflict](inflect: true): nothing is lost, both versions are kept or you are asked")
            }
            line(summary.skips, "forward") {
                SyncFormat.inflected("^[\($0) item](inflect: true) skipped, with the reason listed")
            }
        }
        if pair.issues > 0 {
            Label(
                "^[\(pair.issues) file](inflect: true) this sync cannot copy", systemImage: "exclamationmark.circle"
            )
            .foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private func line(_ count: UInt64, _ symbol: String, bytes: UInt64 = 0, _ words: (UInt64) -> String) -> some View {
        if count > 0 {
            HStack(alignment: .firstTextBaseline) {
                Label {
                    Text(verbatim: words(count))
                } icon: {
                    Image(systemName: symbol)
                }
                Spacer(minLength: 8)
                if bytes > 0 {
                    Text(verbatim: SyncFormat.bytes(bytes))
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
            }
            .accessibilityElement(children: .combine)
        }
    }
}

/// One item of a plan: the file, what would be done to it, and why.
struct PlanItemRow: View {
    let item: PlanItemRecord
    let names: SideNames

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: item.path)
                    .font(.body)
                    .lineLimit(3)
                Text(verbatim: what)
                    .font(.subheadline)
                Text(verbatim: SyncReason.words(code: item.reasonCode, fallback: item.reason, names))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: item.action.symbol)
                .foregroundStyle(item.isChange ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("plan.item")
    }

    private var what: String {
        var words = item.action.words(side: item.side, names)
        if let from = item.fromPath { words = String(localized: "\(words), from \(from)") }
        if item.bytes > 0 { words += " · " + SyncFormat.bytes(item.bytes) }
        return words
    }
}

#if DEBUG
    #Preview("Safety check") {
        NavigationStack { PlanPreviewView(syncId: 4) }.syncPreview()
    }
#endif

#if DEBUG
    #Preview("First run") {
        NavigationStack { PlanPreviewView(syncId: 6) }.syncPreview()
    }
#endif
