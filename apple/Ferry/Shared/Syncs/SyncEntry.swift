import FerryCore
import SwiftUI

/// The one-tap ways into a sync from other screens (SPEC §17.1):
///
/// | Action | On | Does |
/// |---|---|---|
/// | Mirror to ‹On My iPhone›… | a remote folder | New Sync, mirror, with the folder filled in: one question left, where to put it |
/// | Sync Now / Stop Sync | a folder a sync carries | Runs that sync, or stops it (`QuickSync`) |
/// | Sync to ‹destination› | a folder not yet synced, when where to is known | Makes the sync and starts it, in one tap |
/// | Sync This Folder… / Sync to Another Place… | any folder | New Sync, two-way, with the folder filled in |
/// | Don't Sync This | a folder inside a sync | Puts a `.syncignore` in it, at once, and says so with Undo (`SkipFolder`) |
/// | Don't Sync This | a file inside a sync | Leaves it out, asking whether to remove or keep the copies |
///
/// Browse puts them in a context menu with one line:
///
///     .contextMenu { SyncEntryMenuItems(locationId: item.locationId, path: item.path, isFolder: true) }
///
/// Nothing else is needed: the sheets are presented by `SyncsHost` at the
/// root. The functions below are for a caller that wants its own buttons.
struct SyncEntryMenuItems: View {
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    @Environment(AppModel.self) private var app
    let locationId: Int64
    let path: String
    let isFolder: Bool
    /// The row's mark, when the caller has one: a row already left out is
    /// offered Sync This Again instead of Don't Sync This (SPEC §17.1).
    var mark: ItemMark?

    private var isLeftOut: Bool { mark == .notOnThisDevice || mark == .keptNotSyncing }

    var body: some View {
        if let syncs {
            if isFolder {
                // One tap (SPEC §16.2): run the sync that carries this
                // folder, or make one to where this person syncs to.
                QuickSyncMenuItems(locationId: locationId, path: path)
                if SyncEntry.canBeSynced(locationId: locationId, syncs: syncs) {
                    Button {
                        Task {
                            await SyncEntry.start(.mirror, locationId: locationId, path: path, syncs: syncs, app: app)
                        }
                    } label: {
                        // Not "Sync to …": that is the one-tap, two-way row above.
                        Label("Mirror to \(SetupSession.ownFolderName)…", systemImage: "arrow.down.to.line")
                    }
                }
            }
            if isLeftOut {
                Button {
                    Task {
                        await SyncEntry.syncAgain(
                            locationId: locationId, path: path, isFolder: isFolder, syncs: syncs, core: app.core)
                    }
                } label: {
                    Label("Sync This Again", systemImage: "plus.circle")
                }
            } else if !SyncEntry.memberships(locationId: locationId, path: path, syncs: syncs).isEmpty {
                Button {
                    if isFolder {
                        Task {
                            await SkipFolder.start(locationId: locationId, path: path, syncs: syncs, core: app.core)
                        }
                    } else {
                        SyncEntry.dontSync(locationId: locationId, path: path, isFolder: false, syncs: syncs)
                    }
                } label: {
                    Label("Don't Sync This", systemImage: "minus.circle")
                }
            }
        }
    }
}

/// A sync that reaches a location, and the pair it reaches it by.
struct SyncMembership: Equatable, Identifiable, Sendable {
    var sync: SyncOverview
    /// The pair whose target the location is. `nil`: the location is the
    /// sync's first folder, and leaving something out applies everywhere.
    var pairId: Int64?
    /// The item's path inside the sync: the path in the location when the
    /// location is the side, shorter when the side is a folder inside it.
    var path: String
    var id: Int64 { sync.sync.id }
}

/// Something to leave out of a sync, on its way to a decision.
struct ExcludeRequest: Identifiable, Equatable, Sendable {
    let id = UUID()
    var locationId: Int64
    var path: String
    var isFolder: Bool
    var memberships: [SyncMembership]
}

@MainActor
enum SyncEntry {
    /// Keep on This Device is for remote folders.
    static func canBeSynced(locationId: Int64, syncs: SyncsSession) -> Bool {
        guard let location = syncs.location(locationId) else { return false }
        return location.kind == .remote || location.kind == .iCloud
    }

