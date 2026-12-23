import FerryCore
import SwiftUI

/// A binding to one setting: reading shows the value in force, writing sends
/// the change to the core.
@MainActor
func binding<Value>(_ store: SettingsStore, _ key: SettingKey<Value>) -> Binding<Value> {
    Binding(
        get: { store.value(key) },
        set: { value in Task { await store.set(key, to: value) } })
}

/// Appearance (SPEC §18).
struct AppearanceSettingsView: View {
    @Environment(SetupSession.self) private var setup

    var body: some View {
        let settings = setup.settings
        Form {
            Section {
                Picker("Theme", selection: binding(settings, .theme)) {
                    Text("Follow the system").tag("system")
                    Text("Light").tag("light")
                    Text("Dark").tag("dark")
                }
                .accessibilityIdentifier("settings.appearance.theme")
                Picker("Accent colour", selection: binding(settings, .accentColour)) {
                    Text("The system's").tag(String?.none)
                    ForEach(AccentChoice.allCases) { choice in
                        Label {
                            Text(choice.title)
                        } icon: {
                            Image(systemName: "circle.fill")
                                .foregroundStyle(choice.colour)
                        }
                        .tag(Optional(choice.rawValue))
                    }
                }
                .accessibilityIdentifier("settings.appearance.accent")
            }

            Section {
                Picker("Default view", selection: binding(settings, .defaultView)) {
                    Text("List").tag("list")
                    Text("Icons").tag("icons")
                    Text("Tree").tag("tree")
                }
                .accessibilityIdentifier("settings.appearance.view")
                Picker("Icon size", selection: binding(settings, .iconSize)) {
                    Text("Small").tag("small")
                    Text("Medium").tag("medium")
                    Text("Large").tag("large")
                }
                Toggle("Folders first", isOn: binding(settings, .foldersFirst))
                    .accessibilityIdentifier("settings.appearance.folders-first")
                Toggle("Show hidden files", isOn: binding(settings, .showHidden))
                    .accessibilityIdentifier("settings.appearance.hidden")
            } header: {
                Text("Folders")
            } footer: {
                Text("What a folder starts with. Each folder remembers the view you choose for it.")
            }

            Section {
                Toggle("Embellishments", isOn: binding(settings, .embellishments))
                    .accessibilityIdentifier("settings.appearance.embellishments")
            } footer: {
                Text(
                    "The small boat, and other touches that carry no information. Motion always follows Reduce Motion.")
            }
        }
        .navigationTitle("Appearance")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// The accent colours offered. The setting holds the name (SPEC §18).
enum AccentChoice: String, CaseIterable, Identifiable, Sendable {
    case blue, indigo, purple, pink, red, orange, yellow, green, mint, teal, brown

    var id: String { rawValue }

    var colour: Color {
        switch self {
        case .blue: .blue
        case .indigo: .indigo
        case .purple: .purple
        case .pink: .pink
        case .red: .red
        case .orange: .orange
        case .yellow: .yellow
        case .green: .green
        case .mint: .mint
        case .teal: .teal
        case .brown: .brown
        }
    }

    var title: LocalizedStringResource {
        switch self {
        case .blue: "Blue"
        case .indigo: "Indigo"
        case .purple: "Purple"
        case .pink: "Pink"
        case .red: "Red"
        case .orange: "Orange"
        case .yellow: "Yellow"
        case .green: "Green"
        case .mint: "Mint"
        case .teal: "Teal"
        case .brown: "Brown"
        }
    }
}

extension SettingsStore {
    /// The theme as SwiftUI wants it. `nil`: follow the system.
    var colourScheme: ColorScheme? {
        switch value(.theme) {
        case "light": .light
        case "dark": .dark
        default: nil
        }
    }

    /// The accent colour. `nil`: the system's.
    var accent: Color? {
        value(.accentColour).flatMap(AccentChoice.init(rawValue:))?.colour
    }
}

/// Security (SPEC §14.3, §18): the app lock, and when vaults lock.
struct SecuritySettingsView: View {
    @Environment(SetupSession.self) private var setup
    @State private var notice: LocalizedStringResource?
    @State private var locked: UInt32?

    private static let delays = [0, 60, 300, 900]
    private static let vaultDelays = [60, 300, 600, 1800, 3600]

    var body: some View {
        let settings = setup.settings
        let lock = setup.appLock
        Form {
            Section {
                Toggle(
                    isOn: Binding(
                        get: { lock.isEnabled },
                        set: { wanted in Task { await setAppLock(wanted) } })
                ) {
                    Text("App lock")
                    Text("Ask for \(Text(lock.biometry.name)) to open Ferry")
                }
                .accessibilityIdentifier("settings.security.app-lock")
                if lock.isEnabled {
                    Picker("Lock after", selection: binding(settings, .appLockAfterSecs)) {
                        ForEach(Self.delays, id: \.self) { seconds in
                            Text(delay(seconds)).tag(seconds)
                        }
                    }
                    .accessibilityIdentifier("settings.security.app-lock-after")
                    LabeledContent("If \(Text(lock.biometry.name)) fails") {
                        Text("Device passcode")
                    }
                }
                if let notice {
                    Label {
                        Text(notice)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle")
                    }
                    .font(.subheadline)
                    .accessibilityIdentifier("settings.security.notice")
                }
            } header: {
                Text("App lock")
            } footer: {
                Text(
                    "The app lock guards what is on screen. When it applies, every vault locks and Ferry's picture in the app switcher is blanked. A PIN of Ferry's own, in place of the device passcode, arrives in a later build."
                )
            }

            Section {
                Picker("Lock vaults after", selection: binding(settings, .vaultLockAfterSecs)) {
                    ForEach(Self.vaultDelays, id: \.self) { seconds in
                        Text(verbatim: VaultWords.lockAfter(UInt32(seconds))).tag(seconds)
                    }
                }
                .accessibilityIdentifier("settings.security.vault-lock-after")
                Button {
                    Task {
                        locked = try? await setup.core.lockAllVaults()
                        await setup.refresh()
                    }
                } label: {
                    Label("Lock All Vaults Now", systemImage: "lock.fill")
                }
                .disabled(!setup.vaults.contains(where: \.unlocked))
                .accessibilityIdentifier("settings.security.lock-all")
            } header: {
                Text("Vaults")
            } footer: {
                if let locked {
                    Text("^[\(locked) vault](inflect: true) locked.")
                } else {
                    Text("How long a vault stays unlocked without use. A vault can have a time of its own.")
                }
            }

            Section {
                HandbookLink(.appLock)
            }
        }
        .navigationTitle("Security")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func delay(_ seconds: Int) -> LocalizedStringResource {
        seconds == 0 ? "Immediately" : "\(VaultWords.lockAfter(UInt32(seconds)))"
    }

    private func setAppLock(_ wanted: Bool) async {
        notice = nil
        switch await setup.appLock.setEnabled(wanted) {
        case .success, .cancelled:
            break
        case .unavailable:
            notice =
                "This device has no passcode. Set one in the Settings app first: the app lock needs something to ask for."
        case .failed:
            notice = "That was not accepted, so nothing was changed."
        }
    }
}

/// Files and transfers (SPEC §18): transfers at once, recents, thumbnails.
struct FilesSettingsView: View {
    @Environment(SetupSession.self) private var setup

    private static let askChoices: [Int?] = [nil, 50, 100, 500, 1024].map { $0.map { $0 * 1024 * 1024 } }
    private static let cacheChoices = [100, 250, 500, 1024, 2048].map { $0 * 1024 * 1024 }

    var body: some View {
        let settings = setup.settings
        Form {
            Section {
                Stepper(value: binding(settings, .transfersOnWifi), in: 1...8) {
                    LabeledContent("On Wi-Fi") { Text(verbatim: "\(settings.value(.transfersOnWifi))") }
                }
                .accessibilityIdentifier("settings.files.wifi")
                Stepper(value: binding(settings, .transfersOnMobile), in: 1...4) {
                    LabeledContent("On mobile data") { Text(verbatim: "\(settings.value(.transfersOnMobile))") }
                }
                .accessibilityIdentifier("settings.files.mobile")
                Picker("Ask before large transfers on mobile data", selection: binding(settings, .askAboveOnMobile)) {
                    ForEach(Self.askChoices, id: \.self) { bytes in
                        if let bytes {
                            Text("Above \(Int64(bytes).formatted(.byteCount(style: .file)))").tag(Optional(bytes))
                        } else {
                            Text("Never ask").tag(Int?.none)
                        }
                    }
                }
            } header: {
                Text("Transfers at once")
            }

            Section {
                Toggle("Keep recents", isOn: binding(settings, .recentsEnabled))
                    .accessibilityIdentifier("settings.files.recents")
                if settings.value(.recentsEnabled) {
                    Stepper(value: binding(settings, .recentFiles), in: 5...100, step: 5) {
                        LabeledContent("Files") { Text(verbatim: "\(settings.value(.recentFiles))") }
                    }
                    Stepper(value: binding(settings, .recentFolders), in: 5...50, step: 5) {
                        LabeledContent("Folders") { Text(verbatim: "\(settings.value(.recentFolders))") }
                    }
                }
            } header: {
                Text("Recents")
            } footer: {
                Text("Nothing inside a vault is ever kept in Recents.")
            }

            Section {
                Picker("Remote thumbnails", selection: binding(settings, .remoteThumbnails)) {
                    Text("On Wi-Fi only").tag("wifi")
                    Text("Always").tag("always")
                    Text("Never").tag("never")
                }
                Picker("Cache size", selection: binding(settings, .thumbnailCacheBytes)) {
                    ForEach(Self.cacheChoices, id: \.self) { bytes in
                        Text(Int64(bytes), format: .byteCount(style: .file)).tag(bytes)
                    }
                }
            } header: {
                Text("Thumbnails")
            } footer: {
                Text("Thumbnails of files in a vault are kept in memory only, never on disk.")
            }

            Section {
                Toggle("Show storage locations", isOn: binding(settings, .showStorageLocations))
                    .accessibilityIdentifier("settings.files.storage-locations")
            } header: {
                Text("Browse")
            } footer: {
                Text(
                    "Lists the folders that hold a vault's encrypted files, and the folders a sync was pointed at inside another location. They are normally left out: a vault's files are reached through the vault, and a synced folder through the location it is in."
                )
            }
        }
        .navigationTitle("Files and Transfers")
        .navigationBarTitleDisplayMode(.inline)
    }
}

#if DEBUG
    #Preview("Appearance") {
        SetupPreview { _ in NavigationStack { AppearanceSettingsView() } }
    }
#endif

#if DEBUG
    #Preview("Security") {
        SetupPreview { _ in NavigationStack { SecuritySettingsView() } }
    }
#endif

#if DEBUG
    #Preview("Files") {
        SetupPreview { _ in NavigationStack { FilesSettingsView() } }
    }
#endif
