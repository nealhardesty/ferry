import FerryCore
import SwiftUI

/// Removing something from Ferry together with what depends on it, in
/// one step (SPEC §16.2, "Removing never dead-ends").
///
/// The core refuses to remove a location a sync or a vault uses, and a
/// connection that has locations. Through 0.4.0 the app passed that on
/// as an error, at the end of a long way round. Now the one question
/// says what goes with it and the app removes it all, dependents first.
/// Nothing on any storage is deleted by any of this: only what Ferry
/// remembers.
struct RemovalPlan: Equatable, Sendable {
    enum Subject: Equatable, Sendable {
        case location(Int64)
        case connection(Int64)
        case vault(Int64)
    }

    var subject: Subject
    var name: String
    /// In the order they are removed: syncs, vaults, locations (deepest
    /// first), then the connection.
    var syncs: [Named] = []
    var vaults: [Named] = []
    var locations: [Named] = []
    var connection: Int64?
    /// The syncs among `syncs` that are running now, and are stopped first.
    var running: [String] = []

    struct Named: Equatable, Sendable {
        var id: Int64
        var name: String
    }

    static func make(
        _ subject: Subject, locations all: [LocationRecord], vaults allVaults: [VaultRecord],
        syncs allSyncs: [SyncOverview],
        connections: [ConnectionRecord] = [], running: Set<Int64> = []
    ) -> RemovalPlan? {
        var roots: [LocationRecord] = []
        var plan: RemovalPlan
        var goingVaults: [VaultRecord] = []
        switch subject {
        case .location(let id):
            guard let location = all.first(where: { $0.id == id }) else { return nil }
            plan = RemovalPlan(subject: subject, name: location.name)
            roots = [location]
        case .connection(let id):
            guard let connection = connections.first(where: { $0.id == id }) else { return nil }
            plan = RemovalPlan(subject: subject, name: connection.name, connection: id)
            roots = all.filter { $0.connectionId == id && $0.parentLocationId == nil }
        case .vault(let id):
            guard let vault = allVaults.first(where: { $0.id == id }) else { return nil }
            plan = RemovalPlan(subject: subject, name: vault.name)
            goingVaults = [vault]
        }
        // Everything reached from the roots: a sync's folders inside a
        // location, the vaults kept on any of them, and those vaults'
        // insides with their own sync folders.
        var going: [LocationRecord] = []
        var queue = roots + goingVaults.compactMap { vault in all.first { $0.id == vault.locationId } }
        var insides = Set(queue.filter { $0.kind == .vault }.map(\.id))
        while let next = queue.first {
            queue.removeFirst()
            guard !going.contains(where: { $0.id == next.id }) else { continue }
            going.append(next)
            queue += all.filter { $0.parentLocationId == next.id }
            for vault in allVaults where vault.storageLocationId == next.id {
                if !goingVaults.contains(where: { $0.id == vault.id }) { goingVaults.append(vault) }
                if let inside = all.first(where: { $0.id == vault.locationId }) {
                    insides.insert(inside.id)
                    queue.append(inside)
                }
            }
        }
        let ids = Set(going.map(\.id))
        let used = allSyncs.filter { sync in
            ids.contains(sync.sync.settings.hubLocationId) || sync.targets.contains { ids.contains($0.locationId) }
        }
        plan.syncs = used.map { Named(id: $0.sync.id, name: $0.sync.settings.name) }
        plan.running = used.filter { $0.running || running.contains($0.sync.id) }.map(\.sync.settings.name)
        if case .vault = subject {
            plan.vaults = []
        } else {
            plan.vaults = goingVaults.map { Named(id: $0.id, name: $0.name) }
        }
        // A vault's inside goes with its vault; the rest are removed
        // deepest first.
        // A sync's hidden folders are not removed by name either: the
        // core refuses that, and takes them itself with their parent
        // once no sync uses them.
        plan.locations = going.reversed().filter { !insides.contains($0.id) && !$0.hidden }.map {
            Named(id: $0.id, name: $0.name)
        }
        return plan
    }

