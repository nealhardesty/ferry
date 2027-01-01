import FerryCore
import SwiftUI

/// Recents (SPEC §16.2): recently opened files and visited folders.
/// Places inside a vault are never listed here (ARCHITECTURE §9.7).
struct RecentsView: View {
    @Environment(BrowsePane.self) private var pane
    @Environment(BrowseServices.self) private var services

    @State private var recents: [RecentPlace] = []
    /// Documents begun and not finished (SPEC §22.10).
    @State private var underWay: [ReadingUnderWay] = []
    @State private var loaded = false
    /// Whether Keep recents is on: off, the core lists nothing.
    @State private var isKept = true
    /// How often it was read: only the last answer counts.
    @State private var reads = 0
    @State private var failure: FerryError?
    @State private var missing: RecentPlace?

    private var isEmpty: Bool { recents.isEmpty && underWay.isEmpty }
    private var files: [RecentPlace] { recents.filter { !$0.isFolder } }
    private var folders: [RecentPlace] { recents.filter(\.isFolder) }

    var body: some View {
        Group {
            if let failure, isEmpty {
                ErrorState(title: "Could not read Recents", error: failure) {
                    Task { await load() }
                }
            } else if isEmpty, loaded {
                EmptyPlace(
                    title: "Nothing recent", symbol: "clock",
                    message: isKept
                        ? "Files you open and folders you visit will be listed here."
                        : "Keep recents is switched off in Settings, under Files and Transfers."
                )
                .accessibilityIdentifier("recents.empty")
            } else {
                List {
                    continueReading
                    section("Files", files)
                    section("Folders", folders)
                }
                .listStyle(.insetGrouped)
                .accessibilityIdentifier("recents.list")
            }
        }
        .toolbar {
            if !isEmpty {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Clear") {
                        Task {
                            try? await services.core.clearRecents()
                            PDFScanStore.clear()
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
        // It stays under a file that is opened from it.
        .onChange(of: pane.viewer == nil) { _, isClosed in if isClosed { Task { await load() } } }
        .onChange(of: ReadingPicturesNews.shared.version) { Task { await load() } }
    }

    @ViewBuilder
    private var continueReading: some View {
        if !underWay.isEmpty {
            Section("Continue Reading") {
                ForEach(underWay, id: \.self) { one in
                    Button {
                        open(
                            RecentPlace(
                                locationId: one.locationId, path: one.path, isFolder: false, openedMs: one.readMs))
                    } label: {
                        ReadingUnderWayRow(
                            one: one,
                            location: services.describe(
                                locationId: one.locationId, path: FileNames.parent(of: one.path)))
                    }
                    .showsInFolder(ItemPlace(locationId: one.locationId, path: one.path), in: pane, services)
                    .accessibilityHint(Text("Opens it at this page"))
                    .swipeActions {
                        Button(role: .destructive) {
                            Task { await putAway(one) }
                        } label: {
                            Label("Remove", systemImage: "xmark")
                        }
                    }
                    .accessibilityIdentifier("reading.item.\(FileNames.name(of: one.path))")
                }
            }
        }
    }

    private func putAway(_ one: ReadingUnderWay) async {
        try? await services.core.removeReadingUnderWay(locationId: one.locationId, path: one.path)
        await load()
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
                    .showsInFolder(
                        place.isFolder ? nil : ItemPlace(locationId: place.locationId, path: place.path), in: pane,
                        services
                    )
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
        reads += 1
        let mine = reads
        do {
            let found = try await services.core.recents(folders: nil, limit: 30)
            let begun = try await services.core.readingUnderWay(limit: ReadingPictures.listed)
            let kept = (try? await services.core.settingJSON(key: SettingKey.recentsEnabled.name)) != "false"
            guard mine == reads else { return }
            isKept = kept
            (recents, underWay) = (found, begun)
            let places = underWay.map { ItemPlace(locationId: $0.locationId, path: $0.path) }
            await ReadingPictures.forget(but: places)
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
        try? await services.core.removeReadingUnderWay(locationId: place.locationId, path: place.path)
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
                try await services.open(ItemPlace(locationId: place.locationId, path: place.path), in: pane)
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
