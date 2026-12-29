import FerryCore
import SwiftUI

/// A zip opened as a read-only folder (SPEC §9.1, §22.1): its entries are
/// listed from the index at the end of the file. A file inside is unpacked
/// alone when it is opened; the rest waits for Extract.
struct ArchiveScreen: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Environment(\.paneChrome) private var paneChrome
    let ref: ArchiveRef

    @State private var entries: [ArchiveEntry]?
    @State private var refused = 0
    @State private var failure: FerryError?
    @State private var extracting = false

    var body: some View {
        Group {
            if let entries {
                List {
                    Section {
                        ForEach(entries) { entry in
                            if entry.isFolder {
                                Button {
                                    pane.push(
                                        .archive(ArchiveRef(archive: ref.archive, inner: entry.path, title: entry.name))
                                    )
                                } label: {
                                    row(entry)
                                }
                                .buttonStyle(.plain)
                            } else {
                                Button {
                                    services.open(entry: entry, among: entries, in: ref.archive)
                                } label: {
                                    row(entry)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    } footer: {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("A zip is read-only. Extract it to change what is inside.")
                            if refused > 0 {
                                Text("^[\(refused) entry](inflect: true) skipped as unsafe.")
                                    .accessibilityIdentifier("archive.refused")
                            }
                        }
                    }
                }
                .listStyle(.plain)
                .overlay {
                    if entries.isEmpty { ContentUnavailableView("Empty Archive", systemImage: "doc.zipper") }
                }
            } else if let failure {
                ErrorState(title: "Could not open “\(ref.title)”", error: failure) {
                    Task { await load() }
                }
            } else {
                LoadingState()
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            // In an iPad pane there is no navigation bar (see `PaneChrome`).
            if paneChrome.inline {
                HStack(spacing: 16) {
                    SidebarButton()
                    Button {
                        if !pane.path.isEmpty { pane.path.removeLast() }
                    } label: {
                        Label("Back", systemImage: "chevron.backward").tapArea()
                    }
                    .accessibilityIdentifier("pane.back")
                    Text(verbatim: ref.title)
                        .font(.headline)
                        .lineLimit(1)
                        .accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 8)
                    extractButton
                }
                .labelStyle(.iconOnly)
                .imageScale(.large)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(.bar)
            }
        }
        .navigationTitle(Text(verbatim: ref.title))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { extractButton }
        }
        .task { await load() }
        .accessibilityIdentifier("archive.screen")
    }

    private var extractButton: some View {
        Button {
            extract()
        } label: {
            Label("Extract All", systemImage: "shippingbox")
        }
        .disabled(extracting)
        .accessibilityIdentifier("archive.extract")
    }

    private func row(_ entry: ArchiveEntry) -> some View {
        HStack(spacing: 12) {
            KindIcon(
                kind: entry.isFolder ? .folder : FileKind(extension: FileNames.extension(of: entry.name)), side: 36
            )
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: entry.name)
                if !entry.isFolder {
                    Text(verbatim: FileFormat.size(entry.size))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer()
            if entry.isFolder {
                Image(systemName: "chevron.forward")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    private func load() async {
        do {
            let listing = try await services.core.listArchive(archive: ref.archive, inner: ref.inner)
            entries = listing.entries.sorted {
                ($0.isFolder ? 0 : 1, $0.name.lowercased()) < ($1.isFolder ? 0 : 1, $1.name.lowercased())
            }
            refused = listing.refused
            failure = nil
        } catch let error as FerryError {
            failure = error
        } catch {
            failure = .unexpected(error)
        }
    }

    private func extract() {
        extracting = true
        Task {
            _ = try? await services.core.queueExtract(archive: ref.archive)
            services.showsTransfers = true
        }
    }
}
