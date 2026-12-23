import FerryCore
import SwiftUI

/// Add Connection (SPEC §16.2): choose a kind, fill its form, test, and the
/// first location on it is made. A folder on this device is offered first,
/// since it needs no server at all.
struct AddConnectionView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var picksFolder = false
    @State private var problem: Problem?
    /// Called when a location has been added, with it.
    var onAdded: (LocationRecord) -> Void = { _ in }

    private static let kinds: [ConnectionKind] = [.smb, .s3, .webDav, .googleDrive]

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Button {
                        picksFolder = true
                    } label: {
                        KindRow(
                            symbol: "folder", tint: .blue, title: "A Folder on This Device",
                            blurb: "Any folder in Files: another app's, iCloud Drive, a USB drive.")
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("connection.kind.folder")
                } header: {
                    Text("On this device")
                }

                Section {
                    ForEach(Self.kinds, id: \.self) { kind in
                        NavigationLink(value: kind) {
                            KindRow(
                                symbol: kind.symbol, tint: tint(kind), title: kind.title, blurb: kind.blurb,
                                note: setup.isBuilt(kind) ? nil : "Arrives in a later build")
                        }
                        .accessibilityIdentifier("connection.kind.\(identifier(kind))")
                    }
                } header: {
                    Text("Servers and cloud storage")
                } footer: {
                    Text("Passwords and keys are kept in this device's Keychain and nowhere else.")
                }

                Section {
                    HandbookLink(.connections)
                }
            }
            .navigationTitle("Add Location")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("connection.add.cancel")
                }
            }
            .navigationDestination(for: ConnectionKind.self) { kind in
                if kind == .googleDrive {
                    DriveSetupView(session: setup) { location in
                        onAdded(location)
                        dismiss()
                    }
                } else {
                    ConnectionFormView(model: ConnectionFormModel(session: setup, kind: kind)) { _, location in
                        if let location { onAdded(location) }
                        dismiss()
                    }
                }
            }
            .fileImporter(isPresented: $picksFolder, allowedContentTypes: [.folder]) { result in
                switch result {
                case .success(let url):
                    Task {
                        do {
                            let location = try await setup.addPickedFolder(url)
                            onAdded(location)
                            dismiss()
                        } catch {
                            problem = Problem(FerryError.from(error))
                        }
                    }
                case .failure:
                    break
                }
            }
            .problemAlert($problem)
        }
    }

    private func tint(_ kind: ConnectionKind) -> Color {
        switch kind {
        case .smb: .indigo
        case .s3: .orange
        case .webDav: .teal
        case .googleDrive: .green
        }
    }

    private func identifier(_ kind: ConnectionKind) -> String {
        switch kind {
        case .smb: "smb"
        case .s3: "s3"
        case .webDav: "webdav"
        case .googleDrive: "drive"
        }
    }
}

/// One kind of place in the Add Location list.
private struct KindRow: View {
    let symbol: String
    let tint: Color
    let title: LocalizedStringResource
    let blurb: LocalizedStringResource
    var note: LocalizedStringResource?

    var body: some View {
        HStack(spacing: 12) {
            SymbolBadge(symbol: symbol, tint: tint, size: 36)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .foregroundStyle(.primary)
                Text(blurb)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if let note {
                    Text(note)
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.secondary)
                }
            }
        }
        .padding(.vertical, 2)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

#if DEBUG
    #Preview {
        SetupPreview { _ in AddConnectionView() }
    }
#endif
