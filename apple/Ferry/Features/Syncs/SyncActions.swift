import FerryCore
import SwiftUI

/// What the one main button of a sync does, as the sync stands. An
/// action that is offered is done: a sync that is off is turned on first,
/// and one behind a locked vault asks for the vault and then carries on.
enum SyncStart: Equatable, Sendable {
    case stop
    case review
    case syncNow
    case turnOnAndSync
    case unlockAndSync(vaultId: Int64, name: String)

    var title: String {
        switch self {
        case .stop: String(localized: "Stop")
        case .review: String(localized: "Review Changes")
        case .syncNow: String(localized: "Sync Now")
        case .turnOnAndSync: String(localized: "Turn On and Sync")
        case .unlockAndSync(_, let name): String(localized: "Unlock “\(name)” and Sync")
        }
    }

    var symbol: String {
        switch self {
        case .stop: "stop.circle"
        case .review: "list.bullet.rectangle"
        case .syncNow, .turnOnAndSync: "play.circle"
        case .unlockAndSync: "lock.open"
        }
    }

    /// | The sync | The button |
    /// |---|---|
    /// | is running | Stop |
    /// | is off | Turn On and Sync |
    /// | has a folder in a locked vault | Unlock “‹vault›” and Sync |
    /// | needs approval | Review Changes |
    /// | anything else | Sync Now |
    static func of(running: Bool, enabled: Bool, lockedVault: (id: Int64, name: String)?, needsApproval: Bool)
        -> SyncStart
    {
        if running { return .stop }
        if !enabled { return .turnOnAndSync }
        if let lockedVault { return .unlockAndSync(vaultId: lockedVault.id, name: lockedVault.name) }
        return needsApproval ? .review : .syncNow
    }
}

extension SyncsSession {
    func start(of sync: SyncOverview) -> SyncStart {
        let status = status(of: sync)
        return SyncStart.of(
            running: status == .syncing, enabled: sync.sync.settings.enabled,
            lockedVault: lockedVault(of: sync).map { ($0.vault.id, $0.vault.name) },
            needsApproval: status == .needsApproval)
    }

    /// Does what the main button says. `setup` asks for a vault; `app`
    /// goes to the changes when they are to be reviewed.
    func perform(_ start: SyncStart, on syncId: Int64, setup: SetupSession?, app: AppModel?) {
        switch start {
        case .stop:
            cancel(syncId)
        case .review:
            show([.detail(syncId), .preview(syncId)])
        case .syncNow:
            Task { await run(syncId) }
        case .turnOnAndSync:
            Task {
                await setEnabled(syncId, true)
                guard let sync = sync(syncId), sync.sync.settings.enabled else { return }
                // Turned on, it may still be behind a locked vault.
                let next = self.start(of: sync)
                if next != .turnOnAndSync, next != .stop { perform(next, on: syncId, setup: setup, app: app) }
            }
        case .unlockAndSync(let vaultId, _):
            setup?.unlock(vaultId) { [weak self] in
                guard let self else { return }
                await self.refresh()
                _ = await self.run(syncId)
            }
        }
    }

    /// The connections a sync's folders are on, for Sign In beside a sync
    /// that waits for one.
    func connections(of sync: SyncOverview) -> [Int64] {
        let ids = [sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)
        var found: [Int64] = []
        for id in ids {
            if let connection = location(id)?.connectionId, !found.contains(connection) { found.append(connection) }
        }
        return found
    }

    /// The computers over SSH of this sync whose files come in another way
    /// now, as its last run or the connection itself found.
    func otherWays(of sync: SyncOverview, in setup: SetupSession?) -> [Int64] {
        let met = SshCode.isOtherWay(sync.lastRun?.errorCode)
        return connections(of: sync).filter { id in
            guard let connection = setup?.connection(id), connection.kind == .ssh else { return false }
            return met || SshCode.isOtherWay(connection.stateCode)
        }
    }

    /// Shows screens of a sync from anywhere in the app.
    func show(_ routes: [SyncRoute]) {
        let pane = deck.inUse
        pane.leave { pane.showSyncs(routes) }
    }

    /// Takes a sync out of Ferry. The files in its folders stay.
    func remove(_ syncId: Int64, emptyTrash: Bool) async {
        if canCancel(syncId) {
            cancel(syncId)
            // A run that is stopping holds its sync for a moment.
            for _ in 0..<40 where canCancel(syncId) { try? await Task.sleep(for: .milliseconds(50)) }
        }
        path.removeAll { $0.syncId == syncId }
        await attempt { try await self.core.removeSync(id: syncId, emptyTrash: emptyTrash) }
    }

