import FerryCore
import Observation
import SwiftUI

/// The three places of the app (SPEC §16.1): a tab bar on iPhone, a sidebar
/// on iPad.
enum Place: String, CaseIterable, Identifiable, Sendable {
    case browse
    case syncs
    case recents

    var id: String { rawValue }

    var title: LocalizedStringResource {
        switch self {
        case .browse: "Browse"
        case .syncs: "Syncs"
        case .recents: "Recents"
        }
    }

    var symbol: String {
        switch self {
        case .browse: "folder"
        case .syncs: "arrow.triangle.2.circlepath"
        case .recents: "clock"
        }
    }
}

/// Where the core is in its life, as the interface shows it.
enum CoreState: Equatable, Sendable {
    /// Not yet started, or starting.
    case starting
    /// Running: every screen works.
    case running
    /// Could not start. The whole app shows why (SPEC §16.4, "Error").
    case failed(FerryError)
}

/// What the app was asked to show at launch. Used by `make ios-screenshot`
/// and the interface tests; a person never sets these.
struct LaunchOptions: Equatable, Sendable {
    /// A screen to open straight away.
    enum Screen: String, Sendable {
        case settings
        case about
        case diagnostics
    }

    var screen: Screen?

    static let none = LaunchOptions(screen: nil)

    /// Reads `-FerryOpen <screen>` from the launch arguments.
    static func fromProcess() -> LaunchOptions {
        let name = LaunchArguments.string("FerryOpen")
        return LaunchOptions(screen: name.flatMap(Screen.init(rawValue:)))
    }
}

/// The app's state above any one screen: the core, and where the user is.
///
/// Feature screens take what they need from here through the environment:
///
///     @Environment(AppModel.self) private var model
///
/// and call the core through `model.core`, never through a global.
@MainActor
@Observable
final class AppModel {
    /// The core, or its stand-in in previews and tests.
    let core: any CoreClient
    /// The build the app linked. Known without a running core.
    let build: BuildInfo

    private(set) var coreState: CoreState = .starting
    /// The device's circumstances as the core last heard them.
    private(set) var environment: DeviceEnvironment?

    /// The selected place.
    var place: Place = .browse
    /// A screen has hidden the tab bar (selecting, a slideshow). The
    /// status strip docked above the bar goes with it: left enabled, it
    /// lies unseen over the bar of actions and takes its taps.
    var tabBarHidden = false
    /// Whether Settings is showing, and which screen inside it.
    var settingsPath: [SettingsRoute] = []
    var showsSettings = false

    private var eventTask: Task<Void, Never>?

    init(core: any CoreClient, launch: LaunchOptions = .none) {
        self.core = core
        self.build = core.build
        switch launch.screen {
        case .settings:
            showsSettings = true
        case .about:
            showsSettings = true
            settingsPath = [.about]
        case .diagnostics:
            showsSettings = true
            settingsPath = [.diagnostics]
        case nil:
            break
        }
    }

    /// Starts the core and begins following its events. Safe to call again:
    /// after a failure it tries once more.
    func start() async {
        if coreState == .running { return }
        coreState = .starting
        do {
            try await core.start()
            follow(core.events())
            coreState = .running
        } catch let error as FerryError {
            coreState = .failed(error)
        } catch {
            coreState = .failed(.unexpected(error))
        }
    }

    /// Drives the model from the one event stream (ARCHITECTURE §5.2).
    private func follow(_ events: AsyncStream<Event>) {
        eventTask?.cancel()
        eventTask = Task { [weak self] in
            for await event in events {
                self?.apply(event)
            }
        }
    }

    private func apply(_ event: Event) {
        switch event {
        case .environmentChanged(let environment):
            self.environment = environment
        case .stopped:
            coreState = .starting
        default:
            // Screens that care about an event subscribe through EventHub.
            break
        }
    }
}
