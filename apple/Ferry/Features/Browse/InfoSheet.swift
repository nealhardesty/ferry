import FerryCore
import SwiftUI

/// Get Info (SPEC §17.1): size, dates, kind, the full path with copy, and
/// a checksum on request.
struct InfoSheet: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    let item: BrowseItem

    @State private var measured: SelectionSize?
    /// A share's own space (SPEC §8.11).
    @State private var space: StorageUsage?
    @State private var checksum: String?
    @State private var checksumError: FerryError?
    @State private var hashing = false

    private var fullPath: String {
        services.locationName(item.locationId) + "/" + item.path
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        FileIcon(item: item, side: 56)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: item.name)
                                .font(.headline)
                                .textSelection(.enabled)
                            Text(FileKind(item).name)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
                Section {
                    if item.isShare {
                        // Not added up: a share can hold millions of files,
                        // and the server says how much room it has.
                        if let used = space?.used {
                            LabeledContent("Used") { Text(verbatim: FileFormat.size(used)) }
                        }
                        if let free = space?.available {
                            LabeledContent("Available") { Text(verbatim: FileFormat.size(free)) }
                                .accessibilityIdentifier("info.share.available")
                        }
                    } else if item.kind == .folder {
                        LabeledContent("Size") {
                            if let measured {
                                Text(verbatim: FileFormat.size(measured.bytes))
                            } else {
                                ProgressView()
                            }
                        }
                        if let measured {
                            LabeledContent("Contains") {
                                Text(
                                    "\(Int(measured.files)) files, \(Int(measured.folders > 0 ? measured.folders - 1 : 0)) folders"
                                )
                            }
                        }
                    } else {
                        LabeledContent("Size") { Text(verbatim: FileFormat.size(item.size)) }
                    }
                    if item.modifiedMs != nil {
                        LabeledContent("Modified") { Text(verbatim: FileFormat.when(item.modifiedMs)) }
                    }
                    LabeledContent("Location") { Text(verbatim: services.locationName(item.locationId)) }
                    if item.isDamaged {
                        LabeledContent("Condition") {
                            Label("Damaged", systemImage: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                        }
                        .accessibilityIdentifier("info.damaged")
                        Text("This file was cut short and cannot be opened. It can be renamed or deleted.")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                    if let cloud = item.cloud, item.kind != .folder {
                        LabeledContent("iCloud") {
                            Text(verbatim: cloud.shown?.label ?? String(localized: "On this device and in iCloud"))
                        }
                        .accessibilityIdentifier("info.cloud")
                        // iCloud's own reason, when it could not move the file.
                        if let reason = cloud.error {
                            Text(verbatim: reason).font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                    if item.readOnly {
                        LabeledContent("Access") { Text("Read only") }
                    }
                    if let mark = item.mark {
                        LabeledContent("Sync") { Text(ItemMarkView(mark: mark).label) }
                    }
                }
                if let location = services.location(item.locationId) {
                    let place = PlaceWhere.of(location, inside: item.path)
                    Section("Where it is") {
                        Label {
                            Text(verbatim: place.sentence)
                        } icon: {
                            Image(systemName: place.symbol)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("info.where")
                        ShowInFilesButton(location: location, inside: item.path)
                    }
                }
                Section("Path") {
                    Text(verbatim: fullPath)
                        .font(.callout.monospaced())
                        .textSelection(.enabled)
                    Button {
                        UIPasteboard.general.string = fullPath
                    } label: {
                        Label("Copy Path", systemImage: "doc.on.clipboard")
                    }
                    .accessibilityIdentifier("info.copy-path")
                }
                // A link or a Google document has no bytes to add up.
                if item.kind == .file {
                    Section("Checksum") {
                        if let checksum {
                            Text(verbatim: checksum)
                                .font(.footnote.monospaced())
                                .textSelection(.enabled)
                                .accessibilityIdentifier("info.checksum")
                        } else if hashing {
                            ProgressView()
                        } else {
                            Button("Calculate") { hash() }
                                .accessibilityIdentifier("info.checksum.calculate")
                        }
                        if let checksumError {
                            Text(checksumError.headline).foregroundStyle(.secondary)
                            ErrorDetails(error: checksumError)
                        }
                    }
                }
            }
            .navigationTitle("Info")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("info.done")
                }
            }
            .task {
                guard item.kind == .folder else { return }
                if item.isShare {
                    space = try? await services.core.locationUsage(id: item.locationId, path: item.path)
                    return
                }
                measured = try? await services.core.measure(locationId: item.locationId, paths: [item.path])
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func hash() {
        hashing = true
        Task {
            defer { hashing = false }
            do {
                checksum = try await services.core.checksum(locationId: item.locationId, path: item.path)
                checksumError = nil
            } catch let error as FerryError {
                checksumError = error
            } catch {
                checksumError = .unexpected(error)
            }
        }
    }
}

extension BrowseItem: @retroactive Identifiable {
    public var id: String { "\(locationId):\(path)" }
}
