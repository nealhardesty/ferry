import FerryCore
import SwiftUI

extension View {
    /// Supplies what Browse asks of the setup screens: the unlock sheet for
    /// a locked vault (`\.vaultGate`) and the way to add a connection
    /// (`\.browseSetup`). Both are declared by Browse; this is the one place
    /// the two meet.
    func setupBridge(_ session: SetupSession) -> some View {
        environment(
            \.vaultGate,
            VaultGate { location, done in
                AnyView(VaultGateUnlock(session: session, location: location, done: done))
            }
        )
        .environment(
            \.browseSetup,
            BrowseSetup(
                addConnection: { session.present(.addConnection) },
                newVault: { session.present(.createVault(locationId: nil)) }))
    }
}

/// The unlock screen, for a vault named by the location that is its inside.
private struct VaultGateUnlock: View {
    let session: SetupSession
    let location: LocationRecord
    let done: @MainActor () -> Void

    var body: some View {
        if let vaultId = location.vaultId {
            UnlockVaultView(session: session, vaultId: vaultId)
                .environment(session)
        } else {
            ContentUnavailableView("This is not a vault", systemImage: "lock.slash")
                .onAppear { done() }
        }
    }
}

/// Carries "open this location" from the setup screens to Browse: Welcome's
/// "Open It", a new vault's "Open Vault", a vault's "Open in Browse".
/// Applied inside `BrowseHost`, where Browse's services are.
struct SetupOpenRequests: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(SetupSession.self) private var setup
    @Environment(BrowseServices.self) private var browse

    private func open(_ location: LocationRecord) {
        setup.sheet = nil
        model.showsSettings = false
        browse.pane.place = .browse
        browse.pane.show(FolderRef(locationId: location.id, path: "", locationName: location.name))
    }

    func body(content: Content) -> some View {
        content.onChange(of: setup.openRequest) { _, wanted in
            guard let wanted else { return }
            setup.openRequest = nil
            if let location = setup.location(wanted) {
                open(location)
            } else {
                // A repository cloned into another place is a folder of it
                // to the core, which this session's list leaves out.
                Task {
                    let all = (try? await model.core.locations()) ?? []
                    if let location = all.first(where: { $0.id == wanted }) { open(location) }
                }
            }
        }
        // A folder of Ferry's own, picked in the system's picker: shown
        // where it already is, with one line saying why nothing was added.
        .alert(
            "Ferry already has this folder",
            isPresented: Binding(
                get: { setup.ownFolderPicked != nil }, set: { if !$0 { setup.ownFolderPicked = nil } }),
            presenting: setup.ownFolderPicked
        ) { picked in
            Button("Show It") {
                setup.sheet = nil
                model.showsSettings = false
                browse.pane.place = .browse
                browse.pane.show(
                    FolderRef(locationId: picked.locationId, path: picked.path, locationName: picked.locationName))
            }
            .accessibilityIdentifier("ownfolder.show")
            Button("OK", role: .cancel) {}
        } message: { picked in
            Text(
                "That folder is Ferry's own, and is already here as “\(picked.locationName)”. Nothing was added: a second copy of it could only sync while Ferry is open."
            )
        }
    }
}
