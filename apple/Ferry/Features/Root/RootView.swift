import FerryCore
import SwiftUI

/// The top of the app (SPEC §16.1): three places, as a tab bar at the bottom
/// on iPhone and along the top on iPad.
struct RootView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        Group {
            switch model.coreState {
            case .starting, .running:
                TabView(selection: $model.place) {
                    ForEach(Place.allCases) { place in
                        Tab(value: place) {
                            if place == .browse {
                                // Browse brings its own navigation: a stack on
                                // iPhone, a sidebar and panes on iPad.
                                BrowseRoot()
                            } else {
                                NavigationStack {
                                    content(for: place)
                                        .navigationTitle(Text(place.title))
                                        .toolbar { SettingsButton() }
                                }
                            }
                        } label: {
                            Label {
                                Text(place.title)
                            } icon: {
                                Image(systemName: place.symbol)
                            }
                        }
                    }
                }
                // A tab bar everywhere: at the bottom on iPhone, along the
                // top on iPad. Never a sidebar of the three places: Browse
                // has the app's one sidebar (SPEC §16.1), and two side by
                // side is what 0.3.0 showed on iPad.
                .tabViewStyle(.tabBarOnly)
            case .failed(let error):
                CoreFailureView(error: error)
            }
        }
        .sheet(isPresented: $model.showsSettings) {
            SettingsView()
        }
        // The syncs: the session, and the app's hooks (time zone, run what
        // is due at launch and on coming forward). Inside the app lock.
        .modifier(SyncsHost())
        // Opens the location a setup screen asks for, in Browse.
        .modifier(SetupOpenRequests())
        // Browse's services, and what it presents over the whole app: the
        // viewer, Transfers, a name clash, the unlock sheet.
        .modifier(BrowseHost())
        // The setup screens' session and sheets, Welcome, the app lock, and
        // what Browse asks of them. Outermost, so that every sheet inherits it.
        .modifier(SetupChrome())
    }

    @ViewBuilder
    private func content(for place: Place) -> some View {
        switch place {
        case .browse: BrowseRoot()
        case .syncs: SyncsView()
        case .recents: RecentsView()
        }
    }
}

/// The way into Settings from every place.
private struct SettingsButton: ToolbarContent {
    @Environment(AppModel.self) private var model

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button {
                model.showsSettings = true
            } label: {
                Label("Settings", systemImage: "gearshape")
            }
            .accessibilityIdentifier("root.settings")
        }
    }
}

/// Shown instead of the app when the core cannot start (SPEC §16.4,
/// "Error"): what failed, what to do next, and the code under Details.
struct CoreFailureView: View {
    @Environment(AppModel.self) private var model
    let error: FerryError

    var body: some View {
        ContentUnavailableView {
            Label("Ferry could not start", systemImage: "exclamationmark.triangle")
        } description: {
            Text(error.headline)
            Text(error.advice)
            ErrorDetails(error: error)
        } actions: {
            Button("Try Again") {
                Task { await model.start() }
            }
            .buttonStyle(.borderedProminent)
        }
        .accessibilityIdentifier("root.failure")
    }
}

#if DEBUG
    #Preview("Running") {
        RootView().environment(AppModel(core: PreviewCore()))
    }
#endif

#if DEBUG
    #Preview("Core failed") {
        CoreFailureView(
            error: .Permission(
                detail: ErrorDetail(
                    code: "core.folder.support", retryable: false,
                    path: "/var/mobile/Library/Application Support", message: "Operation not permitted"))
        )
        .environment(AppModel(core: PreviewCore()))
    }
#endif
