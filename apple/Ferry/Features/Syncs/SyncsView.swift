import FerryCore
import SwiftUI

/// Syncs (SPEC §16.2): each sync with its state at a glance and Run Now;
/// conflicts at the top when there are any.
struct SyncsView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?

    var body: some View {
        @Bindable var syncs = syncs
        Group {
            switch syncs.phase {
            case .loading:
                LoadingState()
            case .failed(let error):
                ErrorState(title: "Could not read your syncs", error: error) {
                    Task { await syncs.refresh() }
                }
            case .loaded:
                if syncs.syncs.isEmpty { empty } else { list }
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                if syncs.syncs.count > 1 { EditButton().accessibilityIdentifier("syncs.edit") }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    syncs.newSyncStart = nil
                    syncs.showsNewSync = true
                } label: {
                    Label("New Sync", systemImage: "plus")
                }
                .accessibilityIdentifier("syncs.new")
            }
        }
        .syncDestinations()
        .navigationDestination(item: $syncs.launchRoute) { route in
            SyncRouteView(route: route)
        }
        .sheet(isPresented: $syncs.showsNewSync) {
            NewSyncView(start: syncs.newSyncStart)
        }
        .sheet(item: Binding(get: { syncs.editing.map(EditTarget.init) }, set: { syncs.editing = $0?.id })) { target in
            SyncEditView(syncId: target.id)
        }
        .problemAlert($syncs.problem)
        .refreshable { await syncs.refresh() }
    }

    private struct EditTarget: Identifiable {
        let id: Int64
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("No crossings scheduled", systemImage: "ferry")
        } description: {
            Text(
                "A sync keeps a folder here and a folder somewhere else the same. You see what each run will do before it does it."
            )
        } actions: {
            Button("New Sync") {
                syncs.newSyncStart = nil
                syncs.showsNewSync = true
            }
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("syncs.empty.new")
        }
        // A container's identifier replaces its children's unless it is
        // said to contain them (SPEC §27).
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("syncs.empty")
    }

    /// The files no sync could carry, over every sync (SPEC §16.2: Issues
    /// at the top when there are any).
    private var totalIssues: UInt64 { syncs.syncs.reduce(0) { $0 + $1.issues } }

    private var list: some View {
        List {
            if syncs.openConflicts > 0 {
                Section {
                    NavigationLink(value: SyncRoute.conflicts(nil)) {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("^[\(syncs.openConflicts) conflict](inflect: true) to decide")
                                    .font(.body.weight(.medium))
                                Text("Both versions are safe. Choose which to keep.")
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        } icon: {
                            Image(systemName: "arrow.triangle.branch")
                                .foregroundStyle(.orange)
                        }
                    }
                    .accessibilityIdentifier("syncs.conflicts")
                }
            }
            if totalIssues > 0 {
                Section {
                    NavigationLink(value: SyncRoute.issues(nil)) {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("^[\(totalIssues) file](inflect: true) Ferry could not carry across")
                                    .font(.body.weight(.medium))
                                Text("Each is still where it was. See why, and what to do.")
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        } icon: {
                            Image(systemName: "exclamationmark.circle")
                                .foregroundStyle(.orange)
                        }
                    }
                    .accessibilityIdentifier("syncs.issues")
                }
            }
            Section {
                ForEach(syncs.syncs, id: \.sync.id) { sync in
                    NavigationLink(value: SyncRoute.detail(sync.sync.id)) {
                        SyncRow(sync: sync)
                    }
                    .accessibilityIdentifier("syncs.row.\(sync.sync.settings.name)")
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        Button {
                            Task { await syncs.setEnabled(sync.sync.id, !sync.sync.settings.enabled) }
                        } label: {
                            if sync.sync.settings.enabled {
                                Label("Turn Off", systemImage: "pause.circle")
                            } else {
                                Label("Turn On", systemImage: "play.circle")
                            }
                        }
                        .tint(sync.sync.settings.enabled ? .gray : .green)
                    }
                    .contextMenu { SyncRowMenu(sync: sync) }
                }
                .onMove { source, destination in
                    Task { await syncs.move(from: source, to: destination) }
                }
            } footer: {
                Text(
                    "Syncs marked “Syncs in background” also run while Ferry is closed, when iOS gives it time. The others run when you open Ferry, or when you start them."
                )
            }
        }
        .accessibilityIdentifier("syncs.list")
    }
}

/// A route reached without the navigation stack's own value: the screen a
/// launch argument asked for.
struct SyncRouteView: View {
    let route: SyncRoute

    var body: some View {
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

/// What a long press on a sync offers.
struct SyncRowMenu: View {
    @Environment(SyncsSession.self) private var syncs
    let sync: SyncOverview

    var body: some View {
        let id = sync.sync.id
        if syncs.status(of: sync) == .syncing {
            Button {
                syncs.cancel(id)
            } label: {
                Label("Cancel Run", systemImage: "stop.circle")
            }
            .disabled(!syncs.canCancel(id))
        } else if sync.sync.settings.enabled {
            Button {
                Task { await syncs.run(id) }
            } label: {
                Label("Run Now", systemImage: "play.circle")
            }
        }
        Button {
            syncs.editing = id
        } label: {
            Label("Edit", systemImage: "slider.horizontal.3")
        }
        Button {
            Task { await syncs.setEnabled(id, !sync.sync.settings.enabled) }
        } label: {
            if sync.sync.settings.enabled {
                Label("Turn Off", systemImage: "pause.circle")
            } else {
                Label("Turn On", systemImage: "play.circle")
            }
        }
    }
}

#if DEBUG
    #Preview {
        NavigationStack { SyncsView().navigationTitle("Syncs") }
            .syncPreview()
    }
#endif
