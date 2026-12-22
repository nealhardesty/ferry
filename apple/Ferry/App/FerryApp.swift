import SwiftUI

/// The app's entry point.
///
/// One `AppModel` is made here and handed to every scene. It owns the
/// connection to the Rust core (ARCHITECTURE §9); views never reach the core
/// any other way, which is what lets them run in previews and tests against
/// a stand-in.
@main
struct FerryApp: App {
    @State private var model = AppModel(core: LiveCore(), launch: .fromProcess())

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .task { await model.start() }
        }
    }
}
