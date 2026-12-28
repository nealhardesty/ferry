import FerryCore
import SwiftUI

/// One conflict, looked at closely (SPEC §6.7, §16.2): the two versions
/// side by side, each with where it is, how big, when it changed and a
/// look at what is in it; for a text file the two compared by line; and
/// the three choices.
struct ConflictDetailView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let conflictId: Int64
    let syncId: Int64?

    @State private var holder = Holder()
    @State private var hubItem: BrowseItem?
    @State private var targetItem: BrowseItem?
    @State private var comparison: Comparison = .none

    @MainActor
    final class Holder {
        var model: ConflictsModel?
    }

    /// How far the line comparison has got.
    enum Comparison: Equatable {
        /// Not a text file on both sides: nothing to compare by line.
        case none
        case working
        case ready(LineComparison)
        /// This build's core does not compare yet.
        case later
        case failed(FerryError)
    }

    var body: some View {
        let model = holder.model ?? make()
        @Bindable var bound = model
        Group {
            if let failure = model.failure {
                ErrorState(title: "Could not read the conflict", error: failure) { Task { await model.load() } }
            } else if !model.loaded {
                LoadingState()
            } else if let conflict = model.open.first(where: { $0.id == conflictId }) {
                detail(conflict, model)
            } else {
                ContentUnavailableView(
                    "This conflict is resolved", systemImage: "checkmark.circle",
                    description: Text("Nothing is left to resolve here.")
                )
                .accessibilityIdentifier("conflict.settled")
            }
        }
        .navigationTitle("Conflict")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .problemAlert($bound.problem)
        .deletingAVersion(model, syncs)
        .accessibilityIdentifier("conflict.detail")
    }

    private func make() -> ConflictsModel {
        let model = ConflictsModel(core: app.core, syncId: syncId)
        holder.model = model
        return model
    }

    private func names(_ conflict: ConflictRecord) -> SideNames {
        SideNames(hub: syncs.name(of: conflict.hubLocationId), target: syncs.name(of: conflict.targetLocationId))
    }

    private func detail(_ conflict: ConflictRecord, _ model: ConflictsModel) -> some View {
        let names = names(conflict)
        let skipping = syncs.isSkipping(conflict)
        return ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                VStack(alignment: .leading, spacing: 6) {
                    Label {
                        Text(verbatim: conflict.path).font(.title3.weight(.semibold))
                    } icon: {
                        Image(systemName: conflict.isFolder ? "folder" : "doc")
                    }
                    Text(conflict.kind.title).font(.subheadline.weight(.medium))
                    Text(verbatim: conflict.kind.explanation(names))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)

                if skipping {
                    SkippingNotice(syncId: conflict.syncId, what: "This cannot be resolved now.")
                }

                // Side by side wherever two fit; one above the other at the
                // largest text sizes and on the narrowest screens.
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 12) { panes(conflict, names) }
                    VStack(spacing: 12) { panes(conflict, names) }
                }

                compared(conflict, names)

                choices(conflict, names, model, skipping: skipping)
            }
            .padding(16)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .task(id: conflict.id) { await look(at: conflict) }
    }

    // MARK: The two versions

    @ViewBuilder
    private func panes(_ conflict: ConflictRecord, _ names: SideNames) -> some View {
        let newer = Self.newer(conflict)
        VersionPane(
            place: names.hub, version: conflict.hub, item: hubItem,
            isFolder: conflict.isFolder && conflict.hub.size == nil, isNewer: newer == .hub, side: "hub",
            locationId: conflict.hubLocationId, path: conflict.path)
        VersionPane(
            place: names.target, version: conflict.target, item: targetItem,
            isFolder: conflict.isFolder && conflict.target.size == nil, isNewer: newer == .target, side: "target",
            locationId: conflict.targetLocationId, path: conflict.path)
    }

    /// Which version was changed later, when both say and they differ by
    /// more than the two seconds some stores round to (SPEC §6.7).
    static func newer(_ conflict: ConflictRecord) -> SyncSide? {
        guard let hub = conflict.hub.modifiedMs, let target = conflict.target.modifiedMs, abs(hub - target) > 2000
        else { return nil }
        return hub > target ? .hub : .target
    }

    // MARK: The comparison

    @ViewBuilder
    private func compared(_ conflict: ConflictRecord, _ names: SideNames) -> some View {
        switch comparison {
        case .none:
            EmptyView()
        case .working:
            section("Line by Line") {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Comparing the two versions…").foregroundStyle(.secondary)
                }
                .font(.subheadline)
            }
        case .ready(let found):
            section("Line by Line") {
                LineComparisonView(comparison: found, names: names)
            }
        case .later:
            section("Line by Line") {
                Label {
                    Text(
                        "Comparing two versions of a text file line by line is not available yet. Open each version to read it."
                    )
                } icon: {
                    Image(systemName: "clock")
                }
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("compare.later")
            }
        case .failed(let error):
            section("Line by Line") {
                VStack(alignment: .leading, spacing: 6) {
                    Text("The two versions could not be compared.").font(.subheadline)
                    Text(error.headline).font(.footnote).foregroundStyle(.secondary)
                    Button("Try Again") { Task { await compare(conflict) } }
                        .font(.subheadline)
                }
                .accessibilityIdentifier("compare.failed")
            }
        }
    }

    private func section<Content: View>(_ title: LocalizedStringResource, @ViewBuilder content: () -> Content)
        -> some View
    {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            content()
        }
    }

    // MARK: The choices

    private func choices(_ conflict: ConflictRecord, _ names: SideNames, _ model: ConflictsModel, skipping: Bool)
        -> some View
    {
        VStack(alignment: .leading, spacing: 10) {
            Text("What to Keep")
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { buttons(conflict, names, model, skipping: skipping) }
                VStack(spacing: 10) { buttons(conflict, names, model, skipping: skipping) }
            }
            Text(
                verbatim: ConflictCard.consequence(
                    conflict, names: names, mode: syncs.sync(conflict.syncId)?.sync.settings.mode,
                    useTrash: syncs.sync(conflict.syncId)?.sync.settings.useTrash ?? true,
                    trashDays: syncs.sync(conflict.syncId)?.sync.settings.trashDays ?? 30)
            )
            .font(.footnote)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private func buttons(_ conflict: ConflictRecord, _ names: SideNames, _ model: ConflictsModel, skipping: Bool)
        -> some View
    {
        choice(.keepHub, "Keep the Version in \(names.hub)", "conflict.keephub", conflict, model, skipping)
        choice(.keepTarget, "Keep the Version in \(names.target)", "conflict.keeptarget", conflict, model, skipping)
        choice(.keepBoth, "Keep Both", "conflict.keepboth", conflict, model, skipping)
    }

    private func choice(
        _ choice: ConflictChoice, _ title: LocalizedStringResource, _ id: String, _ conflict: ConflictRecord,
        _ model: ConflictsModel, _ skipping: Bool
    ) -> some View {
        Button {
            Task {
                await model.resolve(conflict, choice)
                await syncs.refresh()
                if model.problem == nil, !model.open.contains(where: { $0.id == conflict.id }) { dismiss() }
            }
        } label: {
            Text(title)
                .lineLimit(2)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity, minHeight: 28)
        }
        .buttonStyle(.bordered)
        .disabled(model.resolving != nil || skipping || !ConflictsModel.allows(choice, for: conflict))
        .accessibilityIdentifier(id)
    }

    // MARK: Looking

    /// Finds each side's file, for its picture and its Open button, then
    /// asks for the comparison.
    private func look(at conflict: ConflictRecord) async {
        hubItem = await Self.item(app.core, conflict.hubLocationId, conflict.path)
        targetItem = await Self.item(app.core, conflict.targetLocationId, conflict.path)
        await compare(conflict)
    }

    private func compare(_ conflict: ConflictRecord) async {
        guard conflict.isComparableText else {
            comparison = .none
            return
        }
        comparison = .working
        do {
            comparison = .ready(try await app.core.compareConflict(conflict))
        } catch {
            let error = FerryError.from(error)
            comparison = error.isNotBuilt ? .later : .failed(error)
        }
    }

    static func item(_ core: any CoreClient, _ locationId: Int64, _ path: String) async -> BrowseItem? {
        let page = try? await core.browse(
            request: BrowseRequest(
                locationId: locationId, path: FileNames.parent(of: path), sort: nil, showHidden: true,
                mode: .refresh, offset: 0, limit: 1000))
        return page?.items.first { $0.path == path && $0.kind != .folder }
    }
}

