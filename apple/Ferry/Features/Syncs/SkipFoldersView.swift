import FerryCore
import SwiftUI

/// New Sync's Skip Folders (SPEC §6.15, §16.2): the folders of the first
/// folder, each with a switch, all on. One that is switched off is skipped
/// from the start: a `.syncignore` goes into it when the sync is made, and
/// not before, so leaving New Sync leaves nothing behind.
struct SkipFoldersView: View {
    @Environment(AppModel.self) private var app
    @Environment(SyncsSession.self) private var syncs
    let model: SyncFormModel
    let folder: PickerFolder

    @State private var folders: [BrowseItem] = []
    /// Those with a `.syncignore` that skips them already.
    @State private var already: Set<String> = []
    @State private var more = false
    @State private var loaded = false
    @State private var failure: FerryError?

    /// As many folders as one screen lists. The rest can be skipped from
    /// Browse once the sync is there.
    private static let limit: UInt32 = 1000

    var body: some View {
        Group {
            if let failure {
                ErrorState(title: "Could not open “\(title)”", error: failure) { Task { await load() } }
            } else if !loaded {
                LoadingState()
            } else if folders.isEmpty {
                ContentUnavailableView(
                    "No folders here", systemImage: "folder",
                    description: Text("Only folders can be skipped before the first run. Use a filter for files."))
            } else {
                list
            }
        }
        .navigationTitle(Text(verbatim: folder.path.isEmpty ? String(localized: "Skip Folders") : title))
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .accessibilityIdentifier("skipfolders")
    }

    private var title: String {
        folder.path.isEmpty ? syncs.name(of: folder.location.id) : FileNames.name(of: folder.path)
    }

    private var list: some View {
        List {
            Section {
                ForEach(folders, id: \.path) { item in
                    HStack(spacing: 8) {
                        NavigationLink(
                            value: NewSyncRoute.skip(PickerFolder(location: folder.location, path: item.path))
                        ) {
                            Label {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: item.name)
                                    if let note = note(item.path) {
                                        Text(note).font(.footnote).foregroundStyle(.secondary)
                                    }
                                }
                            } icon: {
                                Image(systemName: FileKind(item).symbol)
                            }
                        }
                        .accessibilityIdentifier("skipfolders.open.\(item.name)")
                        Toggle(isOn: isSynced(item.path)) { Text("Sync “\(item.name)”") }
                            .labelsHidden()
                            .fixedSize()
                            .disabled(already.contains(item.path) || model.skippedAbove(item.path) != nil)
                            .accessibilityIdentifier("skipfolders.sync.\(item.name)")
                    }
                }
            } header: {
                Text("Synced")
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text(
                        "A folder that is off gets a .syncignore file when the sync starts, and is not synced. Delete that file, or choose Sync This Again, to sync the folder later."
                    )
                    if more { Text("Only the first \(Int(Self.limit)) items are listed.") }
                }
            }
        }
    }

    private func isSynced(_ path: String) -> Binding<Bool> {
        Binding(
            get: { !already.contains(path) && !model.skipped.contains(path) && model.skippedAbove(path) == nil },
            set: { model.setSkipped(path, !$0) })
    }

    private func note(_ path: String) -> LocalizedStringResource? {
        if already.contains(path) { return "Has a .syncignore file that skips it" }
        let inside = model.skipped.count { $0.hasPrefix(path + "/") }
        return inside > 0 ? "^[\(inside) folder](inflect: true) in it skipped" : nil
    }

    private func load() async {
        do {
            let page = try await app.core.browse(
                request: BrowseRequest(
                    locationId: folder.location.id, path: folder.path, sort: nil, showHidden: nil, mode: .refresh,
                    offset: 0, limit: Self.limit))
            folders = page.items.filter { $0.kind == .folder }
            more = page.items.count >= Int(Self.limit)
            failure = nil
            loaded = true
            // Not waited for: one question for each folder.
            let found = try? await app.core.alreadySkipped(
                locationId: folder.location.id, folders: folders.map(\.path))
            already = Set(found ?? [])
        } catch {
            failure = FerryError.from(error)
            loaded = true
        }
    }
}
