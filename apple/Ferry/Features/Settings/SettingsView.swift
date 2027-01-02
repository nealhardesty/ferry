import FerryCore
import SwiftUI

/// The screens inside Settings, and the setup screens that are pushed from
/// anywhere: one location, one connection, one vault.
enum SettingsRoute: Hashable, Sendable {
    case about
    case diagnostics
    case places
    case vaults
    case vault(Int64)
    case connection(Int64)
    case location(Int64)
    case appearance
    case security
    case files
    case handbook
    case notifications
    case backgroundRuns
    case quickSync
    case git
    case backup
    case restoreLeft
}

/// The screen a route names.
struct SettingsRouteView: View {
    @Environment(SetupSession.self) private var setup
    let route: SettingsRoute

    var body: some View {
        switch route {
        case .about: AboutView()
        case .diagnostics: DiagnosticsView()
        case .places: PlacesView()
        case .git: GitSettingsView()
        case .backup: BackupView(session: setup)
        case .restoreLeft: RestoreLeftView()
        case .quickSync: QuickSyncSettingsView()
        case .vaults: VaultsView()
        case .vault(let id): VaultDetailView(session: setup, vaultId: id)
        case .connection(let id): ConnectionDetailView(connectionId: id)
        case .location(let id): LocationDetailView(locationId: id)
        case .appearance: AppearanceSettingsView()
        case .security: SecuritySettingsView()
        case .files: FilesSettingsView()
        case .notifications: NotificationSettingsView()
        case .backgroundRuns: BackgroundRunsView()
        case .handbook: HandbookView()
        }
    }
}

/// Settings (SPEC §18). Every value lives in the core's database; the groups
/// for syncs and sharing arrive with those features.
struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var deviceName = ""

    var body: some View {
        @Bindable var model = model
        NavigationStack(path: $model.settingsPath) {
            Form {
                Section {
                    NavigationLink(value: SettingsRoute.places) {
                        row(
                            "Locations", "externaldrive", .blue,
                            detail: Text(verbatim: "\(setup.storageLocations.count)"))
                    }
                    .accessibilityIdentifier("settings.places")
                    NavigationLink(value: SettingsRoute.vaults) {
                        row("Vaults", "lock.shield", .green, detail: Text(verbatim: "\(setup.vaults.count)"))
                    }
                    .accessibilityIdentifier("settings.vaults")
                    NavigationLink(value: SettingsRoute.quickSync) {
                        row("One-Tap Sync", "arrow.triangle.2.circlepath", .teal)
                    }
                    .accessibilityIdentifier("settings.quicksync")
                    NavigationLink(value: SettingsRoute.git) {
                        row("Git and GitHub", "arrow.triangle.branch", .orange)
                    }
                    .accessibilityIdentifier("settings.git")
                }

                Section {
                    TextField(text: $deviceName, prompt: Text(verbatim: UIDevice.current.name)) {
                        Text("Device name")
                    }
                    .submitLabel(.done)
                    .onSubmit { saveDeviceName() }
                    .accessibilityIdentifier("settings.device-name")
                } header: {
                    Text("This device")
                } footer: {
                    Text("Used to name conflict copies, so you can tell which device a file came from.")
                }

                Section {
                    NavigationLink(value: SettingsRoute.appearance) {
                        row("Appearance", "paintbrush", .purple)
                    }
                    .accessibilityIdentifier("settings.appearance")
                    NavigationLink(value: SettingsRoute.security) {
                        row(
                            "Security", "lock", .red,
                            detail: setup.appLock.isEnabled ? Text("App Lock on") : Text("App Lock off"))
                    }
                    .accessibilityIdentifier("settings.security")
                    NavigationLink(value: SettingsRoute.files) {
                        row("Files and Transfers", "arrow.up.arrow.down", .orange)
                    }
                    .accessibilityIdentifier("settings.files")
                    NavigationLink(value: SettingsRoute.notifications) {
                        row("Notifications", "bell.badge", .pink)
                    }
                    .accessibilityIdentifier("settings.notifications")
                }

                Section {
                    NavigationLink(value: SettingsRoute.backup) {
                        row(
                            "Backup", "externaldrive.badge.timemachine", .indigo,
                            detail: setup.restoreTasks.isEmpty
                                ? nil : Text("\(setup.restoreTasks.count) left to do"))
                    }
                    .accessibilityIdentifier("settings.backup")
                }

                Section {
                    NavigationLink(value: SettingsRoute.handbook) {
                        row("Help", "book", .teal)
                    }
                    .accessibilityIdentifier("settings.handbook")
                    NavigationLink(value: SettingsRoute.diagnostics) {
                        row("Diagnostics", "stethoscope", .gray)
                    }
                    .accessibilityIdentifier("settings.diagnostics")
                    NavigationLink(value: SettingsRoute.about) {
                        row("About Ferry", "info.circle", .gray)
                    }
                    .accessibilityIdentifier("settings.about")
                }

                if let error = setup.settings.error {
                    Section {
                        ProblemRow(problem: Problem(error))
                    }
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") {
                        saveDeviceName()
                        dismiss()
                    }
                    .accessibilityIdentifier("settings.done")
                }
            }
            .setupDestinations()
            .onAppear { deviceName = setup.settings.value(.deviceName) ?? "" }
            .onChange(of: setup.settings.loaded) { _, _ in
                deviceName = setup.settings.value(.deviceName) ?? ""
            }
        }
    }

    private func row(
        _ title: LocalizedStringResource, _ symbol: String, _ tint: Color, detail: Text? = nil
    ) -> some View {
        HStack(spacing: 12) {
            SymbolBadge(symbol: symbol, tint: tint, size: 28)
            Text(title)
            Spacer()
            if let detail {
                detail.foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func saveDeviceName() {
        let trimmed = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)
        let wanted: String? = trimmed.isEmpty ? nil : trimmed
        guard wanted != setup.settings.value(.deviceName) else { return }
        Task { await setup.settings.set(.deviceName, to: wanted) }
    }
}

#if DEBUG
    #Preview {
        SetupPreview { _ in SettingsView() }
    }
#endif
