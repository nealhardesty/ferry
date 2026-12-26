import FerryCore
import SwiftUI

/// When a sync starts by itself (SPEC §5.3), as a section of its form:
/// when Ferry opens, when a file changes, on a schedule, and from
/// Shortcuts. Used by New Sync and by Edit Sync.
///
/// The footer is the honest part: on iOS a schedule is a request. The
/// system decides when Ferry may work while it is closed (SPEC §15.1).
struct SyncWhenSections: View {
    @Bindable var model: SyncFormModel
    /// The start of every control's identifier: `newsync` or `syncedit`.
    let prefix: String

    /// The schedule as the picker shows it: a kind, with the time of a
    /// daily one set beside it.
    private enum Choice: Hashable {
        case off
        case every(Int)
        case daily
    }

    private var choice: Binding<Choice> {
        Binding(
            get: {
                switch model.schedule {
                case .none: .off
                case .every(let minutes): .every(minutes)
                case .daily: .daily
                }
            },
            set: { chosen in
                switch chosen {
                case .off: model.schedule = .none
                case .every(let minutes): model.schedule = .every(minutes: minutes)
                // Nightly at two, until another time is chosen.
                case .daily: if !model.schedule.isDaily { model.schedule = .daily(hour: 2, minute: 0) }
                }
            })
    }

    /// The offered intervals, and the sync's own when it is another.
    private var intervals: [Int] {
        var all = SyncSchedule.intervals
        if case .every(let minutes) = model.schedule, !all.contains(minutes) { all.append(minutes) }
        return all.sorted()
    }

    var body: some View {
        Section {
            Toggle("Sync When Ferry Opens", isOn: $model.runsOnOpen)
                .accessibilityIdentifier("\(prefix).onopen")
            Toggle("Sync When Files Change", isOn: $model.runsOnChange)
                .accessibilityIdentifier("\(prefix).onchange")
            Picker("On a Schedule", selection: choice) {
                Text("Off").tag(Choice.off)
                ForEach(intervals, id: \.self) { minutes in
                    Text(verbatim: SyncScheduleWords.every(UInt32(minutes))).tag(Choice.every(minutes))
                }
                Text("Every Day at a Time").tag(Choice.daily)
            }
            .accessibilityIdentifier("\(prefix).schedule")
            if model.schedule.isDaily {
                DatePicker("At", selection: $model.dailyTime, displayedComponents: .hourAndMinute)
                    .accessibilityIdentifier("\(prefix).schedule.time")
            }
            Toggle("Run From Shortcuts’ “Run What Is Due”", isOn: $model.runsFromShortcuts)
                .accessibilityIdentifier("\(prefix).shortcuts")
        } header: {
            Text("When")
        } footer: {
            Text(Self.footer(model))
                .accessibilityIdentifier("\(prefix).when-footer")
        }

        if model.runsUnattended {
            Section {
                NotificationPermissionRow()
                HandbookLink(.nightly, title: "How to make a nightly run dependable")
            }
        }
    }

    /// What the chosen triggers mean on an iPhone, said before the sync is
    /// saved and not discovered afterwards.
    static func footer(_ model: SyncFormModel) -> String {
        var parts: [String] = []
        if model.schedule != .none {
            parts.append(
                String(
                    localized:
                        "iOS decides when Ferry may work while it is closed, usually at night on power: a schedule is a request, never to the minute. While Ferry is open it runs on time. A sync that is late says so, and why."
                ))
        }
        if model.runsOnChange {
            parts.append(
                String(
                    localized:
                        "A change is noticed while Ferry is open: a file saved in Ferry, or changed in one of its folders by another app. Changes made while Ferry is closed are found by the next run."
                ))
        }
        if model.runsFromShortcuts {
            parts.append(
                String(
                    localized:
                        "Run What Is Due, in the Shortcuts app, runs this sync whenever it is run: at a time you choose, or when the charger is connected."
                ))
        }
        if parts.isEmpty { parts.append(String(localized: "You can always run it yourself.")) }
        return parts.joined(separator: "\n\n")
    }
}

/// Whether Ferry may post notifications, as a row that asks at the moment
/// it matters (SPEC §22.3): when a sync is first given a trigger that runs
/// with nobody there. Never at first launch.
struct NotificationPermissionRow: View {
    @State private var access = NotificationAccess.shared

    var body: some View {
        Group {
            switch access.permission {
            case .notAsked:
                Button {
                    Task { await access.request() }
                } label: {
                    Label("Tell Me When a Run Is Late or Needs Me…", systemImage: "bell.badge")
                }
                .accessibilityIdentifier("notifications.ask")
            case .allowed:
                Label {
                    Text("Ferry tells you when a scheduled run is late, stops to ask, or fails.")
                        .font(.subheadline)
                } icon: {
                    Image(systemName: "bell")
                }
                .accessibilityIdentifier("notifications.allowed")
            case .denied:
                VStack(alignment: .leading, spacing: 6) {
                    Label {
                        Text(
                            "Notifications are off for Ferry, so a late or stopped run is shown only on its row here."
                        )
                        .font(.subheadline)
                    } icon: {
                        Image(systemName: "bell.slash")
                    }
                    OpenSettingsButton(title: "Open Ferry’s Settings")
                }
                .accessibilityIdentifier("notifications.denied")
            case nil:
                EmptyView()
            }
        }
        .task { await access.check() }
    }
}

/// The app's page in the system's Settings: where a refused permission is
/// granted after all.
struct OpenSettingsButton: View {
    @Environment(\.openURL) private var openURL
    let title: LocalizedStringResource

    var body: some View {
        Button {
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        } label: {
            Text(title)
        }
        .buttonStyle(.borderless)
        .accessibilityIdentifier("permission.open-settings")
    }
}

