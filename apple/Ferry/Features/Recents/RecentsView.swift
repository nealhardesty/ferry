import FerryCore
import SwiftUI

/// Recents (SPEC §16.2): recently opened files and visited folders.
/// Places inside a vault are never listed here (ARCHITECTURE §9.7).
struct RecentsView: View {
    @Environment(BrowsePane.self) private var pane
    @Environment(BrowseServices.self) private var services

    @State private var recents: [RecentPlace] = []
    @State private var loaded = false
    @State private var failure: FerryError?
    @State private var missing: RecentPlace?

    private var files: [RecentPlace] { recents.filter { !$0.isFolder } }
    private var folders: [RecentPlace] { recents.filter(\.isFolder) }

    var body: some View {
        Group {
            if let failure, recents.isEmpty {
                ErrorState(title: "Could not read Recents", error: failure) {
                    Task { await load() }
                }
            } else if recents.isEmpty, loaded {
                EmptyPlace(
                    title: "Nothing recent", symbol: "clock",
                    message: "Files you open and folders you visit will be listed here."
                )
                .accessibilityIdentifier("recents.empty")
            } else {
                List {
                    section("Files", files)
                    section("Folders", folders)
                }
                .listStyle(.insetGrouped)
                .accessibilityIdentifier("recents.list")
            }
        }
        .toolbar {
            if !recents.isEmpty {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Clear") {
                        Task {
                            try? await services.core.clearRecents()
                            await load()
                        }
                    }
                    .accessibilityIdentifier("recents.clear")
                }
            }
        }
        .alert(
            "That is no longer there", isPresented: Binding(get: { missing != nil }, set: { if !$0 { missing = nil } }),
            presenting: missing
        ) { place in
            Button("Remove from Recents") { Task { await remove(place) } }
            Button("Cancel", role: .cancel) {}
        } message: { place in
            Text(verbatim: services.describe(locationId: place.locationId, path: place.path))
        }
        .refreshable { await load() }
        .task { await load() }
    }

    @ViewBuilder
    private func section(_ title: LocalizedStringResource, _ places: [RecentPlace]) -> some View {
        if !places.isEmpty {
            Section {
                ForEach(places, id: \.self) { place in
                    Button {
                        open(place)
                    } label: {
                        HStack(spacing: 12) {
                            KindIcon(
                                kind: place.isFolder
                                    ? .folder : FileKind(extension: FileNames.extension(of: place.path)),
                                side: 36
                            )
                            .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: name(place))
                                    .foregroundStyle(.primary)
                                Text(
                                    verbatim:
                                        "\(services.describe(locationId: place.locationId, path: FileNames.parent(of: place.path))) · \(when(place))"
                                )
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                            }
                        }
                        .contentShape(.rect)
                        .accessibilityElement(children: .combine)
                    }
                    .buttonStyle(.plain)
                    .swipeActions {
                        Button(role: .destructive) {
                            Task { await remove(place) }
                        } label: {
                            Label("Remove", systemImage: "xmark")
                        }
                    }
                    .accessibilityIdentifier("recents.item.\(name(place))")
                }
            } header: {
                Text(title)
            }
        }
    }

    private func name(_ place: RecentPlace) -> String {
        place.path.isEmpty ? services.locationName(place.locationId) : FileNames.name(of: place.path)
    }

    private func when(_ place: RecentPlace) -> String {
        FileFormat.date(place.openedMs)?.formatted(.relative(presentation: .named)) ?? ""
    }

    private func load() async {
        do {
            recents = try await services.core.recents(folders: nil, limit: 30)
            failure = nil
        } catch let error as FerryError {
            failure = error
        } catch {
            failure = .unexpected(error)
        }
        loaded = true
    }

    private func remove(_ place: RecentPlace) async {
        _ = try? await services.core.removeRecent(locationId: place.locationId, path: place.path)
        await load()
    }

    private func open(_ place: RecentPlace) {
        if place.isFolder {
            pane.show(services.ref(ItemPlace(locationId: place.locationId, path: place.path)))
            pane.place = .browse
            return
        }
        Task {
            do {
                let entry = try await services.core.stat(locationId: place.locationId, path: place.path)
                let item = LiveBrowse.item(entry, locationId: place.locationId)
                services.open(item, among: [item], in: pane)
            } catch {
                // Only a file that is gone is offered for removal. A server
                // that is not answering, or a locked vault, says so and
                // offers its own next step.
                let error = FerryError.from(error)
                if error.kind() == .notFound {
                    missing = place
                } else {
                    services.problem = Problem(
                        error, title: "Could not open “\(FileNames.name(of: place.path))”", in: place.locationId,
                        retry: { open(place) })
                }
            }
        }
    }
}

#if DEBUG
    #Preview {
        NavigationStack { RecentsView().navigationTitle("Recents") }
            .browsePreview()
    }
#endif
