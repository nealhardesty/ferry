import FerryCore
import SwiftUI

/// Conflicts (SPEC §16.2): each open conflict with both versions side by
/// side and three choices, then what was settled lately.
struct ConflictsView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let syncId: Int64?

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: ConflictsModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        @Bindable var bound = model
        Group {
            if let failure = model.failure {
                ErrorState(title: "Could not read the conflicts", error: failure) { Task { await model.load() } }
            } else if !model.loaded {
                LoadingState()
            } else if model.open.isEmpty && model.settled.isEmpty {
                ContentUnavailableView {
                    Label("Nothing to resolve", systemImage: "checkmark.circle")
                } description: {
                    // With the rule "keep both", a file changed on both sides is
                    // settled by the run itself: both versions stay. What lands
                    // here is what no rule can settle.
                    Text(
                        "When a file changes in both folders, Ferry keeps both versions by itself. Only what it cannot resolve waits here: a file in a mirror that Ferry did not put there, a file against a folder, or an empty file that would replace a full one."
                    )
                }
                .accessibilityIdentifier("conflicts.empty")
            } else {
                list(model)
            }
        }
        .navigationTitle("Conflicts")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .problemAlert($bound.problem)
        .deletingAVersion(model, syncs)
        .accessibilityIdentifier("conflicts")
    }

    private func make() -> ConflictsModel {
        let model = ConflictsModel(core: app.core, syncId: syncId)
        holder.model = model
        return model
    }

    private func names(_ conflict: ConflictRecord) -> SideNames {
        SideNames(hub: syncs.name(of: conflict.hubLocationId), target: syncs.name(of: conflict.targetLocationId))
    }

    private func list(_ model: ConflictsModel) -> some View {
        List {
            if model.open.isEmpty {
                Section {
                    Label("No conflicts", systemImage: "checkmark.circle")
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("conflicts.none")
                }
            }
            ForEach(model.open, id: \.id) { conflict in
                Section {
                    let skipping = syncs.isSkipping(conflict)
                    if skipping {
                        SkippingNotice(syncId: conflict.syncId, what: "This cannot be resolved now.")
                    }
                    ConflictCard(
                        conflict: conflict, names: names(conflict),
                        mode: syncs.sync(conflict.syncId)?.sync.settings.mode,
                        useTrash: syncs.sync(conflict.syncId)?.sync.settings.useTrash ?? true,
                        trashDays: syncs.sync(conflict.syncId)?.sync.settings.trashDays ?? 30,
                        busy: model.resolving == conflict.id, skipping: skipping, listSyncId: syncId
                    ) { choice in
                        Task {
                            await model.resolve(conflict, choice)
                            await syncs.refresh()
                        }
                    }
                } header: {
                    if syncId == nil, let sync = syncs.sync(conflict.syncId) {
                        Text(verbatim: sync.sync.settings.name)
                    }
                }
            }
            if !model.settled.isEmpty {
                Section {
                    ForEach(model.settled, id: \.id) { conflict in
                        Label {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(verbatim: conflict.path)
                                Text(verbatim: settledLine(conflict))
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                                if let copy = conflict.keptCopy {
                                    Text("The other version is “\(copy)”.")
                                        .font(.footnote)
                                        .foregroundStyle(.secondary)
                                }
                            }
                        } icon: {
                            Image(systemName: "checkmark.circle").foregroundStyle(.secondary)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("conflicts.settled")
                    }
                } header: {
                    Text("Resolved")
                } footer: {
                    Text("Resolved conflicts are listed for 30 days.")
                }
            }
        }
    }

    private func settledLine(_ conflict: ConflictRecord) -> String {
        let how = conflict.resolution?.words(names(conflict)) ?? String(localized: "Resolved")
        guard let when = conflict.resolvedMs else { return how }
        return "\(how) · \(SyncFormat.ago(when))"
    }
}

