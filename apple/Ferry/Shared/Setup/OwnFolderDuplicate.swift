import FerryCore
import Foundation
import SwiftUI

/// A location that is Ferry's own folder a second time (SPEC §19.6).
///
/// Through 0.4.0, Add Location › A Folder on This Device › On My iPhone ›
/// Ferry made a *picked folder* of Ferry's own `Documents`: called
/// "Documents", and synced only while Ferry is open, though the storage
/// is Ferry's and could be synced at any time. It is the same folder as
/// the built-in location, at `below`.
struct OwnFolderDuplicate: Equatable, Sendable {
    var location: LocationRecord
    /// Where it is inside Ferry's own folder: "" for all of it.
    var below: String

    static func find(in locations: [LocationRecord], documents: String?, own: Int64?) -> [OwnFolderDuplicate] {
        guard let documents else { return [] }
        return locations.compactMap { location in
            guard location.kind == .device, location.hasBookmark, !location.hidden, location.id != own,
                let below = PickedFolderName.below(location.path, in: documents)
            else { return nil }
            return OwnFolderDuplicate(location: location, below: below)
        }
    }

    /// One sync, as it would be with the duplicate replaced.
    struct Repoint: Equatable, Sendable {
        var syncId: Int64
        var draft: SyncDraft
    }

    /// What "Use On My iPhone Instead" changes: every sync with the
    /// duplicate as a side gets `replacement` there, and nothing else
    /// about it changes. `nil` when it cannot be done as it stands: a
    /// sync would have the same folder on both sides.
    ///
    /// The core keeps what it knows of a pair by its two locations, so a
    /// repointed sync's next run is a first run. Its two folders hold the
    /// same files as before, so that run matches everything, copies
    /// nothing and deletes nothing (SPEC §6.10); if they have drifted
    /// apart, the first-run rule asks.
    static func repoint(_ syncs: [SyncOverview], from duplicate: Int64, to replacement: Int64) -> [Repoint]? {
        var changes: [Repoint] = []
        for sync in syncs {
            let settings = sync.sync.settings
            let targets = sync.targets.map(\.locationId)
            guard settings.hubLocationId == duplicate || targets.contains(duplicate) else { continue }
            let hub = settings.hubLocationId == duplicate ? replacement : settings.hubLocationId
            let sides = targets.map { $0 == duplicate ? replacement : $0 }
            guard !sides.contains(hub), Set(sides).count == sides.count else { return nil }
            changes.append(Repoint(syncId: sync.sync.id, draft: settings.with(hub: hub, targets: sides)))
        }
        return changes
    }
}

extension SyncDraft {
    /// The same sync between other folders.
    func with(hub: Int64, targets: [Int64]) -> SyncDraft {
        SyncDraft(
            name: name, hubLocationId: hub, targetLocationIds: targets, mode: mode, conflictRule: conflictRule,
            triggers: triggers, conditions: conditions, filterText: filterText, includeGit: includeGit,
            maxFileSize: maxFileSize, oldestModifiedMs: oldestModifiedMs, mobileMaxSize: mobileMaxSize,
            guardPercent: guardPercent, trashDays: trashDays, useTrash: useTrash, enabled: enabled,
            reviewFirstRun: reviewFirstRun)
    }
}

/// The note on a duplicate of Ferry's own folder, with the way out of it.
struct OwnFolderDuplicateNote: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    let locationId: Int64
    @State private var working = false
    @State private var problem: Problem?
    @State private var done = false

    var body: some View {
        if let setup, let duplicate = setup.ownFolderDuplicates.first(where: { $0.location.id == locationId }) {
            VStack(alignment: .leading, spacing: 8) {
                Label {
                    Text(
                        "“\(duplicate.location.name)” is Ferry's folder on this device, added a second time as a folder from Files. As a folder from Files it syncs only while Ferry is open."
                    )
                    .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                }
                .font(.footnote)
                Text(
                    "“\(SetupSession.ownLocationName)” is the same folder and syncs with Ferry closed. Switching moves this location's syncs to it and removes “\(duplicate.location.name)” from Ferry. No file is moved or changed; each sync then checks its two folders once more, and asks only if they are different."
                )
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                if let problem { ProblemRow(problem: problem) }
                Button {
                    Task { await use(duplicate, setup: setup) }
                } label: {
                    if working { ProgressView() } else { Text("Use \(SetupSession.ownLocationName) Instead") }
                }
                .buttonStyle(.bordered)
                .disabled(working)
                .accessibilityIdentifier("ownduplicate.use")
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("ownduplicate")
        }
    }

    private func use(_ duplicate: OwnFolderDuplicate, setup: SetupSession) async {
        working = true
        defer { working = false }
        do {
            let own = try await setup.addOwnFolder()
            let replacement = try await SyncPlaces.location(
                for: duplicate.below, in: own, role: .hub, core: setup.core)
            let all = try await setup.core.syncs()
            guard let changes = OwnFolderDuplicate.repoint(all, from: duplicate.location.id, to: replacement.id)
            else {
                problem = Problem(
                    "A sync would join a folder to itself.",
                    advice:
                        "One of this location's syncs already uses the same folder of Ferry's. Remove that sync first.")
                return
            }
            for change in changes {
                _ = try await setup.core.updateSync(id: change.syncId, draft: change.draft)
            }
            try await setup.removeLocation(duplicate.location.id)
            await syncs?.reloadPlaces()
            await syncs?.refresh()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}
