import FerryCore
import SwiftUI

/// A zip opened as a read-only folder (SPEC §9.1, §22.1): its entries are
/// listed from the index at the end of the file, and nothing is unpacked
/// until Extract is asked for.
struct ArchiveScreen: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    let ref: ArchiveRef

    @State private var entries: [ArchiveEntry]?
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
                                    pane.push(.archive(ArchiveRef(archive: ref.archive, inner: entry.path, title: entry.name)))
                                } label: {
                                    row(entry)
                                }
                                .buttonStyle(.plain)
                            } else {
                                row(entry)
                            }
                        }
                    } footer: {
                        Text("A zip is read-only. Extract it to open or change what is inside.")
                    }
                }
                .listStyle(.plain)
                .overlay {
                    if entries.isEmpty { ContentUnavailableView("Empty Archive", systemImage: "doc.zipper") }
                }
            } else if let failure {
                if failure.isNotBuilt {
                    ContentUnavailableView {
                        Label("Looking inside a zip is not built yet", systemImage: "doc.zipper")
                    } description: {
                        Text("Extract it to see what it holds.")
                        ErrorDetails(error: failure)
                    } actions: {
                        Button("Extract") { extract() }
                            .buttonStyle(.borderedProminent)
                    }
                } else {
                    ErrorState(title: "Could not open “\(ref.title)”", error: failure) {
                        Task { await load() }
                    }
                }
            } else {
                LoadingState()
            }
        }
        .navigationTitle(Text(verbatim: ref.title))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    extract()
                } label: {
                    Label("Extract All", systemImage: "shippingbox")
                }
                .disabled(extracting)
                .accessibilityIdentifier("archive.extract")
            }
        }
        .task { await load() }
        .accessibilityIdentifier("archive.screen")
    }

    private func row(_ entry: ArchiveEntry) -> some View {
        HStack(spacing: 12) {
            KindIcon(kind: entry.isFolder ? .folder : FileKind(extension: FileNames.extension(of: entry.name)), side: 36)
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
            entries = try await services.core.listArchive(archive: ref.archive, inner: ref.inner)
                .sorted { ($0.isFolder ? 0 : 1, $0.name.lowercased()) < ($1.isFolder ? 0 : 1, $1.name.lowercased()) }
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