/// What the app knows of its permission to notify, for the screens.
@MainActor
@Observable
final class NotificationAccess {
    /// Asks at once what the permission is: a row that shows nothing
    /// until it knows is not on the screen, so it cannot be the one to ask
    /// (a `task` on a view that is not there never runs).
    static let shared: NotificationAccess = {
        let access = NotificationAccess(centre: AppRuntime.shared.notifications)
        Task { await access.check() }
        return access
    }()

    private let centre: any NotificationCentre
    /// `nil` until the system has been asked what it is.
    private(set) var permission: NotificationPermission?

    init(centre: any NotificationCentre) {
        self.centre = centre
    }

    func check() async {
        permission = await centre.permission()
    }

    /// Puts the system's question, once.
    func request() async {
        permission = await centre.request()
        // The overdue notices that could not be set before can be now.
        await AppRuntime.shared.notifier.refresh()
    }
}

/// The named-network condition (SPEC §5.4, §19.3): the Wi-Fi networks a
/// sync may run on. The network Ferry is on is offered when iOS lets Ferry
/// read its name, and a name can always be typed.
struct WifiNamesEditor: View {
    @Bindable var model: SyncFormModel
    @State private var access = WifiAccess.shared
    @State private var current: String?
    @State private var typed = ""

    static func summary(_ names: [String]) -> String {
        switch names.count {
        case 0: String(localized: "Any")
        case 1: names[0]
        default: SyncFormat.inflected("^[\(names.count) network](inflect: true)")
        }
    }

    var body: some View {
        Form {
            Section {
                ForEach(model.conditions.wifiNames, id: \.self) { name in
                    HStack {
                        Label {
                            Text(verbatim: name)
                        } icon: {
                            Image(systemName: "wifi")
                        }
                        Spacer()
                        Button(role: .destructive) {
                            model.removeWifiName(name)
                        } label: {
                            Label("Remove", systemImage: "minus.circle").labelStyle(.iconOnly)
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(Text("Remove \(name)"))
                        .accessibilityIdentifier("wifi.remove.\(name)")
                    }
                }
                if let current, !model.conditions.wifiNames.contains(current) {
                    Button {
                        model.addWifiName(current)
                    } label: {
                        Label("Add “\(current)”, the Network You Are On", systemImage: "plus.circle")
                    }
                    .accessibilityIdentifier("wifi.add-current")
                }
                HStack {
                    TextField("A network’s name", text: $typed)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .submitLabel(.done)
                        .onSubmit(addTyped)
                        .accessibilityIdentifier("wifi.name")
                    Button("Add", action: addTyped)
                        .disabled(typed.trimmingCharacters(in: .whitespaces).isEmpty)
                        .accessibilityIdentifier("wifi.add")
                }
            } header: {
                Text("Networks")
            } footer: {
                Text(
                    model.conditions.wifiNames.isEmpty
                        ? "With no network named, the sync runs on any Wi-Fi. A name is compared exactly, capitals and spaces included."
                        : "The sync starts by itself only on these networks. Run Now does not ask which network this is."
                )
            }

            Section {
                switch access.state {
                case .notAsked:
                    Text(
                        "iOS tells an app the name of the Wi-Fi network only if it may use your precise location. Ferry asks for that for this one purpose: to know which network it is on. It never records or sends where you are."
                    )
                    .font(.subheadline)
                    Button("Let Ferry Read the Wi-Fi Name…") {
                        Task {
                            _ = await access.request()
                            await readCurrent()
                        }
                    }
                    .accessibilityIdentifier("wifi.allow")
                case .allowed:
                    Label {
                        Text(
                            current.map { String(localized: "Ferry can read the network’s name. You are on “\($0)”.") }
                                ?? String(
                                    localized:
                                        "Ferry can read the network’s name. This device is not on Wi-Fi now, or the name is not available."
                                ))
                    } icon: {
                        Image(systemName: "checkmark.circle")
                    }
                    .font(.subheadline)
                    .accessibilityIdentifier("wifi.allowed")
                case .imprecise:
                    refused(
                        "Ferry cannot tell which Wi-Fi it is on: Precise Location is off for Ferry, and iOS withholds the name without it."
                    )
                case .denied:
                    refused(
                        "Ferry cannot tell which Wi-Fi it is on: Location is off for Ferry. A sync with named networks waits, and says “Waiting for one of its Wi-Fi networks”, until it is allowed."
                    )
                case .restricted:
                    Text(
                        "Ferry cannot tell which Wi-Fi it is on: this device does not let apps use Location. A sync with named networks will wait."
                    )
                    .font(.subheadline)
                    .accessibilityIdentifier("wifi.refused")
                }
            } header: {
                Text("Reading the name")
            } footer: {
                Text(
                    "Whether iOS gives Ferry the name while Ferry runs in the background has not been established: if it does not, a sync with named networks runs when Ferry is open. A Shortcuts automation that starts on joining a network needs no permission at all."
                )
            }

            Section {
                HandbookLink(.nightly, title: "Run a sync when you join a network, with Shortcuts")
            }
        }
        .navigationTitle("Wi-Fi Networks")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            access.check()
            await readCurrent()
        }
        .accessibilityIdentifier("wifi.editor")
    }

    @ViewBuilder
    private func refused(_ words: LocalizedStringResource) -> some View {
        Text(words).font(.subheadline).accessibilityIdentifier("wifi.refused")
        OpenSettingsButton(title: "Open Ferry’s Settings")
    }

    private func readCurrent() async {
        current = await access.currentName()
    }

    private func addTyped() {
        model.addWifiName(typed)
        typed = ""
    }
}
