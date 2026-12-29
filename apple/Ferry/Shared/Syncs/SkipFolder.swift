import FerryCore
import SwiftUI

/// Don't Sync This on a folder (SPEC §6.15, D-20): one tap puts a
/// `.syncignore` in the folder, on the side being looked at, and from then
/// on every sync that has the folder leaves it alone on both sides. The
/// copies stay. Deleting the file, with any program, syncs it again.
///
/// It is said quietly at the foot of the screen, with Undo and Remove
/// Copies. Something is asked first in two cases only:
///
/// - more than one sync has the folder, so that skipping it in one and
///   skipping it everywhere are different things;
/// - no file can be written there, and Ferry has to remember it instead.
@MainActor
enum SkipFolder {
    static func start(locationId: Int64, path: String, syncs: SyncsSession, core: any SyncCore) async {
        let found = SyncEntry.memberships(locationId: locationId, path: path, syncs: syncs)
        guard let first = found.first else { return }
        do {
            // Only the syncs the file would change something for.
            var open: [SyncMembership] = []
            for membership in found where try await !isLeftOut(membership, core: core) { open.append(membership) }
            let whole = syncsWithTop(locationId: locationId, path: path, syncs: syncs)
            if open.count + whole.count > 1 {
                syncs.skipping = SkipRequest(
                    locationId: locationId, path: path, memberships: open, whole: whole, reason: .severalSyncs)
                return
            }
            await byFile(
                locationId: locationId, path: path, memberships: open.isEmpty ? [first] : open, syncs: syncs,
                core: core)
        } catch {
            syncs.problem = Problem(FerryError.from(error))
        }
    }

    /// Puts the file in the folder. It is one file whatever the number of
    /// syncs; each is told, so that its list shows the folder at once.
    static func byFile(
        locationId: Int64, path: String, memberships: [SyncMembership], syncs: SyncsSession, core: any SyncCore
    ) async {
        do {
            let clean = try await wasClean(memberships, core: core)
            for membership in memberships {
                try await core.skipFolder(
                    syncId: membership.sync.sync.id, pairId: membership.pairId, path: membership.path)
            }
            await done(locationId: locationId, path: path, memberships: memberships, canUndo: clean, syncs: syncs)
        } catch {
            let error = FerryError.from(error)
            guard error.code == SyncCode.skipReadOnly else {
                syncs.problem = Problem(error)
                return
            }
            syncs.skipping = SkipRequest(
                locationId: locationId, path: path, memberships: memberships, whole: [], reason: .readOnly)
        }
    }

    /// Leaves the folder out in Ferry's own list, for one sync alone or
    /// where no file can be written.
    static func byList(
        locationId: Int64, path: String, membership: SyncMembership, syncs: SyncsSession, core: any SyncCore
    ) async {
        do {
            let clean = try await wasClean([membership], core: core)
            _ = try await core.exclude(
                syncId: membership.sync.sync.id, pairId: membership.pairId, path: membership.path, isFolder: true,
                removeCopies: false)
            await done(locationId: locationId, path: path, memberships: [membership], canUndo: clean, syncs: syncs)
        } catch {
            syncs.problem = Problem(FerryError.from(error))
        }
    }

    static func undo(_ item: SkippedItem, syncs: SyncsSession, core: any SyncCore) async {
        syncs.skipNotice = nil
        do {
            for membership in item.memberships {
                _ = try await core.unskipFolder(
                    syncId: membership.sync.sync.id, pairId: membership.pairId, path: membership.path)
            }
            await syncs.refresh()
            syncs.say(String(localized: "“\(FileNames.name(of: item.path))” is synced again."))
        } catch {
            syncs.problem = Problem(FerryError.from(error))
        }
    }

    static func stillInside(_ path: String, _ above: String) -> Problem {
        Problem(
            "“\(FileNames.name(of: path))” is still not synced.",
            advice: "It is inside “\(above)”, which is not synced. Choose Sync This Again on that folder.")
    }

    /// The syncs that have this very folder as a side: the file would skip
    /// everything they sync.
    static func syncsWithTop(locationId: Int64, path: String, syncs: SyncsSession) -> [SyncOverview] {
        syncs.syncs.filter { sync in
            ([sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)).contains { side in
                syncs.location(side).flatMap { SyncPlaces.path(path, in: locationId, insideSide: $0) } == ""
            }
        }
    }

    private static func isLeftOut(_ membership: SyncMembership, core: any SyncCore) async throws -> Bool {
        let id = membership.sync.sync.id
        func holds(_ folder: String) -> Bool {
            membership.path == folder || membership.path.hasPrefix(folder + "/")
        }
        if try await core.skippedFolders(syncId: id).contains(where: {
            holds($0.path) && ($0.side == .hub || $0.pairId == membership.pairId)
        }) {
            return true
        }
        return try await core.exclusions(syncId: id).contains {
            $0.isFolder && holds($0.path) && ($0.pairId == nil || $0.pairId == membership.pairId)
        }
    }