    /// Gives a sync another name, and changes nothing else of it.
    func rename(_ syncId: Int64, to name: String) async {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let sync = sync(syncId), !name.isEmpty, name != sync.sync.settings.name else { return }
        let form = SyncFormModel(core: core, editing: sync)
        form.name = name
        form.nameIsOwn = true
        if await form.save() == nil {
            problem = form.overlap ?? form.problem ?? Problem("The sync could not be renamed.")
        }
        await refresh()
    }
}

extension SyncRoute {
    /// The sync a screen is about, when it is about one.
    var syncId: Int64? {
        switch self {
        case .detail(let id), .preview(let id), .history(let id), .trash(let id), .exclusions(let id): return id
        case .run(_, let syncId): return syncId
        case .conflicts(let id), .issues(let id): return id
        case .conflict(_, let syncId): return syncId
        }
    }
}

/// Everything that can be done to a sync, from wherever its row is: the
/// Syncs list, the sidebar. The same actions as on its own screen.
struct SyncRowMenu: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var app: AppModel?
    let sync: SyncOverview

    var body: some View {
        let id = sync.sync.id
        let start = syncs.start(of: sync)
        Section {
            Button {
                syncs.perform(start, on: id, setup: setup, app: app)
            } label: {
                Label(start.title, systemImage: start.symbol)
            }
            .disabled(start == .stop && !syncs.canCancel(id))
            if start != .stop, start != .review {
                Button {
                    syncs.show([.detail(id), .preview(id)])
                } label: {
                    Label("Preview Changes", systemImage: "list.bullet.rectangle")
                }
            }
        }
        Section {
            Button {
                syncs.show([.detail(id), .history(id)])
            } label: {
                Label("History", systemImage: "clock")
            }
            Button {
                syncs.show([.detail(id), .trash(id)])
            } label: {
                Label("Trash", systemImage: "trash")
            }
        }
        Section {
            Button {
                syncs.renaming = id
            } label: {
                Label("Rename…", systemImage: "pencil")
            }
            Button {
                syncs.editing = id
            } label: {
                Label("Edit…", systemImage: "slider.horizontal.3")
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
        Section {
            Button(role: .destructive) {
                syncs.removing = id
            } label: {
                Label("Remove Sync…", systemImage: "minus.circle")
            }
        }
    }
}

/// The two questions a sync's menu asks, over the whole app: the menu is
/// gone by the time a question would show.
struct SyncQuestions: ViewModifier {
    @Bindable var session: SyncsSession
    let core: any CoreClient
    @State private var name = ""
    @State private var trash: TrashSummary?

    func body(content: Content) -> some View {
        let removing = session.removing.flatMap { session.sync($0) }
        content
            .confirmationDialog(
                removing.map { String(localized: "Remove “\($0.sync.settings.name)”?") } ?? "",
                isPresented: Binding(get: { session.removing != nil }, set: { if !$0 { session.removing = nil } }),
                titleVisibility: .visible, presenting: session.removing
            ) { id in
                Button("Remove Sync", role: .destructive) { Task { await session.remove(id, emptyTrash: false) } }
                    .accessibilityIdentifier("sync.remove.confirm")
                // Not while a vault of it is skipping what it cannot read:
                // the core refuses to empty a trash through one (SPEC §10.4).
                // Nor while a folder of it is in a locked vault: emptying
                // has to open every folder, and would fail the removal.
                if let trash, trash.entries > 0, !session.isSkipping(id),
                    session.sync(id).flatMap({ session.lockedVault(of: $0) }) == nil
                {
                    Button("Remove Sync and Empty Its Trash", role: .destructive) {
                        Task { await session.remove(id, emptyTrash: true) }
                    }
                }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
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
            .task(id: session.removing) {
                trash = nil
                if let id = session.removing { trash = try? await core.syncTrashSummary(syncId: id) }
            }
            .alert(
                "Rename Sync",
                isPresented: Binding(get: { session.renaming != nil }, set: { if !$0 { session.renaming = nil } }),
                presenting: session.renaming
            ) { id in
                TextField("Name", text: $name)
                    .accessibilityIdentifier("sync.rename.field")
                Button("Rename") { Task { await session.rename(id, to: name) } }
                    .accessibilityIdentifier("sync.rename.confirm")
                Button("Cancel", role: .cancel) {}
            }
            .onChange(of: session.renaming) { _, id in
                if let id, let sync = session.sync(id) { name = sync.sync.settings.name }
            }
    }
}
