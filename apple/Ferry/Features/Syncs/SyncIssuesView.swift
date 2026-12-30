import FerryCore
import Observation
import SwiftUI

/// What the Issues screen shows: the files a sync cannot carry across, one
/// sync's or everyone's.
@MainActor
@Observable
final class SyncIssuesModel {
    struct Group: Identifiable, Equatable {
        var sync: SyncOverview
        var issues: [SyncIssue]
        /// More than were read: the list says so.
        var more: Bool
        var id: Int64 { sync.sync.id }
    }

    /// Issues read for one sync, at most. A sync with more has a problem a
    /// longer list would not help with.
    static let limit = 500

    let core: any CoreClient
    let syncId: Int64?

    private(set) var groups: [Group] = []
    private(set) var loaded = false
    private(set) var failure: FerryError?

    init(core: any CoreClient, syncId: Int64?) {
        self.core = core
        self.syncId = syncId
    }

    var total: Int { groups.reduce(0) { $0 + $1.issues.count } }

    func load() async {
        do {
            let syncs: [SyncOverview]
            if let syncId {
                syncs = [try await core.sync(id: syncId)]
            } else {
                syncs = try await core.syncs().filter { $0.issues > 0 }
            }
            var found: [Group] = []
            for sync in syncs {
                var issues: [SyncIssue] = []
                var after: Int64?
                repeat {
                    let page = try await core.syncIssues(syncId: sync.sync.id, after: after, limit: 200)
                    issues += page.issues
                    after = page.next
                } while after != nil && issues.count < Self.limit
                if !issues.isEmpty || syncId != nil {
                    found.append(Group(sync: sync, issues: issues, more: after != nil))
                }
            }
            groups = found
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }
}

/// What to do about an issue, by its code (SPEC §22.4: what happened, to
/// which item, and what to do next).
enum IssueAdvice {
    static func next(code: String) -> String {
        switch code {
        case "name_not_allowed":
            String(localized: "Rename it to something the other folder can hold, and the next run takes it.")
        case "too_long":
            String(localized: "Shorten its name or move it nearer the top of the folder.")
        case "case_clash":
            String(localized: "Rename one of the two so that they differ by more than capital letters.")
        case "link":
            String(localized: "Nothing to do. Links are left where they are.")
        case "read_only":
            String(localized: "Check that the other folder can be written to, then use Sync Now again.")
        case "ignore_unreadable":
            String(localized: "Correct the file or delete it. Until then nothing in its folder is synced.")
        default:
            String(localized: "Use Sync Now again. If it comes back, choose Don't Sync This on the file, or move it.")
        }
    }
}

/// Issues (SPEC §16.2, §6.5): the files a sync cannot handle, each listed
/// once, with why, where, and what to do next.
struct SyncIssuesView: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(BrowsePane.self) private var pane
    @Environment(BrowseServices.self) private var browse: BrowseServices?
    let syncId: Int64?

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: SyncIssuesModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        Group {
            if let failure = model.failure {
                ErrorState(title: "Could not read the problems", error: failure) { Task { await model.load() } }
            } else if !model.loaded {
                LoadingState()
            } else if model.total == 0 {
                ContentUnavailableView(
                    "No problems", systemImage: "checkmark.circle",
                    description: Text("Files a sync cannot copy are listed here, with the reason.")
                )
                .accessibilityIdentifier("issues.empty")
            } else {
                List {
                    ForEach(model.groups) { group in
                        Section {
                            ForEach(group.issues, id: \.id) { issue in
                                IssueRow(issue: issue, place: place(issue, group.sync)) {
                                    reveal(issue, in: group.sync)
                                }
                            }
                            if group.more {
                                Text("And more. The first \(SyncIssuesModel.limit) are listed.")
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        } header: {
                            if syncId == nil { Text(verbatim: group.sync.sync.settings.name) }
                        }
                    }
                    Section {
                    } footer: {
                        Text(
                            "Ferry never renames a file to make it fit. These stay where they are and are not synced, until the name or the file changes. Everything else in the sync is copied as usual."
                        )
                    }
                }
                .refreshable { await model.load() }
            }
        }
        .navigationTitle("Problems")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .accessibilityIdentifier("issues")
    }

    private func make() -> SyncIssuesModel {
        let model = SyncIssuesModel(core: app.core, syncId: syncId)
        holder.model = model
        return model
    }

    /// The side the file is on, by name.
    private func place(_ issue: SyncIssue, _ sync: SyncOverview) -> String? {
        guard let side = issue.side else { return nil }
        return syncs.names(sync, pair: issue.pairId).name(side)
    }

    /// Opens the folder the file is in, in Browse.
    private func reveal(_ issue: SyncIssue, in sync: SyncOverview) {
        guard let browse, let side = issue.side else { return }
        let target = sync.targets.first { $0.pairId == issue.pairId }
        let locationId = side == .hub ? sync.sync.settings.hubLocationId : target?.locationId
        guard let locationId, let location = browse.location(locationId) else { return }
        pane.place = .browse
        pane.show(
            FolderRef(locationId: locationId, path: FileNames.parent(of: issue.path), locationName: location.name))
    }
}

private struct IssueRow: View {
    @Environment(BrowseServices.self) private var browse: BrowseServices?
    let issue: SyncIssue
    let place: String?
    let reveal: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label {
                VStack(alignment: .leading, spacing: 3) {
                    Text(verbatim: issue.path)
                    Text(verbatim: SyncReason.failure(code: issue.code))
                        .font(.subheadline)
                    Text(verbatim: IssueAdvice.next(code: issue.code))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(verbatim: where_)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: "exclamationmark.circle").foregroundStyle(.orange)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("issues.row")
            if browse != nil, place != nil {
                Button(action: reveal) {
                    Label("Show Its Folder", systemImage: "folder").tapArea()
                }
                .font(.footnote.weight(.medium))
                .buttonStyle(.borderless)
                .accessibilityLabel(Text("Show the folder of \(FileNames.name(of: issue.path))"))
                .accessibilityIdentifier("issues.reveal")
            }
        }
    }

    private var where_: String {
        let seen = SyncFormat.ago(issue.firstSeenMs)
        guard let place else { return String(localized: "First seen \(seen) · \(issue.code)") }
        return String(localized: "In \(place) · first seen \(seen) · \(issue.code)")
    }
}
