import FerryCore
import SwiftUI

/// Everything the setup screens put around the whole app, applied once at
/// the root:
///
/// - the `SetupSession` in the environment, started when the core runs;
/// - the sheets any screen asks for (`setup.present(.createVault(…))`);
/// - Welcome, on a first launch (SPEC §22.3);
/// - the app lock's screen and the privacy screen, above every sheet
///   (SPEC §14.3);
/// - the theme and accent colour from Settings (SPEC §18);
/// - what Browse asks of the vault screens: the unlock sheet (`\.vaultGate`)
///   and Add Connection (`\.browseSetup`).
struct SetupChrome: ViewModifier {
    @Environment(AppModel.self) private var model
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var session: SetupSession?

        func session(for core: any CoreClient) -> SetupSession {
            if let session { return session }
            // Over the stand-in core, the device's services are stand-ins
            // too: no Face ID prompt, no network, no Keychain. A release
            // build has neither.
            #if DEBUG
                let services: SetupServices = core is PreviewCore ? .preview() : .live()
            #else
                let services = SetupServices.live()
            #endif
            let made = SetupSession(core: core, services: services)
            session = made
            return made
        }
    }

    func body(content: Content) -> some View {
        let session = holder.session(for: model.core)
        Chrome(session: session, running: model.coreState == .running) { content }
    }

    private struct Chrome<Content: View>: View {
        @Bindable var session: SetupSession
        let running: Bool
        @ViewBuilder var content: Content
        @Environment(\.scenePhase) private var scenePhase
        @Environment(AppModel.self) private var model

        /// The lock has not been decided yet. Not while the core has failed
        /// to start: what it says then must be readable.
        private var undecided: Bool {
            if case .failed = model.coreState { return false }
            return !session.appLock.hasStarted
        }

        var body: some View {
            content
                .setupBridge(session)
                .setupSheets($session.sheet)
                .fullScreenCover(isPresented: $session.showsWelcome) {
                    WelcomeView(session: session)
                        .environment(session)
                        .tint(session.settings.accent)
                        .preferredColorScheme(session.settings.colourScheme)
                }
                .environment(session)
                .tint(session.settings.accent)
                .preferredColorScheme(session.settings.colourScheme)
                // Also while the core starts and until the lock is decided:
                // a locked app never shows a frame of what it guards.
                .curtain(
                    isDrawn: session.appLock.isLocked || session.appLock.isShielded || undecided
                ) {
                    LockScreenView(model: session.appLock)
                        .tint(session.settings.accent)
                        .preferredColorScheme(session.settings.colourScheme)
                }
                .task(id: running) {
                    guard running else { return }
                    let launch = SetupLaunch.fromProcess()
                    await session.start(launch: launch)
                    if let route = launch.settings {
                        model.settingsPath = [route]
                        model.showsSettings = true
                    }
                }
                .onChange(of: scenePhase) { _, phase in
                    Task { await session.appLock.scenePhaseChanged(to: phase) }
                }
        }
    }
}