    private var isLocation: Bool { if case .location = subject { true } else { false } }

    /// The locations a person would count: not the subject, not a sync's
    /// hidden folders.
    func otherLocations(visible: Set<Int64>) -> [Named] {
        locations.filter { visible.contains($0.id) && subject != .location($0.id) }
    }

    /// The button that does it: "Remove Location and 2 Syncs".
    var action: String {
        let what: String =
            switch subject {
            case .location: String(localized: "Remove Location")
            case .connection: String(localized: "Remove Connection")
            case .vault: String(localized: "Remove Vault")
            }
        var parts: [String] = []
        if !syncs.isEmpty { parts.append(SyncFormat.inflected("^[\(syncs.count) Sync](inflect: true)")) }
        if !vaults.isEmpty { parts.append(SyncFormat.inflected("^[\(vaults.count) Vault](inflect: true)")) }
        guard !parts.isEmpty else { return what }
        return String(localized: "\(what) and \(parts.formatted(.list(type: .and)))")
    }

    /// What the one question says.
    func message(visible: Set<Int64> = []) -> String {
        var lines: [String] = []
        let others = otherLocations(visible: visible)
        if !others.isEmpty {
            lines.append(
                SyncFormat.inflected("^[\(others.count) location](inflect: true)") + " "
                    + String(localized: "on it will be removed from Ferry too: \(Self.list(others)).")
            )
        }
        if !syncs.isEmpty {
            lines.append(
                syncs.count == 1
                    ? String(localized: "The sync “\(syncs[0].name)” uses it and will be removed too.")
                    : String(localized: "\(syncs.count) syncs use it: \(Self.list(syncs)). They will be removed too."))
        }
        if !running.isEmpty {
            lines.append(
                String(
                    localized:
                        "\(running.map { "“\($0)”" }.formatted(.list(type: .and))) is syncing now and will be stopped first."
                ))
        }
        for vault in vaults {
            lines.append(
                String(localized: "The vault “\(vault.name)” will be removed from Ferry; its encrypted files stay."))
        }
        switch subject {
        case .vault:
            lines.append(
                String(
                    localized:
                        "The vault leaves Ferry. Its encrypted files stay where they are, and it can be added again with its password."
                ))
        default:
            lines.append(
                String(
                    localized:
                        "These only leave Ferry. No file is deleted or changed anywhere\(syncs.isEmpty ? "" : ", in any folder")."
                ))
            if !syncs.isEmpty {
                lines.append(String(localized: "What these syncs moved to their trash stays where it is."))
            }
            if connection != nil {
                lines.append(String(localized: "The connection's saved password is deleted from this device."))
            }
        }
        return lines.joined(separator: "\n")
    }

    private static func list(_ items: [Named]) -> String {
        let shown = items.prefix(4).map(\.name)
        let more = items.count - shown.count
        return (shown + (more > 0 ? [String(localized: "\(more) more")] : [])).formatted(.list(type: .and))
    }

    /// A removal that stopped part of the way: what went, what did not.
    struct Stopped: Error {
        var removed: [String]
        var left: [String]
        var cause: FerryError

        var text: String {
            var lines: [String] = []
            if !removed.isEmpty {
                lines.append(String(localized: "Removed from Ferry: \(removed.formatted(.list(type: .and)))."))
            }
            lines.append(String(localized: "Not removed: \(left.formatted(.list(type: .and)))."))
            lines.append(String(localized: "No file was deleted or changed."))
            return lines.joined(separator: "\n")
        }
    }

    private typealias Step = (name: String, run: @MainActor @Sendable () async throws -> Void)