/// One conflict: the file, why it is a conflict, both versions, and the
/// three choices.
struct ConflictCard: View {
    @Environment(BrowseServices.self) private var browse: BrowseServices?
    @Environment(AppModel.self) private var app
    let conflict: ConflictRecord
    let names: SideNames
    let mode: SyncMode?
    /// The sync's trash: whether it keeps one, and for how long.
    var useTrash = true
    var trashDays: UInt32 = 30
    let busy: Bool
    /// A vault of the sync is open skipping unreadable entries: no choice
    /// can be carried out, and the core would refuse each (SPEC §10.4).
    var skipping = false
    /// The sync the list is of, or `nil` for everyone's: where the closer
    /// look goes back to.
    var listSyncId: Int64?
    let choose: (ConflictChoice) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label {
                Text(verbatim: conflict.path).font(.headline)
            } icon: {
                Image(systemName: conflict.isFolder ? "folder" : "doc")
            }
            Text(conflict.kind.title).font(.subheadline.weight(.medium))
            Text(verbatim: conflict.kind.explanation(names))
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("conflicts.card.\(conflict.path)")

        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 12) { versions }
            VStack(alignment: .leading, spacing: 12) { versions }
        }

        // Both versions with a look inside each, and for text the two
        // compared by line (SPEC §6.7).
        NavigationLink(value: SyncRoute.conflict(id: conflict.id, syncId: listSyncId)) {
            Label(
                conflict.isComparableText ? "Compare the Two Versions" : "Look at Both Versions",
                systemImage: "rectangle.split.2x1")
        }
        .accessibilityIdentifier("conflicts.compare")

        choice(.keepHub, "Keep the Version in \(names.hub)", "conflicts.keephub")
        choice(.keepTarget, "Keep the Version in \(names.target)", "conflicts.keeptarget")
        choice(.keepBoth, "Keep Both", "conflicts.keepboth")
        Text(verbatim: consequence)
            .font(.footnote)
            .foregroundStyle(.secondary)
    }

    @ViewBuilder
    private var versions: some View {
        VersionTile(place: names.hub, version: conflict.hub, isFolder: conflict.isFolder && conflict.hub.size == nil) {
            open(locationId: conflict.hubLocationId)
        }
        VersionTile(
            place: names.target, version: conflict.target, isFolder: conflict.isFolder && conflict.target.size == nil
        ) {
            open(locationId: conflict.targetLocationId)
        }
    }

    private func choice(_ choice: ConflictChoice, _ title: LocalizedStringResource, _ id: String) -> some View {
        Button {
            choose(choice)
        } label: {
            HStack {
                Text(title)
                Spacer()
                if busy { ProgressView() }
            }
        }
        .disabled(busy || skipping || !ConflictsModel.allows(choice, for: conflict))
        .accessibilityIdentifier(id)
    }

    /// What the choices do, said before one is made.
    private var consequence: String {
        Self.consequence(conflict, names: names, mode: mode, useTrash: useTrash, trashDays: trashDays)
    }

    static func consequence(
        _ conflict: ConflictRecord, names: SideNames, mode: SyncMode?, useTrash: Bool = true, trashDays: UInt32 = 30
    ) -> String {
        consequence(isFolder: conflict.isFolder, names: names, mode: mode, useTrash: useTrash, trashDays: trashDays)
    }

    static func consequence(isFolder: Bool, names: SideNames, mode: SyncMode?, useTrash: Bool, trashDays: UInt32)
        -> String
    {
        if isFolder {
            return String(
                localized:
                    "A folder is involved, so only Keep Both is offered: one is renamed beside the other and nothing is removed."
            )
        }
        if mode == .mirror || mode == .addOnly {
            return String(
                localized:
                    "The version you do not keep goes to trash. This sync never changes \(names.hub), so keeping the version in \(names.target) stops syncing this file, as it is."
            )
        }
        if !useTrash {
            return String(
                localized:
                    "This sync keeps no trash: the version you do not keep is deleted permanently. Keep Both renames one beside the other and deletes nothing."
            )
        }
        return SyncFormat.inflected(
            "The version you do not keep goes to trash, where it stays for ^[\(trashDays) day](inflect: true). Keep Both renames one beside the other."
        )
    }

    /// Opens one version in the viewer, through Browse's own entry point.
    private func open(locationId: Int64) {
        guard let browse else { return }
        Task {
            let page = try? await app.core.browse(
                request: BrowseRequest(
                    locationId: locationId, path: FileNames.parent(of: conflict.path), sort: nil, showHidden: true,
                    mode: .refresh, offset: 0, limit: 1000))
            guard let item = page?.items.first(where: { $0.path == conflict.path && $0.kind != .folder }) else {
                browse.problem = Problem(
                    "That version could not be opened.",
                    advice:
                        "It is not where the conflict says it is, or its folder cannot be read now. Refresh the list and try again."
                )
                return
            }
            browse.viewer = ViewerRequest(items: [item], index: 0)
        }
    }
}

/// One side's version of a file in conflict: where, how big, when changed.
private struct VersionTile: View {
    @Environment(BrowseServices.self) private var browse: BrowseServices?
    let place: String
    let version: ConflictVersion
    let isFolder: Bool
    let open: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: place)
                .font(.subheadline.weight(.semibold))
            if isFolder {
                Text("A folder").font(.footnote).foregroundStyle(.secondary)
            } else if let size = version.size {
                Text(verbatim: size == 0 ? String(localized: "Empty (0 bytes)") : SyncFormat.bytes(size))
                    .font(.footnote)
                    .foregroundStyle(size == 0 ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                if let modified = version.modifiedMs {
                    Text("Changed \(SyncFormat.stamp(modified))")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                if browse != nil, size > 0 {
                    Button("Open", action: open)
                        .font(.footnote.weight(.medium))
                        .buttonStyle(.borderless)
                        .accessibilityLabel(Text("Open the version in \(place)"))
                        .accessibilityIdentifier("conflicts.open")
                }
            } else {
                Text("No file here").font(.footnote).foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}

#if DEBUG
    #Preview {
        NavigationStack { ConflictsView(syncId: nil) }.syncPreview()
    }
#endif
