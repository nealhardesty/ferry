import FerryCore
import SwiftUI

/// The folders skipped by a file, as rows: a file in the first folder is
/// about every pair of the sync, and is one row.
enum NotSynced {
    struct Row: Identifiable, Equatable {
        var folder: SkippedFolder
        /// `nil`: the first folder's side, which counts for every pair.
        var pairId: Int64? { folder.side == .hub ? nil : folder.pairId }
        var id: String { "\(folder.locationId):\(folder.path)" }
    }

    static func rows(_ skipped: [SkippedFolder]) -> [Row] {
        var seen = Set<String>()
        return skipped.map(Row.init).filter { seen.insert($0.id).inserted }
            .sorted { $0.folder.path.localizedStandardCompare($1.folder.path) == .orderedAscending }
    }
}

/// What a sync does not sync (SPEC §6.15): the folders with a
/// `.syncignore` that skips them, what was left out by hand, and the way
/// back in for each.
struct SyncExclusionsView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let syncId: Int64

    @State private var skipped: [NotSynced.Row] = []
    @State private var exclusions: [ExclusionRecord] = []
    @State private var loaded = false
    @State private var working = false
    @State private var failure: FerryError?
    @State private var problem: Problem?

    var body: some View {
        Group {
            if let failure {
                ErrorState(title: "Could not list what is not synced", error: failure) { Task { await load() } }
            } else if !loaded {
                LoadingState()
            } else if skipped.isEmpty, exclusions.isEmpty {
                ContentUnavailableView(
                    "Everything syncs", systemImage: "checkmark.circle",
                    description: Text(
                        "To skip a folder or a file in this sync, use Don't Sync This on it in Browse."))
            } else {
                List {
                    if !skipped.isEmpty { folders }
                    if !exclusions.isEmpty { byHand }
                }
                .disabled(working)
            }
        }
        .navigationTitle("Not Synced")
        .navigationBarTitleDisplayMode(.inline)
        // Again when a run ends, which may have found or missed a file,
        // and when a sheet over this screen changed something.
        .task(id: syncs.live[syncId] == nil) { await load() }
        .onChange(of: syncs.removingCopies) { Task { await load() } }
        .problemAlert($problem)
        .accessibilityIdentifier("exclusions")
    }

    private var folders: some View {
        Section {
            ForEach(skipped) { row in
                line(
                    row.folder.path.isEmpty ? String(localized: "Everything") : row.folder.path, detail: detail(row),
                    symbol: "folder.badge.minus"
                ) {
                    act {
                        let done = try await app.core.unskipFolder(
                            syncId: syncId, pairId: row.pairId, path: row.folder.path)
                        if let above = done.stillInside {
                            problem = SkipFolder.stillInside(row.folder.path, above)
                        }
                    }
                }
                .swipeActions {
                    if let item = item(row) {
                        Button("Remove Copies…") { syncs.removingCopies = item }
                    }
                }
                .contextMenu {
                    if let item = item(row) {
                        Button("Remove Copies…", systemImage: "trash") { syncs.removingCopies = item }
                    }
                }
            }
        } header: {
            Text("Skipped folders")
        } footer: {
            Text(
                "Each has a .syncignore file in it. Delete that file, here or with any other program, and the folder is synced again: what is there is matched, the rest is copied, nothing is deleted. A file put there by another program is listed after the next run."
            )
        }
    }

    private var byHand: some View {
        Section {
            ForEach(exclusions, id: \.id) { exclusion in
                line(
                    exclusion.path, detail: detail(exclusion),
                    symbol: exclusion.isFolder ? "folder.badge.minus" : "doc.badge.ellipsis"
                ) {
                    act { try await app.core.include(exclusionId: exclusion.id) }
                }
            }
        } header: {
            if !skipped.isEmpty { Text("Remembered by Ferry") }
        } footer: {
            Text(
                "Nothing ever happens to these in the first folder. Syncing one again brings it back on the next run, as on a first run: what is there is matched, the rest is copied, nothing is deleted."
            )
        }
    }

    private func line(_ path: String, detail: String, symbol: String, again: @escaping () -> Void) -> some View {
        HStack {
            Label {
                VStack(alignment: .leading, spacing: 3) {
                    Text(verbatim: path)
                    Text(verbatim: detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: symbol)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("exclusions.row.\(path)")
            Spacer(minLength: 8)
            Button("Sync This Again", action: again)
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityIdentifier("exclusions.include")
        }
    }

    private func load() async {
        do {
            skipped = NotSynced.rows(try await app.core.skippedFolders(syncId: syncId))
            exclusions = try await app.core.exclusions(syncId: syncId)
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }

    /// The row as something whose copies can be removed. Not the whole of
    /// a side: its copies are the sync's.
    private func item(_ row: NotSynced.Row) -> SkippedItem? {
        guard !row.folder.path.isEmpty, let sync = syncs.sync(syncId) else { return nil }
        // Where the copies are: the first target the row is about.
        let target = sync.targets.first { $0.pairId == row.folder.pairId } ?? sync.targets.first
        return SkippedItem(
            locationId: target?.locationId ?? row.folder.locationId, path: row.folder.path,
            memberships: [SyncMembership(sync: sync, pairId: row.pairId, path: row.folder.path)])
    }

    private func detail(_ row: NotSynced.Row) -> String {
        let name = syncs.name(of: row.folder.locationId)
        if row.folder.isGone {
            return String(localized: "Gone from \(name), where it was skipped. Kept in the other folder.")
        }
        return row.folder.side == .hub
            ? String(localized: "Skipped by a file in \(name): not synced anywhere")
            : String(localized: "Skipped by a file in \(name): not synced there")
    }

    private func detail(_ exclusion: ExclusionRecord) -> String {
        let scope: String
        if let pair = exclusion.pairId, let sync = syncs.sync(syncId),
            let target = sync.targets.first(where: { $0.pairId == pair })
        {
            scope = String(localized: "Not synced by \(syncs.name(of: target.locationId))")
        } else {
            scope = String(localized: "Not synced anywhere")
        }
        let copies =
            exclusion.keptCopies
            ? String(localized: "copies kept, no longer updated") : String(localized: "copies removed")
        return "\(scope) · \(copies)"
    }

    private func act(_ work: @escaping () async throws -> Void) {
        working = true
        Task {
            defer { working = false }
            do {
                try await work()
                syncs.skipNotice = nil
            } catch {
                problem = Problem(FerryError.from(error))
            }
            await load()
        }
    }
}
