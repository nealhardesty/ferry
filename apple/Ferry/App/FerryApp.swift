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
    @State private var model = AppModel(core: FerryApp.core(), launch: .fromProcess())

    /// The real core. A debug build launched with `-FerryPreviewCore YES`
    /// runs over the stand-in and its sample files instead: that is how the
    /// interface tests and the screenshots see every screen with no store.
    /// So does the app when it is only the host of the unit tests, which
    /// start a real core of their own on the same database: two at once
    /// made that test fail with "database is locked".
    private static func core() -> any CoreClient {
        #if DEBUG
            let hostsUnitTests = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
            if hostsUnitTests || LaunchArguments.bool("FerryPreviewCore") { return PreviewCore() }
            FreshStart.applyIfAsked()
        #endif
        return LiveCore()
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .task { await model.start() }
        }
    }
}
