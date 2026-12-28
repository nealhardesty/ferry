import FerryCore
import Observation
import SwiftUI

/// A sync's trash (SPEC §6.8): what its runs removed or replaced, place by
/// place, with sizes and when each is deleted for good.
@MainActor
@Observable
final class SyncTrashModel {
    struct Group: Identifiable, Equatable {
        var target: SyncTarget
        var entries: [TrashRecord]
        var id: Int64 { target.pairId }
    }

    let core: any CoreClient
    let syncId: Int64

    private(set) var groups: [Group] = []
    private(set) var summary = TrashSummary(entries: 0, bytes: 0)
    private(set) var loaded = false
    private(set) var failure: FerryError?
    private(set) var working = false
    /// Said once after something was done: "Put back", "Emptied".
    var notice: String?
    var problem: Problem?

    init(core: any CoreClient, syncId: Int64) {
        self.core = core
        self.syncId = syncId
    }

    var isEmpty: Bool { groups.allSatisfy(\.entries.isEmpty) }

    /// The entries a run put in the trash on one day, in one place.
    struct Day: Identifiable, Equatable {
        var pairId: Int64
        /// The start of the day, local time.
        var day: Date
        var entries: [TrashRecord]
        var id: String { "\(pairId)-\(day.timeIntervalSince1970)" }
        var bytes: UInt64 { entries.reduce(0) { $0 + ($1.size ?? 0) } }
    }

    /// A place's trash by the day each file went in, newest first: the
    /// trash is kept by the date of the run (SPEC §6.8), and "what did
    /// Tuesday's run remove?" is the question it is opened with.
    static func days(of group: Group, calendar: Calendar = .current) -> [Day] {
        days(pairId: group.target.pairId, entries: group.entries, calendar: calendar)
    }

    static func days(pairId: Int64, entries: [TrashRecord], calendar: Calendar = .current) -> [Day] {
        let byDay = Dictionary(grouping: entries) { entry in
            calendar.startOfDay(for: SyncFormat.date(entry.trashedMs))
        }
        return byDay.keys.sorted(by: >).map { day in
            Day(
                pairId: pairId, day: day,
                entries: (byDay[day] ?? []).sorted { ($0.trashedMs, $0.originalPath) > ($1.trashedMs, $1.originalPath) }
            )
        }
    }

    /// Puts back everything one day's runs removed from one place, one at
    /// a time. What cannot go back (something is in its way) is counted
    /// and stays in the trash.
    func restore(_ day: Day) async {
        working = true
        defer { working = false }
        var back = 0
        var stayed = 0
        for entry in day.entries {
            do {
                try await core.restoreTrash(pairId: entry.pairId, trashId: entry.id)
                back += 1
            } catch {
                stayed += 1
            }
        }
        if stayed == 0 {
            notice = SyncFormat.inflected("^[\(back) item](inflect: true) put back where they were.")
        } else {
            notice = SyncFormat.inflected(
                "^[\(back) item](inflect: true) put back. \(stayed) stayed in the trash: something is already where each was."
            )
        }
        await load()
    }

    func load() async {
        do {
            let sync = try await core.sync(id: syncId)
            var found: [Group] = []
            for target in sync.targets {
                var entries: [TrashRecord] = []
                var after: Int64?
                repeat {
                    let page = try await core.syncTrash(pairId: target.pairId, after: after, limit: 200)
                    entries += page.entries
                    after = page.next
                } while after != nil && entries.count < 2000
                found.append(Group(target: target, entries: entries))
            }
            groups = found
            summary = try await core.syncTrashSummary(syncId: syncId)
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }

    /// Puts an entry back where it was. The next run sees it as a new file
    /// there and treats it by the sync's rules.
    func restore(_ entry: TrashRecord) async {
        working = true
        defer { working = false }
        do {
            try await core.restoreTrash(pairId: entry.pairId, trashId: entry.id)
            notice = String(localized: "“\(FileNames.name(of: entry.originalPath))” is back where it was.")
        } catch {
            let error = FerryError.from(error)
            problem =
                error.code == SyncCode.trashInTheWay
                ? Problem(
                    "Something is already where this was.",
                    advice: "Rename or move the file that is there now, then put this one back.", error: error)
                : Problem(error)
        }
        await load()
    }

    /// Deletes everything in the sync's trash, for good.
    func empty() async {
        working = true
        defer { working = false }
        do {
            let removed = try await core.emptySyncTrash(syncId: syncId)
            notice = SyncFormat.inflected("^[\(removed) item](inflect: true) deleted permanently.")
        } catch {
            problem = Problem(FerryError.from(error))
        }
        await load()
    }
}

struct SyncTrashView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let syncId: Int64

    @State private var holder = Holder()
    @State private var asksEmpty = false

