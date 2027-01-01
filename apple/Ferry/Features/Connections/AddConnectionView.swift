import FerryCore
import SwiftUI

/// Add Connection (SPEC §16.2): choose a kind, fill its form, test, and the
/// first location on it is made. Servers found on the network are offered
/// first (SPEC §8.3): one tap opens the form with the address filled in.
/// Then a folder on this device, which needs no server at all.
struct AddConnectionView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var picksFolder = false
    @State private var problem: Problem?
    @State private var finder: ServerFinderModel?
    @State private var found: DiscoveredServer?
    /// Called when a location has been added, with it.
    var onAdded: (LocationRecord) -> Void = { _ in }

    private static let kinds: [ConnectionKind] = [.smb, .ssh, .s3, .webDav, .googleDrive]

    var body: some View {
        NavigationStack {
            List {
                if let finder {
                    Section {
                        FoundServers(model: finder, prefix: "connection.add", saysKind: true) { server in
                            found = server
                        }
                    } header: {
                        Text("On this network")
                    } footer: {
                        FoundServersFooter(model: finder)
                    }
                }

                Section {
                    Button {
                        picksFolder = true
                    } label: {
                        KindRow(
                            symbol: "folder", tint: .blue, title: "A Folder from Files",
                            blurb: "Any folder in Files: another app's, iCloud Drive, a USB drive.",
                            note: setup.ownFolderIsMissing
                                ? nil
                                : "\(SetupSession.ownFolderName) › Ferry is already in Ferry. A folder from Files syncs only while Ferry is open."
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("connection.kind.folder")
                    WholePlaceRows { location in
                        onAdded(location)
                        dismiss()
                    }
                    // Ferry's own folder, taken out of the list on purpose
                    // at some time: one tap brings it back.
                    if setup.ownFolderIsMissing {
                        Button {
                            Task {
                                do {
                                    let location = try await setup.addOwnFolder()
                                    onAdded(location)
                                    dismiss()
                                } catch {
                                    problem = Problem(FerryError.from(error))
                                }
                            }
                        } label: {
                            KindRow(
                                symbol: DeviceFolderName.isPad ? "ipad" : "iphone", tint: .blue,
                                title: "\(SetupSession.ownLocationName)",
                                blurb:
                                    "In the Files app under Ferry. The one folder here Ferry can sync with the app closed."
                            )
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("connection.kind.own")
                    }
                    // Ferry's own folder in iCloud Drive (SPEC §8.2): no
                    // picking, and offered once.
                    if setup.iCloudFolder == nil {
                        Button {
                            Task {
                                do {
                                    let location = try await setup.addICloudFolder()
                                    onAdded(location)
                                    dismiss()
                                } catch {
                                    problem = Problem(
                                        "Ferry could not reach iCloud Drive.",
                                        advice:
                                            "Check that this device is signed in to iCloud and that iCloud Drive is on, then try again.",
                                        error: FerryError.from(error))
                                }
                            }
                        } label: {
                            KindRow(
                                symbol: "icloud", tint: .cyan, title: "Ferry in iCloud Drive",
                                blurb:
                                    "Ferry's folder in iCloud Drive. It appears in the Files app and on your other devices.",
                                note: setup.iCloudAvailable
                                    ? nil : "Sign in to iCloud in Settings and turn on iCloud Drive to use this.")
                        }
                        .buttonStyle(.plain)
                        .disabled(!setup.iCloudAvailable)
                        .accessibilityIdentifier("connection.kind.icloud")
                    }
                } header: {
                    Text("On this device")
                }

                Section {
                    ForEach(Self.kinds, id: \.self) { kind in
                        NavigationLink(value: kind) {
                            KindRow(
                                symbol: kind.symbol, tint: tint(kind), title: kind.title, blurb: kind.blurb,
                                note: setup.isBuilt(kind) ? nil : "Not available yet")
                        }
                        .accessibilityIdentifier("connection.kind.\(identifier(kind))")
                    }
                } header: {
                    Text("Servers and Accounts")
                } footer: {
                    Text("Passwords and keys are kept in this device's Keychain and nowhere else.")
                }

                Section("Git") {
                    NavigationLink(value: AddRepositoryRoute()) {
                        KindRow(
                            symbol: "arrow.triangle.branch", tint: .orange, title: "Git Repository",
                            blurb: "Clone one from GitHub, or from any address that starts with https.")
                    }
                    .accessibilityIdentifier("connection.kind.git")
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
            .onAppear {
                if finder == nil {
                    finder = ServerFinderModel(discovery: setup.services.discovery, defaults: setup.services.defaults)
                }
                finder?.appear()
            }
            .onDisappear { finder?.stop() }
            .navigationDestination(item: $found) { server in
                ConnectionFormView(model: formModel(for: server)) { _, location in
                    if let location { onAdded(location) }
                    dismiss()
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
            .navigationDestination(for: AddRepositoryRoute.self) { _ in
                AddRepositoryView { locationId in
                    Task {
                        await setup.refresh()
                        dismiss()
                        setup.openRequest = locationId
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

    /// The form of its kind with a found server's name and address filled in.
    private func formModel(for server: DiscoveredServer) -> ConnectionFormModel {
        let model = ConnectionFormModel(session: setup, kind: server.kind)
        model.use(server)
        model.begin()
        return model
    }

    private func tint(_ kind: ConnectionKind) -> Color {
        switch kind {
        case .smb: .indigo
        case .s3: .orange
        case .webDav: .teal
        case .googleDrive: .green
        case .ssh: .gray
        }
    }

    private func identifier(_ kind: ConnectionKind) -> String {
        switch kind {
        case .smb: "smb"
        case .s3: "s3"
        case .webDav: "webdav"
        case .googleDrive: "drive"
        case .ssh: "ssh"
        }
    }
}

/// The way from Add Location to Add Repository.
private struct AddRepositoryRoute: Hashable {}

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
