import FerryCore
import SwiftUI

/// Locations, connections and vaults in one list, to manage them: the
/// counterpart of Browse home's Locations (SPEC §16.2), reached from
/// Settings.
struct PlacesView: View {
    @Environment(SetupSession.self) private var setup
    @State private var sheet: SetupSheet?

    private var device: [LocationRecord] { setup.locations.filter { $0.kind == .device || $0.kind == .iCloud } }
    private var remote: [LocationRecord] { setup.locations.filter { $0.kind == .remote } }

    var body: some View {
        List {
            if let error = setup.loadError {
                Section { ProblemRow(problem: Problem(error)) }
            }
            if setup.loaded, setup.locations.isEmpty, setup.connections.isEmpty {
                Section {
                    ContentUnavailableView {
                        Label("No locations yet", systemImage: "externaldrive.badge.plus")
                    } description: {
                        Text("A location is anywhere your files live: a folder on this device, a server, a bucket.")
                    } actions: {
                        Button("Add Location") { sheet = .addConnection }
                            .buttonStyle(.borderedProminent)
                            .accessibilityIdentifier("places.empty.add")
                    }
                }
                .listRowBackground(Color.clear)
            }

            if !device.isEmpty {
                Section("On this device") {
                    ForEach(device, id: \.id) { location in row(location) }
                }
            }
            if !remote.isEmpty {
                Section("Servers and Accounts") {
                    ForEach(remote, id: \.id) { location in row(location) }
                }
            }

            Section {
                NavigationLink(value: SettingsRoute.vaults) {
                    HStack {
                        Label("Vaults", systemImage: "lock.shield")
                        Spacer()
                        Text(vaultSummary)
                            .foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("places.vaults")
            }

            if !setup.connections.isEmpty {
                Section {
                    ForEach(setup.connections, id: \.id) { connection in
                        NavigationLink(value: SettingsRoute.connection(connection.id)) {
                            HStack(spacing: 12) {
                                SymbolBadge(symbol: connection.kind.symbol, tint: .indigo)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: connection.name)
                                    Text(verbatim: connection.summary)
                                        .font(.subheadline)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                    ConnectionStateLabel(state: connection.state, connection: connection)
                                }
                            }
                            .accessibilityElement(children: .combine)
                        }
                        .accessibilityIdentifier("places.connection.\(connection.name)")
                        .connectionActions(connection)
                        .linkRow()
                    }
                } header: {
                    Text("Connections")
                } footer: {
                    Text("A connection is a server or an account. Each location above is a folder on one.")
                }
            }
        }
        .navigationTitle("Locations")
        // The time a connection last answered changes without an event.
        .task {
            await setup.refresh()
            await setup.checkUnknownConnections()
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button {
                        sheet = .addConnection
                    } label: {
                        Label("Add Location", systemImage: "externaldrive.badge.plus")
                    }
                    .accessibilityIdentifier("places.add.location")
                    Divider()
                    Button {
                        sheet = .createVault(locationId: nil)
                    } label: {
                        Label("New Vault", systemImage: "lock.shield")
                    }
                    .accessibilityIdentifier("places.add.vault")
                    Button {
                        sheet = .addVault(locationId: nil)
                    } label: {
                        Label("Add Existing Vault", systemImage: "tray.and.arrow.down")
                    }
                } label: {
                    Label("Add", systemImage: "plus")
                }
                .accessibilityIdentifier("places.add")
            }
        }
        .refreshable { await setup.refresh() }
        .setupSheets($sheet)
    }

    private func row(_ location: LocationRecord) -> some View {
        let connection = setup.connection(location.connectionId)
        let lost = setup.lostFolders.contains(location.id)
        return NavigationLink(value: SettingsRoute.location(location.id)) {
            HStack(spacing: 12) {
                SymbolBadge(
                    symbol: location.symbol(connection: connection), tint: location.kind == .device ? .blue : .indigo)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: location.name)
                    if lost {
                        Label("Needs to be chosen again", systemImage: "exclamationmark.triangle")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    } else if let connection {
                        HStack(spacing: 6) {
                            Text(verbatim: connection.name)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                            if connection.state != .ok {
                                ConnectionStateLabel(state: connection.state, connection: connection)
                            }
                        }
                        .lineLimit(1)
                    } else if setup.vault(storedIn: location.id) != nil {
                        Text("A vault's encrypted files")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    } else if let caption = location.deviceCaption {
                        Text(verbatim: caption)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .accessibilityElement(children: .combine)
        }
        .accessibilityIdentifier("places.location.\(location.name)")
        .locationActions(location, vaultId: location.vaultId)
        .linkRow()
    }

    private var vaultSummary: LocalizedStringResource {
        let open = setup.vaults.filter(\.unlocked).count
        if setup.vaults.isEmpty { return "None" }
        return open == 0 ? "\(setup.vaults.count), all locked" : "\(setup.vaults.count), \(open) unlocked"
    }
}

#if DEBUG
    #Preview("Populated") {
        SetupPreview { _ in
            NavigationStack { PlacesView().setupDestinations() }
        }
    }
#endif

#if DEBUG
    #Preview("Empty") {
        SetupPreview(scenario: .fresh) { _ in
            NavigationStack { PlacesView().setupDestinations() }
        }
    }
#endif
