import FerryCore
import SwiftUI
import UniformTypeIdentifiers

/// Puts up the setup sheets from wherever a screen is: the root of the app,
/// or inside Settings, which is itself a sheet.
///
///     .setupSheets($sheet)
struct SetupSheets: ViewModifier {
    @Environment(SetupSession.self) private var setup
    @Binding var sheet: SetupSheet?
    @State private var problem: Problem?
    /// A location just added whose folder turned out to hold a vault.
    @State private var foundVault: LocationRecord?

    func body(content: Content) -> some View {
        content
            .paneSheet(item: presented, isForm: true) { sheet in
                view(for: sheet)
                    .environment(setup)
            }
            .fileImporter(isPresented: picksFolder, allowedContentTypes: [.folder]) { result in
                guard case .success(let url) = result else { return }
                Task {
                    do {
                        await lookForVault(in: try await setup.addPickedFolder(url))
                    } catch {
                        problem = Problem(
                            "Ferry could not open that folder.",
                            advice: "Choose it again, or choose another.", error: FerryError.from(error))
                    }
                }
            }
            .problemAlert($problem)
            .alert(
                "This folder holds a Cryptomator vault",
                isPresented: Binding(get: { foundVault != nil }, set: { if !$0 { foundVault = nil } }),
                presenting: foundVault
            ) { location in
                Button("Add Existing Vault") { sheet = .addVault(locationId: location.id) }
                Button("Not Now", role: .cancel) {}
            } message: { location in
                Text("\(location.name) was added as a location. Ferry can also open the vault inside it.")
            }
    }

    /// Every sheet but the folder picker, which is the system's own.
    private var presented: Binding<SetupSheet?> {
        Binding(
            get: { sheet == .addFolder ? nil : sheet },
            set: { sheet = $0 })
    }

    private var picksFolder: Binding<Bool> {
        Binding(get: { sheet == .addFolder }, set: { if !$0, sheet == .addFolder { sheet = nil } })
    }

    @ViewBuilder
    private func view(for sheet: SetupSheet) -> some View {
        switch sheet {
        case .addConnection:
            AddConnectionView { location in
                Task { await lookForVault(in: location) }
            }
        case .addFolder:
            EmptyView()
        case .unlock(let vaultId):
            UnlockVaultView(session: setup, vaultId: vaultId)
        case .createVault(let locationId):
            CreateVaultView(session: setup, locationId: locationId)
        case .addVault(let locationId):
            AddVaultView(session: setup, locationId: locationId)
        case .vault(let vaultId):
            SheetStack { VaultDetailView(session: setup, vaultId: vaultId) }
        case .places:
            SheetStack { PlacesView() }
        case .signIn(let connectionId):
            ConnectionSignInSheet(connectionId: connectionId)
        case .restore(let file):
            RestoreView(session: setup, file: file)
        case .driveSetup:
            SheetStack {
                DriveSetupView(session: setup) { location in
                    self.sheet = nil
                    Task { await lookForVault(in: location) }
                }
            }
        }
    }

    /// A folder or server that was just added may hold a vault: offer it
    /// (SPEC §10.3).
    private func lookForVault(in location: LocationRecord) async {
        guard (try? await setup.core.detectVault(locationId: location.id)) == .cryptomator else { return }
        foundVault = location
    }
}

/// A navigation stack for a sheet, with Done and the setup screens'
/// destinations.
struct SheetStack<Content: View>: View {
    @Environment(\.dismiss) private var dismiss
    @ViewBuilder let content: () -> Content

    var body: some View {
        NavigationStack {
            content()
                .setupDestinations()
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { dismiss() }
                            .accessibilityIdentifier("sheet.done")
                    }
                }
        }
    }
}

extension View {
    /// Presents the setup sheet named by `sheet`.
    func setupSheets(_ sheet: Binding<SetupSheet?>) -> some View {
        modifier(SetupSheets(sheet: sheet))
    }

    /// The setup screens that are pushed: one location, one connection, one
    /// vault, the vault list. Put on the root of a `NavigationStack`.
    func setupDestinations() -> some View {
        modifier(SetupDestinations())
    }
}

private struct SetupDestinations: ViewModifier {
    @Environment(SetupSession.self) private var setup

    func body(content: Content) -> some View {
        content.navigationDestination(for: SettingsRoute.self) { route in
            SettingsRouteView(route: route)
        }
    }
}