/// One side's version: where it is, its facts, and a look inside.
private struct VersionPane: View {
    @Environment(BrowseServices.self) private var browse: BrowseServices?
    @Environment(AppModel.self) private var app
    let place: String
    let version: ConflictVersion
    let item: BrowseItem?
    let isFolder: Bool
    let isNewer: Bool
    /// "hub" or "target", for identifiers.
    let side: String
    let locationId: Int64
    let path: String

    @State private var excerpt: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(verbatim: place)
                    .font(.headline)
                    .lineLimit(2)
                Spacer(minLength: 4)
                if isNewer {
                    Text("Newer")
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(.tint.opacity(0.18), in: .capsule)
                        .accessibilityIdentifier("conflict.newer.\(side)")
                }
            }
            preview
            facts
            if let item, browse != nil, (version.size ?? 0) > 0 {
                Button {
                    browse?.viewer = ViewerRequest(items: [item], index: 0)
                } label: {
                    Label("Open", systemImage: "eye")
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityLabel(Text("Open the version in \(place)"))
                .accessibilityIdentifier("conflict.open.\(side)")
            }
        }
        .frame(minWidth: 150, maxWidth: .infinity, minHeight: 150, alignment: .topLeading)
        .padding(12)
        .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 12, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("conflict.version.\(side)")
        .task(id: item?.path) { await readExcerpt() }
    }

    @ViewBuilder private var preview: some View {
        if isFolder {
            Image(systemName: "folder.fill")
                .font(.system(size: 44))
                .foregroundStyle(.tint)
                .frame(maxWidth: .infinity, minHeight: 84)
                .accessibilityHidden(true)
        } else if version.size == nil {
            Image(systemName: "questionmark.folder")
                .font(.system(size: 40))
                .foregroundStyle(.tertiary)
                .frame(maxWidth: .infinity, minHeight: 84)
                .accessibilityHidden(true)
        } else if let excerpt {
            Text(verbatim: excerpt)
                .font(.caption.monospaced())
                .lineLimit(8)
                .frame(maxWidth: .infinity, minHeight: 84, alignment: .topLeading)
                .padding(8)
                .background(.background, in: .rect(cornerRadius: 8, style: .continuous))
                .accessibilityLabel(Text("How it begins: \(excerpt)"))
                .accessibilityIdentifier("conflict.excerpt.\(side)")
        } else if let item {
            FileIcon(item: item, side: 84)
                .frame(maxWidth: .infinity)
                .accessibilityHidden(true)
        } else {
            Image(systemName: "doc")
                .font(.system(size: 40))
                .foregroundStyle(.tertiary)
                .frame(maxWidth: .infinity, minHeight: 84)
                .accessibilityHidden(true)
        }
    }

    @ViewBuilder private var facts: some View {
        VStack(alignment: .leading, spacing: 2) {
            if isFolder {
                Text("A folder")
            } else if let size = version.size {
                if size == 0 {
                    Label("Empty (0 bytes)", systemImage: "exclamationmark.triangle")
                } else {
                    Text(verbatim: SyncFormat.bytes(size))
                }
                if let modified = version.modifiedMs {
                    Text("Changed \(SyncFormat.stamp(modified))")
                    Text(verbatim: SyncFormat.ago(modified))
                }
            } else {
                Text("No file here")
            }
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
        .accessibilityElement(children: .combine)
    }

    /// The beginning of a text file, to tell the versions apart at a glance.
    private func readExcerpt() async {
        guard let item, let size = version.size, size > 0 else {
            excerpt = nil
            return
        }
        let kind = FileKind(item)
        guard kind == .text || kind == .code || kind == .markdown || kind == .html else { return }
        guard let head = try? await app.core.readHead(locationId: locationId, path: path, length: 2048) else { return }
        guard let text = String(data: head, encoding: .utf8) ?? String(data: head.dropLast(3), encoding: .utf8),
            !text.isEmpty
        else { return }
        excerpt = LineDiff.lines(of: text).prefix(8).joined(separator: "\n")
    }
}