    /// The steps, in order, each with what a person would call it.
    private func steps(core: any CoreClient) -> [Step] {
        var steps: [Step] = []
        for sync in syncs {
            steps.append(
                (
                    String(localized: "the sync “\(sync.name)”"),
                    {
                        if let handle = await core.runningSyncs().first(where: {
                            $0.syncId() == sync.id && !$0.isFinished()
                        }) {
                            handle.cancel()
                            _ = try? await handle.wait()
                        }
                        try await core.removeSync(id: sync.id, emptyTrash: false)
                    }
                ))
        }
        var going = vaults
        if case .vault(let id) = subject { going.append(Named(id: id, name: name)) }
        for vault in going {
            steps.append((String(localized: "the vault “\(vault.name)”"), { try await core.removeVault(id: vault.id) }))
        }
        for location in locations {
            steps.append(
                (
                    String(localized: "the location “\(location.name)”"),
                    {
                        guard try await core.locations().contains(where: { $0.id == location.id }) else { return }
                        try await core.removeLocation(id: location.id)
                    }
                ))
        }
        if let connection {
            let name = name
            steps.append(
                (String(localized: "the connection “\(name)”"), { try await core.removeConnection(id: connection) }))
        }
        return steps
    }

    /// Does it, dependents first. A running sync is stopped and waited
    /// for. A sync's trash is kept (`emptyTrash: false`): removing a
    /// location is not a reason to delete anything. If a step fails it
    /// stops and throws `Stopped`, which says what went and what did not.
    @MainActor
    func carryOut(core: any CoreClient, syncsSession: SyncsSession?) async throws {
        let steps = steps(core: core)
        var removed: [String] = []
        for (index, step) in steps.enumerated() {
            do {
                try await step.run()
                removed.append(step.name)
            } catch {
                await syncsSession?.reloadPlaces()
                await syncsSession?.refresh()
                throw Stopped(removed: removed, left: steps[index...].map(\.name), cause: FerryError.from(error))
            }
        }
        await syncsSession?.reloadPlaces()
        await syncsSession?.refresh()
    }
}