    /// The syncs an item is inside: those with a side that is its location,
    /// or a folder of its location that holds it (SPEC §6.21). The side
    /// itself is not inside the sync: only what is below it.
    static func memberships(locationId: Int64, path: String, syncs: SyncsSession) -> [SyncMembership] {
        func inside(_ side: Int64) -> String? {
            guard let location = syncs.location(side),
                let found = SyncPlaces.path(path, in: locationId, insideSide: location), !found.isEmpty
            else { return nil }
            return found
        }
        return syncs.syncs.compactMap { sync in
            for target in sync.targets {
                if let found = inside(target.locationId) {
                    return SyncMembership(sync: sync, pairId: target.pairId, path: found)
                }
            }
            return inside(sync.sync.settings.hubLocationId).map { SyncMembership(sync: sync, pairId: nil, path: $0) }
        }
    }

    /// The syncs that carry a folder: those it is a side of, or is inside a
    /// side of. For "run this folder's sync" (SPEC §22.8, Command R).
    static func syncs(carrying locationId: Int64, path: String, in session: SyncsSession) -> [SyncOverview] {
        func reaches(_ side: Int64) -> Bool {
            guard let location = session.location(side) else { return false }
            return SyncPlaces.path(path, in: locationId, insideSide: location) != nil
        }
        return session.syncs.filter { sync in
            reaches(sync.sync.settings.hubLocationId) || sync.targets.contains { reaches($0.locationId) }
        }
    }

    /// Opens New Sync with the folder as what to sync and the mode chosen:
    /// the one question left is where to put it.
    static func start(_ mode: SyncMode, locationId: Int64, path: String, syncs: SyncsSession, app: AppModel) async {
        guard let location = syncs.location(locationId) else { return }
        do {
            let hub = try await SyncPlaces.location(for: path, in: location, role: .hub, core: app.core)
            await syncs.reloadPlaces()
            syncs.newSyncStart = NewSyncStart(
                hub: hub.id, target: nil, mode: mode, name: path.isEmpty ? location.name : FileNames.name(of: path))
            // The sheet is the whole app's (`SyncsHost`): it comes up over
            // the folder the user is in, and Syncs is shown once it starts.
            syncs.showsNewSync = true
        } catch {
            syncs.problem = Problem(FerryError.from(error))
        }
    }

    /// Sync This Again (SPEC §17.1): takes back every exclusion that leaves
    /// this item out, in each sync it is inside, and for a folder deletes
    /// the `.syncignore` that skips it. Returns how many it took back. The
    /// next run brings the item over.
    @discardableResult
    static func syncAgain(
        locationId: Int64, path: String, isFolder: Bool = false, syncs: SyncsSession, core: any SyncCore
    ) async -> Int {
        var taken = 0
        do {
            for membership in memberships(locationId: locationId, path: path, syncs: syncs) {
                if isFolder {
                    let done = try await core.unskipFolder(
                        syncId: membership.sync.sync.id, pairId: membership.pairId, path: membership.path)
                    taken += Int(done.files + done.exclusions)
                    if let above = done.stillInside { syncs.problem = SkipFolder.stillInside(path, above) }
                    continue
                }
                let all = try await core.exclusions(syncId: membership.sync.sync.id)
                for exclusion in all where exclusion.path == membership.path {
                    try await core.include(exclusionId: exclusion.id)
                    taken += 1
                }
            }
            if taken > 0 {
                syncs.skipNotice = nil
                await syncs.refresh()
            }
        } catch {
            syncs.problem = Problem(FerryError.from(error))
        }
        return taken
    }

    /// Asks whether to remove or keep the copies, then leaves the item out.
    static func dontSync(locationId: Int64, path: String, isFolder: Bool, syncs: SyncsSession) {
        let found = memberships(locationId: locationId, path: path, syncs: syncs)
        guard !found.isEmpty else { return }
        syncs.excluding = ExcludeRequest(locationId: locationId, path: path, isFolder: isFolder, memberships: found)
    }
}

