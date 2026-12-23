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
        .environment(\.browseSetup, BrowseSetup(addConnection: { session.present(.addConnection) }))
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