/// Remove, wherever the thing is: a button, its one question, and the
/// doing of it. `done` runs after it is gone.
struct RemoveFromFerryButton: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    let subject: RemovalPlan.Subject
    var title: LocalizedStringResource = "Remove from Ferry…"
    /// Set from a menu, whose own buttons cannot ask anything: the menu
    /// is gone by the time the question would show.
    var trigger: Binding<Bool> = .constant(false)
    var done: () -> Void = {}

    @State private var plan: RemovalPlan?
    @State private var visible: Set<Int64> = []
    @State private var problem: Problem?
    @State private var stopped: RemovalPlan.Stopped?

    var body: some View {
        Button(role: .destructive) {
            Task { await prepare() }
        } label: {
            Label(title, systemImage: "minus.circle")
        }
        .accessibilityIdentifier("remove.\(identifier)")
        .onChange(of: trigger.wrappedValue) { _, asked in
            guard asked else { return }
            trigger.wrappedValue = false
            Task { await prepare() }
        }
        .confirmationDialog(
            plan.map { String(localized: "Remove \($0.name)?") } ?? "",
            isPresented: Binding(get: { plan != nil }, set: { if !$0 { plan = nil } }), titleVisibility: .visible,
            presenting: plan
        ) { plan in
            Button(plan.action, role: .destructive) {
                Task { await remove(plan) }
            }
            .accessibilityIdentifier("remove.confirm")
            Button("Cancel", role: .cancel) {}
        } message: { plan in
            Text(verbatim: message(plan))
        }
        .problemAlert($problem)
        .alert(
            "Not everything was removed",
            isPresented: Binding(get: { stopped != nil }, set: { if !$0 { stopped = nil } }), presenting: stopped
        ) { _ in
            Button("Try Again") { Task { await prepare(retrying: true) } }
                .accessibilityIdentifier("remove.retry")
            Button("Cancel", role: .cancel) {}
        } message: { stopped in
            Text(verbatim: stopped.text + "\n" + String(localized: Problem(stopped.cause).headline))
        }
    }

    private var identifier: String {
        switch subject {
        case .location: "location"
        case .connection: "connection"
        case .vault: "vault"
        }
    }

    private func message(_ plan: RemovalPlan) -> String {
        if case .location(let id) = plan.subject, id == setup?.ownFolderId {
            return String(
                localized:
                    "This is Ferry's folder on this device: the one folder here Ferry can sync with the app closed, and the one the Files app shows under Ferry. Add Location brings it back."
            ) + "\n" + plan.message(visible: visible)
        }
        return plan.message(visible: visible)
    }

    private func prepare(retrying: Bool = false) async {
        guard let setup else { return }
        defer {
            // Asked once already: a retry carries on with what is left.
            if retrying, let plan {
                self.plan = nil
                Task { await remove(plan) }
            }
        }
        do {
            let core = setup.core
            let locations = try await core.locations()
            visible = Set(locations.filter { !$0.hidden }.map(\.id))
            let running = Set(await core.runningSyncs().filter { !$0.isFinished() }.map { $0.syncId() })
            plan = RemovalPlan.make(
                subject, locations: locations, vaults: try await core.vaults().map(\.vault),
                syncs: try await core.syncs(), connections: try await core.connections(), running: running)
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    private func remove(_ plan: RemovalPlan) async {
        guard let setup else { return }
        do {
            // The last step for a location goes through the session, which
            // also lets go of a picked folder and remembers Ferry's own.
            if case .location(let id) = plan.subject {
                var before = plan
                before.locations.removeAll { $0.id == id }
                try await before.carryOut(core: setup.core, syncsSession: nil)
                do {
                    try await setup.removeLocation(id)
                } catch {
                    throw RemovalPlan.Stopped(
                        removed: (before.syncs + before.vaults + before.locations).map { "“\($0.name)”" },
                        left: [String(localized: "the location “\(plan.name)”")], cause: FerryError.from(error))
                }
                await syncs?.reloadPlaces()
                await syncs?.refresh()
            } else {
                try await plan.carryOut(core: setup.core, syncsSession: syncs)
                await setup.refresh()
            }
            done()
        } catch let halted as RemovalPlan.Stopped {
            stopped = halted
            await setup.refresh()
            await syncs?.reloadPlaces()
            await syncs?.refresh()
        } catch {
            problem = Problem(FerryError.from(error))
            await setup.refresh()
            await syncs?.refresh()
        }
    }
}

/// A location's own actions on its row, wherever the row is: a long
/// press and a swipe. The questions are asked from the row, not from the
/// menu, which is gone by then.
private struct LocationRowActions: ViewModifier {
    @Environment(AppModel.self) private var app
    let location: LocationRecord
    let vaultId: Int64?
    var extra: AnyView?
    @State private var removes = false
    @State private var moves = false
    @State private var direction: FolderVisibility.Direction?

    private var subject: RemovalPlan.Subject { vaultId.map { .vault($0) } ?? .location(location.id) }

    func body(content: Content) -> some View {
        content
            .background {
                Group {
                    RemoveFromFerryButton(subject: subject, trigger: $removes)
                    FolderVisibilityButton(location: location, trigger: $moves)
                }
                .frame(width: 1, height: 1)
                .opacity(0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            }
            .contextMenu {
                if let connectionId = location.connectionId {
                    SignInButton(connectionId: connectionId, inMenu: true)
                }
                ShowInFilesButton(location: location)
                if let direction {
                    Button {
                        moves = true
                    } label: {
                        Label(
                            direction == .show
                                ? "Show in Files (Move to \(SetupSession.ownFolderName))" : "Hide from Other Apps",
                            systemImage: direction == .show ? "eye" : "eye.slash")
                    }
                    .accessibilityIdentifier(direction == .show ? "visibility.show" : "visibility.hide")
                }
                if let extra { extra }
                // A repository inside another place is removed among its
                // own settings: the core refuses it here.
                if !location.hidden {
                    Divider()
                    Button(role: .destructive) {
                        removes = true
                    } label: {
                        Label(
                            vaultId == nil ? "Remove Location…" : "Remove Vault from Ferry…",
                            systemImage: "minus.circle")
                    }
                    .accessibilityIdentifier("location.menu.remove")
                }
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                if !location.hidden {
                    Button(role: .destructive) {
                        removes = true
                    } label: {
                        Label("Remove", systemImage: "minus.circle")
                    }
                    .accessibilityIdentifier("location.swipe.remove")
                }
            }
            .task(id: location.path) {
                guard let folders = try? await app.core.folders() else { return }
                direction = FolderVisibility.direction(
                    for: location, documents: folders.documentsDir, support: folders.supportDir)
            }
    }
}

extension View {
    /// The long-press menu and swipe of a location's row.
    func locationActions(_ location: LocationRecord, vaultId: Int64? = nil, extra: AnyView? = nil) -> some View {
        modifier(LocationRowActions(location: location, vaultId: vaultId, extra: extra))
    }
}

/// The long-press menu and swipe of a connection's row: Sign In when it
/// needs it, and Remove, which asks its one question.
private struct ConnectionRowActions: ViewModifier {
    let connection: ConnectionRecord
    @State private var removes = false

    func body(content: Content) -> some View {
        content
            .background {
                RemoveFromFerryButton(subject: .connection(connection.id), trigger: $removes)
                    .frame(width: 1, height: 1)
                    .opacity(0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .contextMenu {
                SignInButton(connectionId: connection.id, inMenu: true)
                Button(role: .destructive) {
                    removes = true
                } label: {
                    Label("Remove Connection…", systemImage: "minus.circle")
                }
                .accessibilityIdentifier("connection.menu.remove")
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button(role: .destructive) {
                    removes = true
                } label: {
                    Label("Remove", systemImage: "minus.circle")
                }
                .accessibilityIdentifier("connection.swipe.remove")
            }
    }
}

/// The long-press menu of a vault's row in Settings: Remove, which asks
/// its one question. Lock and Unlock are the row's swipe.
private struct VaultRowActions: ViewModifier {
    let vaultId: Int64
    @State private var removes = false

    func body(content: Content) -> some View {
        content
            .background {
                RemoveFromFerryButton(subject: .vault(vaultId), trigger: $removes)
                    .frame(width: 1, height: 1)
                    .opacity(0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .contextMenu {
                Button(role: .destructive) {
                    removes = true
                } label: {
                    Label("Remove Vault from Ferry…", systemImage: "minus.circle")
                }
                .accessibilityIdentifier("vault.menu.remove")
            }
    }
}

extension View {
    func connectionActions(_ connection: ConnectionRecord) -> some View {
        modifier(ConnectionRowActions(connection: connection))
    }

    func vaultActions(_ vaultId: Int64) -> some View {
        modifier(VaultRowActions(vaultId: vaultId))
    }
}

/// Remove in a screen's toolbar, so that it is never at the foot of a
/// scroll: a "More" menu whose one row asks the question.
private struct RemoveInToolbar: ViewModifier {
    let subject: RemovalPlan.Subject
    let title: LocalizedStringResource
    let done: () -> Void
    @State private var removes = false

    func body(content: Content) -> some View {
        content
            .background {
                RemoveFromFerryButton(subject: subject, trigger: $removes, done: done)
                    .frame(width: 1, height: 1)
                    .opacity(0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button(role: .destructive) {
                            removes = true
                        } label: {
                            Label(title, systemImage: "minus.circle")
                        }
                        .accessibilityIdentifier("toolbar.remove")
                    } label: {
                        Label("More", systemImage: "ellipsis.circle")
                    }
                    .accessibilityIdentifier("toolbar.more")
                }
            }
    }
}

extension View {
    func removeInToolbar(_ subject: RemovalPlan.Subject, title: LocalizedStringResource, done: @escaping () -> Void)
        -> some View
    {
        modifier(RemoveInToolbar(subject: subject, title: title, done: done))
    }
}