    /// Whether nothing leaves the folder out yet, on any side. Undo takes
    /// away whatever does, so it is offered only when that is what this
    /// did.
    private static func wasClean(_ memberships: [SyncMembership], core: any SyncCore) async throws -> Bool {
        for membership in memberships {
            let id = membership.sync.sync.id
            if try await core.skippedFolders(syncId: id).contains(where: { $0.path == membership.path }) {
                return false
            }
            if try await core.exclusions(syncId: id).contains(where: { $0.path == membership.path }) { return false }
        }
        return true
    }

    private static func done(
        locationId: Int64, path: String, memberships: [SyncMembership], canUndo: Bool, syncs: SyncsSession
    ) async {
        let item = SkippedItem(locationId: locationId, path: path, memberships: memberships)
        await syncs.refresh()
        syncs.quickNotice = nil
        let notice = SkipNotice(
            text: String(localized: "“\(FileNames.name(of: path))” is not synced now. The copies stay."), item: item,
            canUndo: canUndo)
        syncs.skipNotice = notice
        Task {
            // A test on a slow machine needs longer than a person to find Undo.
            let shown = LaunchArguments.bool("FerryNoticeStays") ? 60 : UIAccessibility.isVoiceOverRunning ? 30 : 10
            try? await Task.sleep(for: .seconds(shown))
            if syncs.skipNotice?.id == notice.id { syncs.skipNotice = nil }
        }
    }
}

/// A folder that is skipped, and the syncs that were told.
struct SkippedItem: Identifiable, Equatable, Sendable {
    let id = UUID()
    var locationId: Int64
    /// The folder's path in the location.
    var path: String
    var memberships: [SyncMembership]
}

/// What Don't Sync This did to a folder, said at the foot of the screen.
struct SkipNotice: Identifiable, Equatable, Sendable {
    let id = UUID()
    var text: String
    var item: SkippedItem
    var canUndo: Bool
}

/// A folder about to be skipped, and why something is asked first.
struct SkipRequest: Identifiable, Equatable, Sendable {
    enum Reason: Equatable, Sendable { case severalSyncs, readOnly }

    let id = UUID()
    var locationId: Int64
    var path: String
    var memberships: [SyncMembership]
    /// Syncs that have this very folder as a side.
    var whole: [SyncOverview]
    var reason: Reason
}

/// "“Films” is not synced now. The copies stay.", with Undo and Remove
/// Copies while it is up. Both are on the sync's Not Synced screen after.
struct SkipBanner: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if let notice = syncs.skipNotice {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 10) {
                        Image(systemName: "minus.circle").foregroundStyle(.tint).accessibilityHidden(true)
                        Text(verbatim: notice.text)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("skip.notice")
                    }
                    .font(.subheadline)
                    HStack(spacing: 12) {
                        Spacer(minLength: 0)
                        Button("Remove Copies…") {
                            syncs.skipNotice = nil
                            syncs.removingCopies = notice.item
                        }
                        .accessibilityIdentifier("skip.remove-copies")
                        if notice.canUndo {
                            Button("Undo") {
                                Task { await SkipFolder.undo(notice.item, syncs: syncs, core: app.core) }
                            }
                            .accessibilityIdentifier("skip.undo")
                        }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(.regularMaterial, in: .rect(cornerRadius: 16))
                .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(.separator))
                .padding(.horizontal, 12)
                .padding(.bottom, 64)
                .frame(maxWidth: 560)
                .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("skip.banner")
            }
        }
        .animation(.default, value: syncs.skipNotice)
        .onChange(of: syncs.skipNotice) { _, notice in
            if let notice { AccessibilityNotification.Announcement(notice.text).post() }
        }
    }
}

