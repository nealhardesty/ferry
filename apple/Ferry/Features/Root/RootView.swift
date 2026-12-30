import FerryCore
import SwiftUI

/// The top of the app (SPEC §16.1): the window's panes (`WindowView`), and
/// what is presented over them.
struct RootView: View {
    @Environment(AppModel.self) private var model
    /// This window's panes: each window has its own.
    @State private var deck = PaneDeck()

    var body: some View {
        @Bindable var model = model
        Group {
            switch model.coreState {
            case .starting, .running:
                WindowView()
            case .failed(let error):
                CoreFailureView(error: error)
            }
        }
        .sheet(isPresented: $model.showsSettings) {
            SettingsView()
        }
        // A repository's screens, over everything else.
        .modifier(GitPresenter())
        .modifier(SyncStripAnnouncer())
        // The syncs: the session, and the app's hooks (time zone, run what
        // is due at launch and on coming forward). Inside the app lock.
        .modifier(SyncsHost())
        // Opens the location a setup screen asks for, in Browse.
        .modifier(SetupOpenRequests())
        // Browse's services, and what it presents over the whole app: the
        // viewer, Transfers, a name clash, the unlock sheet.
        .modifier(BrowseHost())
        // The setup screens' session and sheets, Welcome, the app lock, and
        // what Browse asks of them. Outside the others, so that every sheet inherits it.
        .modifier(SetupChrome())
        // The repositories, for the setup sheets too: Add Location clones
        // and Settings signs in.
        .modifier(GitHost())
        // How long a finger was down, for the rows that also have a menu.
        .watchesPresses()
        .environment(deck)
    }
}

/// Syncs as a place: the list, in a stack whose path the pane holds, so
/// that the sidebar and a link can say which sync it shows.
struct SyncsPlace: View {
    @Environment(\.isShortPane) private var isShortPane
    @Bindable var pane: BrowsePane

    var body: some View {
        NavigationStack(path: $pane.syncPath) {
            SyncsView()
                .modifier(ShortList())
                .navigationTitle(Text(Place.syncs.title))
                .navigationBarTitleDisplayMode(isShortPane ? .inline : .automatic)
                .toolbar { SidebarToolbarItem() }
        }
    }
}

struct RecentsPlace: View {
    @Environment(\.isShortPane) private var isShortPane
    var body: some View {
        NavigationStack {
            RecentsView()
                .modifier(ShortList())
                .navigationTitle(Text(Place.recents.title))
                .navigationBarTitleDisplayMode(isShortPane ? .inline : .automatic)
                .toolbar { SidebarToolbarItem() }
        }
    }
}

/// The way into Settings from the iPad's sidebar. Where there is a tab bar
/// instead, Settings is in it (`WindowView`).
struct SettingsButton: ToolbarContent {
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
