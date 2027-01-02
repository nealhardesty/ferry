import FerryCore
import SwiftUI

/// One sync (SPEC §16.2, "Sync detail"): its state, Run Now and Preview,
/// its places, and the ways into history, conflicts, issues, trash and what
/// is left out; edit, reset and delete.
struct SyncDetailView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let syncId: Int64

    @State private var trash: TrashSummary?
    @State private var exclusions = 0
    @State private var addsTarget = false
    @State private var removing: SyncTarget?
    @State private var asksReset = false
    @State private var asksDelete = false
    @State private var problem: Problem?

    var body: some View {
        Group {
            if let sync = syncs.sync(syncId) {
                content(sync)
            } else {
                ContentUnavailableView("This sync is no longer there", systemImage: "questionmark.folder")
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .task(id: syncs.live[syncId] == nil) { await loadCounts() }
        .onChange(of: syncs.skipNotice) { Task { await loadCounts() } }
        .problemAlert($problem)
        .accessibilityIdentifier("syncdetail")
    }

    private func loadCounts() async {
        trash = try? await app.core.syncTrashSummary(syncId: syncId)
        let byHand = (try? await app.core.exclusions(syncId: syncId))?.count ?? 0
        let skipped = (try? await app.core.skippedFolders(syncId: syncId)) ?? []
        exclusions = byHand + NotSynced.rows(skipped).count
    }

    @ViewBuilder
    private func content(_ sync: SyncOverview) -> some View {
        let status = syncs.status(of: sync)
        let settings = sync.sync.settings
        List {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text(verbatim: settings.name).font(.title2.weight(.bold))
                    SyncSidesLine(sync: sync)
                    SyncStatusLine(sync: sync, status: status)
                    SyncTriggerLabel(sync: sync)
                    SyncNextRunLabel(sync: sync)
                }
                .padding(.vertical, 2)
                if let live = syncs.live[syncId] {
                    LiveProgress(run: live, names: syncs.names(sync))
                }
                if status != .syncing, status != .off { otherWay(sync) }
                statusActions(sync, status)
            }

            SyncScheduleSection(sync: sync)

            Section {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        SyncPlaceLabel(locationId: settings.hubLocationId)
                        Spacer()
                        Text(settings.mode == .twoWay ? "Both ways" : "From here")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    PlaceWhereLine(
                        location: syncs.location(settings.hubLocationId), name: syncs.name(of: settings.hubLocationId))
                }
                .contextMenu { ShowInFilesButton(location: syncs.location(settings.hubLocationId)) }
                ForEach(sync.targets, id: \.pairId) { target in
                    TargetRow(sync: sync, target: target) { removing = target }
                }
                Button {
                    addsTarget = true
                } label: {
                    Label("Add Another Folder…", systemImage: "plus")
                }
                .accessibilityIdentifier("syncdetail.addtarget")
            } header: {
                Text("Folders")
            } footer: {
                Text(settings.mode.blurb)
            }

            Section {
                link(.history(syncId), "History", "clock", nil, "syncdetail.history")
                link(
                    .conflicts(syncId), "Conflicts", "arrow.triangle.branch",
                    sync.openConflicts > 0 ? String(localized: "\(sync.openConflicts) open") : nil,
                    "syncdetail.conflicts")
                link(
                    .issues(syncId), "Problems", "exclamationmark.circle", sync.issues > 0 ? "\(sync.issues)" : nil,
                    "syncdetail.issues")
                link(
                    .trash(syncId), "Trash", "trash",
                    trash.flatMap { $0.entries > 0 ? SyncFormat.bytes($0.bytes) : nil }, "syncdetail.trash")
                link(
                    .exclusions(syncId), "Not Synced", "minus.circle", exclusions > 0 ? "\(exclusions)" : nil,
                    "syncdetail.exclusions")
            }

            Section {
                Toggle(
                    "This Sync Is On",
                    isOn: Binding(
                        get: { settings.enabled }, set: { on in Task { await syncs.setEnabled(syncId, on) } })
                )
                .accessibilityIdentifier("syncdetail.enabled")
            } footer: {
                Text("Off, it never runs, by hand or otherwise. Nothing else changes.")
            }

            Section {
                Button("Reset…") { asksReset = true }
                    .accessibilityIdentifier("syncdetail.reset")
                Button("Remove Sync…", role: .destructive) { asksDelete = true }
                    .accessibilityIdentifier("syncdetail.delete")
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Edit") { syncs.editing = syncId }
                    .accessibilityIdentifier("syncdetail.edit")
            }
            // Everything the row's menu has, Remove included: never only
            // at the foot of this screen.
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    SyncRowMenu(sync: sync)
                } label: {
                    Label("More", systemImage: "ellipsis.circle")
                }
                .accessibilityIdentifier("syncdetail.more")
            }
        }
        .sheet(isPresented: $addsTarget) {
            SyncFolderPicker(
                role: .target, taken: Set(sync.targets.map(\.locationId) + [settings.hubLocationId]),
                suggestedName: settings.name
            ) { location in
                act { _ = try await app.core.addSyncTarget(syncId: syncId, locationId: location.id) }
            }
        }
        .confirmationDialog(
            "Remove this folder from the sync?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible, presenting: removing
        ) { target in
            Button("Remove from Sync", role: .destructive) {
                act { try await app.core.removeSyncTarget(pairId: target.pairId) }
            }
        } message: { target in
            Text(
                "The files in “\(syncs.name(of: target.locationId))” stay exactly as they are. The sync stops going there."
            )
        }
        .confirmationDialog(
            "Sync “\(settings.name)” now?",
            isPresented: Binding(get: { syncs.asksToRun == syncId }, set: { if !$0 { syncs.asksToRun = nil } }),
            titleVisibility: .visible
        ) {
            Button("Sync Now") { Task { await syncs.run(syncId) } }
                .accessibilityIdentifier("syncdetail.link-run.confirm")
        } message: {
            Text("A link asked Ferry to run this sync. Nothing runs unless you say so.")
        }
        .confirmationDialog("Reset this sync?", isPresented: $asksReset, titleVisibility: .visible) {
            Button("Reset") { act { try await app.core.resetSync(id: syncId) } }
                .accessibilityIdentifier("syncdetail.reset.confirm")
        } message: {
            Text(
                "Ferry starts over with these folders. No file is touched. The next run is a first run: it matches what is the same, copies the rest, deletes nothing, and asks first only if files are different in the two folders."
            )
        }
        .confirmationDialog("Remove this sync?", isPresented: $asksDelete, titleVisibility: .visible) {
            Button("Remove Sync", role: .destructive) { delete(emptyTrash: false) }
                .accessibilityIdentifier("syncdetail.delete.confirm")
            // Not while a vault of it is skipping what it cannot read:
            // the core refuses to empty a trash through one (SPEC §10.4).
            if let trash, trash.entries > 0, !syncs.isSkipping(syncId),
                syncs.sync(syncId).flatMap({ syncs.lockedVault(of: $0) }) == nil
            {
                Button("Remove Sync and Empty Its Trash", role: .destructive) { delete(emptyTrash: true) }
                    .accessibilityIdentifier("syncdetail.delete.with-trash")
            }
        } message: {
            if let trash, trash.entries > 0 {
                Text(
                    "The files in every folder stay where they are. Only the sync, its history and what it knows are removed. Its trash holds ^[\(trash.entries) item](inflect: true), \(SyncFormat.bytes(trash.bytes)): emptying it deletes those permanently."
                )
            } else {
                Text(
                    "The files in every folder stay where they are. Only the sync, its history and what it knows are removed."
                )
            }
        }
    }

    /// A computer no longer gives its files as before. Once the other way is
    /// taken the sync runs, as a first run, which asks.
    @ViewBuilder
    private func otherWay(_ sync: SyncOverview) -> some View {
        let computers = syncs.otherWays(of: sync, in: setup)
        if !computers.isEmpty {
            let failed = computers.contains { setup?.connection($0)?.stateCode == SshCode.filesFailed }
            let code = sync.lastRun?.errorCode
            let error = FerryError.Unsupported(
                detail: ErrorDetail(
                    code: failed || code == SshCode.filesFailed ? SshCode.filesFailed : SshCode.filesAnotherWay,
                    retryable: false, path: nil, message: nil))
            VStack(alignment: .leading, spacing: 4) {
                Text(error.headline).font(.subheadline.weight(.semibold))
                Text(error.advice).font(.subheadline).foregroundStyle(.secondary)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("syncdetail.other-way")
            ForEach(computers, id: \.self) { id in
                OtherWayButton(connectionId: id, name: computers.count > 1 ? setup?.connection(id)?.name : nil) {
                    Task { await syncs.run(syncId) }
                }
            }
        }
    }

    @ViewBuilder
    private func statusActions(_ sync: SyncOverview, _ status: SyncStatus) -> some View {
        switch status {
        case _ where syncs.unpickedFolder(of: sync) != nil && status != .syncing:
            if let folder = syncs.unpickedFolder(of: sync) {
                Text(
                    "“\(folder.name)” came from a backup and was not chosen on this device yet. Choose it, and the sync can run."
                )
                .font(.subheadline).foregroundStyle(.secondary)
                .accessibilityIdentifier("syncdetail.unpicked")
                ChooseFolderButton(locationId: folder.id, identifier: "syncdetail.choose-folder") {
                    Task { await syncs.refresh() }
                }
            }
        case .syncing:
            if syncs.canCancel(syncId) {
                Button("Stop", role: .destructive) { syncs.cancel(syncId) }
                    .accessibilityIdentifier("syncdetail.cancel")
            }
        case .off:
            Text("This sync is off.").font(.subheadline).foregroundStyle(.secondary)
            Button {
                syncs.perform(.turnOnAndSync, on: syncId, setup: setup, app: nil)
            } label: {
                Label("Turn On and Sync", systemImage: "play.fill").font(.body.weight(.semibold))
            }
            .accessibilityIdentifier("syncdetail.turn-on-and-sync")
        case .needsApproval:
            Text("A run stopped before changing anything, and needs approval.")
                .font(.subheadline).foregroundStyle(.secondary)
            NavigationLink(value: SyncRoute.preview(syncId)) {
                Label("Review Changes", systemImage: "list.bullet.rectangle").font(.body.weight(.semibold))
            }
            .accessibilityIdentifier("syncdetail.review")
        default:
            if status == .notRunYet {
                Text(
                    sync.sync.settings.reviewFirstRun
                        ? "It has not run yet. Its first run deletes nothing, and shows what it would do before it does it."
                        : "It has not run yet. Its first run deletes nothing, and asks only if files are different in the two folders."
                )
                .font(.subheadline).foregroundStyle(.secondary)
                .accessibilityIdentifier("syncdetail.notrun")
            }
            if case .due = status {
                Text(
                    "A run is overdue. It starts when Ferry is next given time, or now with Sync Now."
                )
                .font(.subheadline).foregroundStyle(.secondary)
            }
            if case .overdue(let detail) = status {
                Text(SyncOverdue.advice(waitingFor: detail, standing: syncs.standing(of: syncId)))
                    .font(.subheadline).foregroundStyle(.secondary)
                    .accessibilityIdentifier("syncdetail.overdue")
                if SyncWaiting.code(in: detail) == "tailscale_off" { OpenTailscaleButton() }
            }
            if case .waiting(let detail) = status {
                Text(SyncWaiting.advice(detail)).font(.subheadline).foregroundStyle(.secondary)
                    .accessibilityIdentifier("syncdetail.waiting")
                if SyncWaiting.code(in: detail) == "tailscale_off" { OpenTailscaleButton() }
                ForEach(syncs.connections(of: sync), id: \.self) { SignInButton(connectionId: $0) }
                if let vault = syncs.lockedVault(of: sync), let setup {
                    Button("Unlock “\(vault.vault.name)” and Sync") {
                        syncs.perform(
                            .unlockAndSync(vaultId: vault.vault.id, name: vault.vault.name), on: syncId, setup: setup,
                            app: nil)
                    }
                    .accessibilityIdentifier("syncdetail.unlock")
                } else if SyncWaiting.isSkipping(detail), let vault = syncs.skippingVault(of: sync), let setup {
                    // An ordinary unlock ends the skipping: the core
                    // replaces the vault's handle.
                    Button("Unlock “\(vault.vault.name)” Without Skipping") {
                        setup.present(.unlock(vaultId: vault.vault.id))
                    }
                    .accessibilityIdentifier("syncdetail.unlock-normally")
                }
            }
            if case .failed(let code) = status, syncs.otherWays(of: sync, in: setup).isEmpty {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: SyncReason.failure(code: code)).font(.subheadline)
                    if let code { Text(verbatim: code).font(.footnote.monospaced()).foregroundStyle(.secondary) }
                }
            }
            // One that waits for a vault has its button above: Unlock and Sync.
            if syncs.lockedVault(of: sync) == nil || setup == nil {
                Button {
                    Task { await syncs.run(syncId) }
                } label: {
                    Label("Sync Now", systemImage: "play.fill").font(.body.weight(.semibold))
                }
                .accessibilityIdentifier("syncdetail.run")
            }
            NavigationLink(value: SyncRoute.preview(syncId)) {
                Label("Preview Changes", systemImage: "list.bullet.rectangle")
            }
            .accessibilityIdentifier("syncdetail.preview")
        }
        if let last = sync.lastRun, status != .syncing {
            NavigationLink(value: SyncRoute.run(runId: last.id, syncId: syncId)) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Last run").font(.footnote).foregroundStyle(.secondary)
                    Text(verbatim: last.line(syncs.names(sync)))
                }
            }
            .accessibilityIdentifier("syncdetail.lastrun")
        }
    }

    private func link(
        _ route: SyncRoute, _ title: LocalizedStringResource, _ symbol: String, _ value: String?, _ id: String
    )
        -> some View
    {
        NavigationLink(value: route) {
            HStack {
                Label {
                    Text(title)
                } icon: {
                    Image(systemName: symbol)
                }
                Spacer()
                if let value {
                    Text(verbatim: value).foregroundStyle(.secondary).monospacedDigit()
                }
            }
        }
        .accessibilityIdentifier(id)
    }

    private func act(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch {
                problem = Problem(FerryError.from(error))
            }
            await syncs.refresh()
            await loadCounts()
        }
    }

    private func delete(emptyTrash: Bool) {
        Task {
            do {
                try await app.core.removeSync(id: syncId, emptyTrash: emptyTrash)
                await syncs.refresh()
                dismiss()
            } catch {
                problem = Problem(FerryError.from(error))
            }
        }
    }
}