    @MainActor
    final class Holder {
        var model: SyncTrashModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        @Bindable var bound = model
        Group {
            if let failure = model.failure {
                ErrorState(title: "Could not read the trash", error: failure) { Task { await model.load() } }
            } else if !model.loaded {
                LoadingState()
            } else if model.isEmpty {
                ContentUnavailableView(
                    "The trash is empty", systemImage: "trash",
                    description: Text(
                        "When a run removes or replaces a file, the old one is kept here first, for 30 days unless the sync says otherwise."
                    )
                )
                .accessibilityIdentifier("trash.empty")
            } else {
                list(model)
            }
        }
        .navigationTitle("Trash")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Empty…", role: .destructive) { asksEmpty = true }
                    // Not through a vault that is skipping what it cannot
                    // read (SPEC §10.4). Put Back still works.
                    .disabled(model.isEmpty || model.working || syncs.isSkipping(syncId))
                    .accessibilityIdentifier("trash.emptyall")
            }
        }
        .confirmationDialog("Empty this sync's trash?", isPresented: $asksEmpty, titleVisibility: .visible) {
            Button("Delete ^[\(model.summary.entries) Item](inflect: true) Permanently", role: .destructive) {
                Task { await model.empty() }
            }
            .accessibilityIdentifier("trash.emptyall.confirm")
        } message: {
            Text(
                "^[\(model.summary.entries) item](inflect: true), \(SyncFormat.bytes(model.summary.bytes)), will be deleted permanently from every folder of this sync. This cannot be undone."
            )
        }
        .alert(
            Text(verbatim: model.notice ?? ""),
            isPresented: Binding(get: { model.notice != nil }, set: { if !$0 { model.notice = nil } })
        ) {
            Button("OK", role: .cancel) {}
        }
        .problemAlert($bound.problem)
        .task { await model.load() }
    }

    private func make() -> SyncTrashModel {
        let model = SyncTrashModel(core: app.core, syncId: syncId)
        holder.model = model
        return model
    }

    private func list(_ model: SyncTrashModel) -> some View {
        List {
            if syncs.isSkipping(syncId) {
                Section {
                    SkippingNotice(syncId: syncId, what: "The trash cannot be emptied now.")
                } footer: {
                    Text("Putting a file back still works.")
                }
            }
            Section {
                HStack {
                    Text("^[\(model.summary.entries) item](inflect: true)")
                    Spacer()
                    Text(verbatim: SyncFormat.bytes(model.summary.bytes)).foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("trash.summary")
            } footer: {
                Text(
                    "Each is deleted permanently on the date beside it. Putting one back returns it to where it was; the next run treats it as a new file there."
                )
            }
            ForEach(model.groups) { group in
                ForEach(SyncTrashModel.days(of: group)) { day in
                    Section {
                        ForEach(day.entries, id: \.id) { entry in
                            TrashRow(entry: entry, place: place(entry, group)) {
                                Task { await model.restore(entry) }
                            }
                            .disabled(model.working)
                        }
                        if day.entries.count > 1 {
                            Button {
                                Task { await model.restore(day) }
                            } label: {
                                Label(
                                    "Put Back All ^[\(day.entries.count) Item](inflect: true) of This Day",
                                    systemImage: "arrow.uturn.backward")
                            }
                            .disabled(model.working)
                            .accessibilityIdentifier("trash.restore-day")
                        }
                    } header: {
                        // Place and day: "NAS · 24 December 2026 · 1.2 MB".
                        Text(
                            verbatim:
                                "\(syncs.name(of: group.target.locationId)) · \(day.day.formatted(date: .long, time: .omitted)) · \(SyncFormat.bytes(day.bytes))"
                        )
                        .accessibilityIdentifier("trash.day")
                    }
                }
            }
        }
        .accessibilityIdentifier("trash")
    }

    /// The side whose trash holds an entry, by name.
    private func place(_ entry: TrashRecord, _ group: SyncTrashModel.Group) -> String {
        guard let sync = syncs.sync(syncId) else { return "" }
        return syncs.names(sync, target: group.target.locationId).name(entry.side)
    }
}

private struct TrashRow: View {
    let entry: TrashRecord
    let place: String
    let restore: () -> Void

    var body: some View {
        HStack(alignment: .top) {
            Label {
                VStack(alignment: .leading, spacing: 3) {
                    Text(verbatim: entry.originalPath).lineLimit(3)
                    Text(verbatim: detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: entry.isFolder ? "folder" : "doc")
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 8)
            Button("Put Back", action: restore)
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityLabel(Text("Put back \(FileNames.name(of: entry.originalPath))"))
                .accessibilityIdentifier("trash.restore")
        }
    }

    private var detail: String {
        var parts: [String] = []
        if let size = entry.size { parts.append(SyncFormat.bytes(size)) }
        parts.append(String(localized: "was in \(place)"))
        parts.append(String(localized: "removed \(SyncFormat.ago(entry.trashedMs))"))
        let expires = SyncFormat.date(entry.expiresMs).formatted(date: .abbreviated, time: .omitted)
        parts.append(String(localized: "deleted permanently on \(expires)"))
        return parts.joined(separator: " · ")
    }
}

#if DEBUG
    #Preview {
        NavigationStack { SyncTrashView(syncId: 5) }.syncPreview()
    }
#endif
