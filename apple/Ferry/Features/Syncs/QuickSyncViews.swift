import FerryCore
import SwiftUI

extension SyncsSession {
    /// What one-tap sync goes by, as things stand.
    var quickScene: QuickSync.Scene {
        var locked: [Int64: String] = [:]
        for vault in vaults where !vault.unlocked {
            if let inside = vault.vault.locationId { locked[inside] = vault.vault.name }
        }
        return QuickSync.Scene(
            syncs: syncs, locations: locations, running: Set(live.keys), locked: locked,
            destination: QuickSyncStore.shared.resolved(among: locations), shareTops: shareTops)
    }

    /// One tap: makes a two-way sync of a folder with a folder of its name
    /// at the destination, starts it, and says so. Nothing is asked unless
    /// the first run must ask (SPEC §6.10): then its question is shown.
    func quickSync(locationId: Int64, path: String, to destination: QuickSync.Destination, app: AppModel) async {
        guard let location = self.location(locationId), let place = self.location(destination.locationId) else {
            return
        }
        do {
            let name = QuickSync.folderName(path: path, location: location)
            let folder = destination.folder.isEmpty ? name : destination.folder + "/" + name
            let hub = try await SyncPlaces.location(for: path, in: location, role: .hub, core: app.core)
            let target = try await SyncPlaces.location(for: folder, in: place, role: .target, core: app.core)
            let model = SyncFormModel(
                core: app.core, start: NewSyncStart(hub: hub.id, target: target.id, mode: .twoWay, name: name))
            await model.check()
            guard let made = await model.save() else {
                problem = model.overlap ?? model.problem ?? Problem("The sync could not be made.")
                return
            }
            QuickSyncStore.shared.last = destination
            await reloadPlaces()
            await refresh()
            let text = String(
                localized:
                    "Syncing \(name) to \(QuickSync.label(of: destination, place: place))\(SyncPlaces.separator)\(name)"
            )
            show(QuickSyncNotice(syncId: made.sync.id, text: text))
            runFromAMenu(made.sync.id)
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    /// Runs a sync from where the person is, without leaving it. Only a
    /// run that stops to ask takes them to its question.
    func runFromAMenu(_ syncId: Int64) {
        // The pane it was asked for in, whichever is in use by the end.
        let pane = deck.inUse
        Task {
            guard let outcome = await run(syncId), outcome.needsApproval else { return }
            if quickNotice?.syncId == syncId { quickNotice = nil }
            pane.showSyncs([.detail(syncId), .preview(syncId)])
        }
    }

    /// Takes back a sync one tap just made: stops it and removes it. What
    /// it had already copied stays where it is, and the notice says so.
    func cancelQuickSync(_ syncId: Int64, core: any SyncCore) async {
        cancel(syncId)
        // A run that is stopping holds its sync for a moment.
        for _ in 0..<40 where canCancel(syncId) { try? await Task.sleep(for: .milliseconds(50)) }
        do {
            try await core.removeSync(id: syncId, emptyTrash: false)
            await refresh()
            show(
                QuickSyncNotice(
                    syncId: nil,
                    text: String(localized: "Sync removed. Anything already copied stays where it is.")))
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    /// Shows a notice, and takes it away again after a while unless
    /// another has taken its place.
    /// Says that something worked, quietly, at the foot of the screen:
    /// success is never a question to answer (SPEC §22.4).
    func say(_ text: String) {
        show(QuickSyncNotice(syncId: nil, text: text))
    }

    private func show(_ notice: QuickSyncNotice) {
        quickNotice = notice
        Task {
            try? await Task.sleep(for: .seconds(notice.syncId == nil ? 5 : 8))
            if quickNotice?.id == notice.id { quickNotice = nil }
        }
    }
}

/// The one-tap rows of a folder's menu (SPEC §16.2; `QuickSync` has the
/// table of what is offered when).
struct QuickSyncMenuItems: View {
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var app
    let locationId: Int64
    let path: String

    var body: some View {
        if let syncs {
            switch QuickSync.offer(locationId: locationId, path: path, in: syncs.quickScene) {
            case .syncNow(let syncId, let name, let partOf):
                // What is offered is done: a sync that is off is turned on
                // first, one behind a locked vault asks for the vault.
                let start = syncs.sync(syncId).map { syncs.start(of: $0) } ?? .syncNow
                Button {
                    if start == .syncNow {
                        syncs.runFromAMenu(syncId)
                    } else {
                        syncs.perform(start, on: syncId, setup: setup, app: app)
                    }
                } label: {
                    Label(start.title, systemImage: "arrow.triangle.2.circlepath")
                    Text(verbatim: standing(syncId, name: name, partOf: partOf, in: syncs))
                }
                .accessibilityIdentifier("quicksync.now")
                // A folder can be in more than one sync.
                if !partOf { choose("Sync to Another Folder…", syncs) }
            case .stop(let syncId, let name):
                Button {
                    syncs.cancel(syncId)
                } label: {
                    Label("Stop", systemImage: "stop.circle")
                    Text(syncs.canCancel(syncId) ? "“\(name)” is syncing" : "“\(name)” is starting")
                }
                .disabled(!syncs.canCancel(syncId))
                .accessibilityIdentifier("quicksync.stop")
            case .syncTo(let destination, _, let label):
                Button {
                    Task { await syncs.quickSync(locationId: locationId, path: path, to: destination, app: app) }
                } label: {
                    Label("Sync to \(label)", systemImage: "arrow.triangle.2.circlepath")
                }
                .accessibilityIdentifier("quicksync.to")
                choose("Sync to Another Folder…", syncs)
            case .choose:
                choose("Sync This Folder…", syncs)
            case .refused(.lockedVault(let name)):
                // Offered, so done: unlocks, then does what this folder's
                // menu would have offered with the vault open.
                Button {
                    unlockAndCarryOn(syncs)
                } label: {
                    Label("Unlock “\(name)” and Sync", systemImage: "lock.open")
                }
                .accessibilityIdentifier("quicksync.unlock")
            case .refused(let refusal):
                Button {
                } label: {
                    Label {
                        Text(verbatim: refusal.words)
                    } icon: {
                        Image(systemName: "nosign")
                    }
                }
                .disabled(true)
                .accessibilityIdentifier("quicksync.refused")
            }
        }
    }

    private func unlockAndCarryOn(_ syncs: SyncsSession) {
        guard let setup, let vault = syncs.vaults.first(where: { $0.vault.locationId == locationId && !$0.unlocked })
        else { return }
        setup.unlock(vault.vault.id) {
            await syncs.refresh()
            switch QuickSync.offer(locationId: locationId, path: path, in: syncs.quickScene) {
            case .syncNow(let syncId, _, _): syncs.runFromAMenu(syncId)
            case .syncTo(let destination, _, _):
                await syncs.quickSync(locationId: locationId, path: path, to: destination, app: app)
            case .choose:
                await SyncEntry.start(.twoWay, locationId: locationId, path: path, syncs: syncs, app: app)
            case .stop, .refused: break
            }
        }
    }

    /// New Sync with this side filled in: one tap on the other side and
    /// Start are all that is left.
    private func choose(_ title: LocalizedStringKey, _ syncs: SyncsSession) -> some View {
        Button {
            Task { await SyncEntry.start(.twoWay, locationId: locationId, path: path, syncs: syncs, app: app) }
        } label: {
            Label(title, systemImage: "arrow.triangle.2.circlepath.circle")
        }
        .accessibilityIdentifier("quicksync.choose")
    }

    private func standing(_ syncId: Int64, name: String, partOf: Bool, in syncs: SyncsSession) -> String {
        guard let sync = syncs.sync(syncId) else { return name }
        let status = syncs.status(of: sync)
        var words = String(localized: status.title)
        if status == .needsApproval {
            words = String(localized: "Needs approval")
        } else if let ended = sync.lastRun?.endedMs, status != .notRunYet {
            words = String(localized: "\(words) · \(SyncFormat.ago(ended))")
        }
        return partOf ? String(localized: "Part of “\(name)” · \(words)") : words
    }
}

/// What one tap did, at the foot of the screen: where the folder is
/// going, Options, and Cancel while the notice is up.
struct QuickSyncBanner: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if let notice = syncs.quickNotice {
                HStack(spacing: 12) {
                    Image(systemName: notice.syncId == nil ? "checkmark.circle" : "arrow.triangle.2.circlepath")
                        .foregroundStyle(.tint)
                        .accessibilityHidden(true)
                    Text(verbatim: notice.text)
                        .font(.subheadline)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("quicksync.notice")
                    Spacer(minLength: 4)
                    if let syncId = notice.syncId {
                        Button("Options") {
                            syncs.quickNotice = nil
                            syncs.editing = syncId
                        }
                        .accessibilityIdentifier("quicksync.options")
                        Button("Cancel", role: .destructive) {
                            Task { await syncs.cancelQuickSync(syncId, core: app.core) }
                        }
                        .accessibilityIdentifier("quicksync.cancel")
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(.regularMaterial, in: .rect(cornerRadius: 16))
                .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(.separator))
                .padding(.horizontal, 12)
                .padding(.bottom, 64)
                .frame(maxWidth: 560)
                .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("quicksync.banner")
            }
        }
        .animation(.default, value: syncs.quickNotice)
        .onChange(of: syncs.quickNotice) { _, notice in
            if let notice { AccessibilityNotification.Announcement(notice.text).post() }
        }
    }
}

/// Settings › One-Tap Sync: where "Sync to …" in a folder's menu sends
/// a folder (SPEC §16.2).
struct QuickSyncSettingsView: View {
    @Environment(SetupSession.self) private var setup
    @State private var store = QuickSyncStore.shared

    private var places: [LocationRecord] {
        // Not a server's list of shares: a new folder cannot be made there.
        let shareTops = ShareLevel.tops(among: setup.storageLocations, connections: setup.connections)
        return setup.storageLocations.filter {
            !$0.hidden && $0.kind != .vault && PlaceWhere.of($0) != .hidden && !shareTops.contains($0.id)
        }
    }

    var body: some View {
        Form {
            Section {
                choice(nil, title: Text("Where I Last Synced To"), detail: lastWords)
                ForEach(places, id: \.id) { place in
                    choice(
                        QuickSync.Destination(locationId: place.id, folder: ""), title: Text(verbatim: place.name),
                        detail: nil)
                }
            } header: {
                Text("Where “Sync to …” Goes")
            } footer: {
                Text(
                    "In a folder's menu, “Sync to …” makes a sync in one tap: the folder here, and a folder of the same name there, kept the same both ways. A folder on a server always comes to \(SetupSession.ownFolderName). If a folder of that name is already there and the two are different, Ferry asks before it changes anything."
                )
            }
        }
        .navigationTitle("One-Tap Sync")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("settings.quicksync.screen")
    }

    private var lastWords: String {
        guard let last = store.last, let place = setup.storageLocations.first(where: { $0.id == last.locationId })
        else { return String(localized: "Nowhere yet: the first sync you make sets it") }
        return QuickSync.label(of: last, place: place)
    }

    private func choice(_ destination: QuickSync.Destination?, title: Text, detail: String?) -> some View {
        Button {
            store.chosen = destination
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    title.foregroundStyle(.primary)
                    if let detail { Text(verbatim: detail).font(.footnote).foregroundStyle(.secondary) }
                }
                Spacer()
                if store.chosen == destination {
                    Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityLabel("Chosen")
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(store.chosen == destination ? .isSelected : [])
        .accessibilityIdentifier("settings.quicksync.\(destination.map { String($0.locationId) } ?? "last")")
    }
}