/// One target of a sync: where it is, how its last run went, on or off.
private struct TargetRow: View {
    @Environment(SyncsSession.self) private var syncs
    let sync: SyncOverview
    let target: SyncTarget
    let remove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            row
            // Where the folder is, and whether other apps can see it.
            PlaceWhereLine(location: syncs.location(target.locationId), name: syncs.name(of: target.locationId))
        }
    }

    private var row: some View {
        HStack(alignment: .top) {
            SyncPlaceLabel(locationId: target.locationId, detail: line)
                .opacity(target.enabled ? 1 : 0.55)
            Spacer(minLength: 8)
            Menu {
                ShowInFilesButton(location: syncs.location(target.locationId))
                Button {
                    Task {
                        await syncs.attempt {
                            try await syncs.core.setSyncTargetEnabled(pairId: target.pairId, enabled: !target.enabled)
                        }
                    }
                } label: {
                    if target.enabled {
                        Label("Pause This Folder", systemImage: "pause.circle")
                    } else {
                        Label("Resume", systemImage: "play.circle")
                    }
                }
                if sync.targets.count > 1 {
                    Button(role: .destructive, action: remove) {
                        Label("Remove from Sync", systemImage: "minus.circle")
                    }
                }
            } label: {
                Label("Options for \(syncs.name(of: target.locationId))", systemImage: "ellipsis.circle")
                    .labelStyle(.iconOnly)
                    // A finger's width to tap, whatever the symbol's size.
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityIdentifier("syncdetail.target.menu")
        }
    }

    private var line: String {
        if !target.enabled { return String(localized: "Paused") }
        if target.firstRun, target.lastResult == .stoppedByGuard {
            return String(localized: "Nothing has been copied here yet: its first run needs approval")
        }
        if target.firstRun { return String(localized: "Nothing has been copied here yet") }
        switch target.lastResult {
        case .waiting: return String(localized: SyncWaiting.words(target.lastDetail))
        case .stoppedByGuard: return String(localized: "Needs approval. Nothing was changed")
        case .failed: return String(localized: "The last run could not finish here")
        case .doneWithIssues: return String(localized: "Done, with problems")
        case .done, nil:
            guard let when = target.lastSuccessMs ?? target.lastRunMs else {
                return String(localized: "Not synced yet")
            }
            return String(localized: "Synced \(SyncFormat.ago(when))")
        }
    }
}

#if DEBUG
    #Preview {
        NavigationStack { SyncDetailView(syncId: 5).syncDestinations() }.syncPreview()
    }
#endif