/// Don't Sync This (SPEC §6.15): one item, left out of one sync. Nothing
/// ever happens on the first folder; the copies elsewhere are removed or
/// kept, as chosen here, with the space removing would free.
struct DontSyncThisSheet: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let request: ExcludeRequest

    @State private var chosen: Int64?
    @State private var size: UInt64?
    @State private var working = false
    @State private var outcome: ExcludeOutcome?
    @State private var problem: Problem?

    private var membership: SyncMembership? {
        request.memberships.first { $0.id == chosen } ?? request.memberships.first
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Label {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(verbatim: FileNames.name(of: request.path)).font(.headline)
                            Text(verbatim: request.path).font(.footnote).foregroundStyle(.secondary)
                        }
                    } icon: {
                        Image(systemName: request.isFolder ? "folder" : "doc")
                    }
                    if request.memberships.count > 1 {
                        Picker("Don't Sync In", selection: Binding(get: { membership?.id }, set: { chosen = $0 })) {
                            ForEach(request.memberships) { membership in
                                Text(verbatim: membership.sync.sync.settings.name).tag(Optional(membership.id))
                            }
                        }
                    }
                } footer: {
                    if let membership {
                        let hub = syncs.name(of: membership.sync.sync.settings.hubLocationId)
                        Text(
                            "“\(membership.sync.sync.settings.name)” will stop syncing this. Nothing happens to it in \(hub), now or later."
                        )
                    }
                }

                if let outcome {
                    Section {
                        Label {
                            Text(verbatim: summary(outcome))
                        } icon: {
                            Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                        }
                        ForEach(outcome.kept, id: \.self) { path in
                            Text("Kept, because it holds changes not yet synced: \(path)")
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityIdentifier("dontsync.done")
                } else {
                    let skipping = membership.map { syncs.isSkipping($0.sync.sync.id) } ?? false
                    if skipping, let membership {
                        Section {
                            SkippingNotice(
                                syncId: membership.sync.sync.id, what: "The copies cannot be removed now.")
                        } footer: {
                            Text("Don't Sync This, keeping the copies, still works.")
                        }
                    }
                    Section {
                        Button {
                            exclude(removing: false)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Keep the Copies")
                                Text("They stay where they are and stop updating.")
                                    .font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                        .accessibilityIdentifier("dontsync.keep")
                        Button(role: .destructive) {
                            exclude(removing: true)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: removeTitle)
                                Text(
                                    "Each copy is checked against the original first. These are deleted, not moved to trash: the point is the space."
                                )
                                .font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                        .disabled(skipping)
                        .accessibilityIdentifier("dontsync.remove")
                    } header: {
                        Text("The copies already made")
                    }
                    .disabled(working)
                }
            }
            .navigationTitle("Don't Sync This")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: outcome == nil ? .cancellationAction : .confirmationAction) {
                    Button(outcome == nil ? "Cancel" : "Done") { dismiss() }
                        .accessibilityIdentifier("dontsync.close")
                }
            }
            .problemAlert($problem)
            .task {
                size = try? await app.core.measure(locationId: request.locationId, paths: [request.path]).bytes
            }
        }
        .accessibilityIdentifier("dontsync")
    }

    private var removeTitle: String {
        guard let size, size > 0 else { return String(localized: "Remove the Copies") }
        return String(localized: "Remove the Copies and Free \(SyncFormat.bytes(size))")
    }

    private func summary(_ outcome: ExcludeOutcome) -> String {
        if outcome.removed == 0 { return String(localized: "Not synced now. The copies were kept.") }
        return SyncFormat.inflected(
            "Not synced now. ^[\(outcome.removed) copy](inflect: true) removed, \(SyncFormat.bytes(outcome.freed)) freed."
        )
    }

    private func exclude(removing: Bool) {
        guard let membership else { return }
        working = true
        Task {
            defer { working = false }
            do {
                outcome = try await app.core.exclude(
                    syncId: membership.sync.sync.id, pairId: membership.pairId, path: membership.path,
                    isFolder: request.isFolder, removeCopies: removing)
                await syncs.refresh()
            } catch {
                problem = Problem(FerryError.from(error))
            }
        }
    }
}