/// Asked before a folder is skipped, when the answer changes something:
/// which of several syncs, or whether Ferry's own list will do where no
/// file can be written.
struct SkipFolderSheet: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let request: SkipRequest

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
                        Image(systemName: "folder")
                    }
                } footer: {
                    switch request.reason {
                    case .severalSyncs:
                        Text("More than one sync has this folder. The copies stay either way.")
                    case .readOnly:
                        Text(
                            "\(syncs.name(of: request.locationId)) only lets Ferry read, so no .syncignore file can be put in the folder. Ferry can remember it instead, on this device."
                        )
                    }
                }
                if request.reason == .severalSyncs {
                    Section {
                        Button("Don't Sync It Anywhere") {
                            act {
                                await SkipFolder.byFile(
                                    locationId: request.locationId, path: request.path,
                                    memberships: request.memberships, syncs: syncs, core: app.core)
                            }
                        }
                        .accessibilityIdentifier("skip.everywhere")
                    } footer: {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(
                                "Puts a .syncignore file in the folder. Every sync that has the folder skips it, until that file is deleted."
                            )
                            ForEach(request.whole, id: \.sync.id) { sync in
                                Text("“\(sync.sync.settings.name)” syncs this very folder, and would sync nothing.")
                                    .foregroundStyle(.orange)
                            }
                        }
                    }
                }
                Section {
                    ForEach(request.memberships) { membership in
                        Button {
                            act {
                                await SkipFolder.byList(
                                    locationId: request.locationId, path: request.path, membership: membership,
                                    syncs: syncs, core: app.core)
                            }
                        } label: {
                            Text(
                                request.reason == .readOnly
                                    ? "Don't Sync It in “\(membership.sync.sync.settings.name)”"
                                    : "Don't Sync It in “\(membership.sync.sync.settings.name)” Only")
                        }
                        .accessibilityIdentifier("skip.only.\(membership.sync.sync.settings.name)")
                    }
                } footer: {
                    if request.reason == .severalSyncs {
                        Text("Ferry remembers it for that sync, and puts nothing in the folder.")
                    }
                }
            }
            .navigationTitle("Don't Sync This")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }.accessibilityIdentifier("skip.cancel")
                }
            }
        }
        .presentationDetents([.medium, .large])
        .accessibilityIdentifier("skip.sheet")
    }

    private func act(_ work: @escaping () async -> Void) {
        dismiss()
        Task { await work() }
    }
}

/// Removing the copies of a folder that is not synced, to free space
/// (SPEC §6.15). They are deleted without trash, and only when shown to be
/// the first folder's: what is not is kept, and named.
struct RemoveCopiesSheet: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let item: SkippedItem

    @State private var size: UInt64?
    @State private var working = false
    @State private var outcome: CopiesRemoved?
    @State private var problem: Problem?

    /// A sync one of whose vaults is open skipping what it cannot read.
    private var held: SyncMembership? { item.memberships.first { syncs.isSkipping($0.sync.sync.id) } }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Label {
                        Text(verbatim: FileNames.name(of: item.path)).font(.headline)
                    } icon: {
                        Image(systemName: "folder.badge.minus")
                    }
                } footer: {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(item.memberships) { membership in
                            Text(
                                "Nothing happens to it in \(syncs.name(of: membership.sync.sync.settings.hubLocationId)), the first folder of “\(membership.sync.sync.settings.name)”."
                            )
                        }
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
                            Text("Kept, because it is not shown to be the same in the first folder: \(path)")
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityIdentifier("skip.copies.done")
                } else {
                    if let held {
                        Section {
                            SkippingNotice(syncId: held.sync.sync.id, what: "The copies cannot be removed now.")
                        }
                    }
                    Section {
                        Button(role: .destructive) {
                            remove()
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: title)
                                Text(
                                    "Each copy is checked against the original first. These are deleted, not moved to trash: the point is the space."
                                )
                                .font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                        .disabled(working || held != nil)
                        .accessibilityIdentifier("skip.copies.remove")
                    }
                }
            }
            .overlay { if working { ProgressView().controlSize(.large) } }
            .navigationTitle("Remove Copies")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: outcome == nil ? .cancellationAction : .confirmationAction) {
                    Button(outcome == nil ? "Cancel" : "Done") { dismiss() }
                        .accessibilityIdentifier("skip.copies.close")
                }
            }
            .problemAlert($problem)
            .task {
                size = try? await app.core.measure(locationId: item.locationId, paths: [item.path]).bytes
            }
        }
        .accessibilityIdentifier("skip.copies")
    }

    private var title: String {
        guard let size, size > 0 else { return String(localized: "Remove the Copies") }
        return String(localized: "Remove the Copies and Free \(SyncFormat.bytes(size))")
    }

    private func summary(_ outcome: CopiesRemoved) -> String {
        if outcome.removed == 0 { return String(localized: "No copies were removed.") }
        return SyncFormat.inflected(
            "^[\(outcome.removed) copy](inflect: true) removed, \(SyncFormat.bytes(outcome.freed)) freed.")
    }

    private func remove() {
        working = true
        Task {
            defer { working = false }
            do {
                var all = CopiesRemoved(removed: 0, freed: 0, kept: [])
                for membership in item.memberships {
                    let done = try await app.core.removeSkippedCopies(
                        syncId: membership.sync.sync.id, pairId: membership.pairId, path: membership.path)
                    all = CopiesRemoved(
                        removed: all.removed + done.removed, freed: all.freed + done.freed, kept: all.kept + done.kept)
                }
                outcome = all
                await syncs.refresh()
            } catch {
                problem = Problem(FerryError.from(error))
            }
        }
    }
}
