import SwiftUI

/// The app's entry point.
///
/// One `AppModel` is made here and handed to every scene. It owns the
/// connection to the Rust core (ARCHITECTURE §9); views never reach the core
/// any other way, which is what lets them run in previews and tests against
/// a stand-in.
@main
struct FerryApp: App {
    @UIApplicationDelegateAdaptor(FerryAppDelegate.self) private var delegate
    /// The process's one model (`AppRuntime`): made before any scene, so
    /// that a launch with no window (a background task) has it too.
    @State private var model = AppRuntime.shared.model

    init() {
        // A copy of a backup that an ended Ferry left among the temporary files.
        // At once: a backup opened from another app is copied there next.
        BackupMaker.sweep()
        #if DEBUG
            LaunchArguments.leaveReceipt()
        #endif
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .task { await model.start() }
                // Links (SPEC §21.3): the Live Activity's tap, a shortcut,
                // a link somebody was sent. The router holds the place
                // until the app is unlocked and its screens exist.
                .onOpenURL { url in
                    if let destination = FerryLink.destination(for: url) { AppRouter.shared.go(destination) }
                }
                #if DEBUG
                    // `-FerryOpenURL <link>`: a link as another app would
                    // open it, for the interface tests, which cannot tap
                    // one in another app. A person never sets it.
                    .task {
                        if let link = LaunchArguments.string("FerryOpenURL").flatMap(URL.init(string:)),
                            let destination = FerryLink.destination(for: link)
                        {
                            AppRouter.shared.go(destination)
                        }
                    }
                #endif
        }
    }
}
