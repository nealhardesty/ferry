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
                Picker("Accent color", selection: binding(settings, .accentColour)) {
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
                Toggle("Decorative Animations", isOn: binding(settings, .embellishments))
                    .accessibilityIdentifier("settings.appearance.embellishments")
            } footer: {
                Text(
                    "The moving ferry and other pictures that say nothing new. Motion always follows Reduce Motion.")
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
    @State private var pinSheet: PinSheet.Purpose?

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
                    Text("App Lock")
                    if lock.biometry.hasBiometrics {
                        Text("Ask for \(Text(lock.biometry.name)) to open Ferry")
                    } else if lock.fallback == .pin {
                        Text("Ask for your PIN to open Ferry")
                    } else {
                        Text("Ask for the device passcode to open Ferry")
                    }
                }
                .accessibilityIdentifier("settings.security.app-lock")
                if lock.isEnabled {
                    Picker("Lock after", selection: binding(settings, .appLockAfterSecs)) {
                        ForEach(Self.delays, id: \.self) { seconds in
                            Text(delay(seconds)).tag(seconds)
                        }
                    }
                    .accessibilityIdentifier("settings.security.app-lock-after")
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
                Text("App Lock")
            } footer: {
                Text(
                    "App Lock hides what is on screen. When it applies, every vault locks and Ferry's picture in the app switcher is blanked."
                )
            }

            if lock.isEnabled {
                Section {
                    LabeledContent {
                        Text(lock.fallback == .pin ? "PIN" : "Device passcode")
                    } label: {
                        if lock.biometry.hasBiometrics {
                            Text("If \(Text(lock.biometry.name)) fails")
                        } else {
                            Text("Ferry asks for")
                        }
                    }
                    .accessibilityIdentifier("settings.security.fallback")
                    if lock.fallback == .pin {
                        Button("Change the PIN…") { pinSheet = .change }
                            .accessibilityIdentifier("settings.security.pin.change")
                        Button("Use the Device Passcode Instead…") { pinSheet = .confirm(.usePasscode) }
                            .accessibilityIdentifier("settings.security.pin.remove")
                    } else {
                        Button("Use a PIN…") { pinSheet = .adopt }
                            .accessibilityIdentifier("settings.security.pin.adopt")
                    }
                } header: {
                    Text("PIN")
                } footer: {
                    if lock.fallback == .pin {
                        Text(
                            "The device passcode does not open Ferry. There is no way to reset a forgotten PIN: Ferry would have to be deleted and installed again."
                        )
                    } else {
                        Text(
                            "A PIN of Ferry's own, of six digits or more, takes the place of the device passcode, so that someone who knows the phone's passcode still cannot open Ferry."
                        )
                    }
                }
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
                } else if !setup.vaults.isEmpty, !setup.vaults.contains(where: \.unlocked) {
                    Text("No vault is unlocked now, so there is nothing to lock.")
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
        .sheet(item: $pinSheet) { purpose in
            PinSheet(model: setup.appLock, purpose: purpose)
        }
    }

    private func delay(_ seconds: Int) -> LocalizedStringResource {
        seconds == 0 ? "Immediately" : "\(VaultWords.lockAfter(UInt32(seconds)))"
    }

    private func setAppLock(_ wanted: Bool) async {
        notice = nil
        // With a PIN in force, only the PIN switches the lock off.
        if !wanted, setup.appLock.fallback == .pin {
            pinSheet = .confirm(.switchOff)
            return
        }
        switch await setup.appLock.setEnabled(wanted) {
        case .success, .cancelled:
            break
        case .unavailable:
            notice =
                "This device has no passcode. Set one in the Settings app first: App Lock needs something to ask for."
        case .failed:
            notice = "That was not accepted, so nothing was changed."
        }
    }
}

/// Files and transfers (SPEC §18): files at once, recents, thumbnails.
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
                Text("Files at once in a transfer")
            } footer: {
                Text(
                    "How many files of one copy or move go at the same time. Two transfers run at a time. Asking is for transfers you start yourself, not for syncs."
                )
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
                    Toggle("Continue Reading", isOn: binding(settings, .continueReading))
                        .accessibilityIdentifier("settings.files.continue-reading")
                }
            } header: {
                Text("Recents")
            } footer: {
                Text("Nothing inside a vault is ever kept in Recents.")
            }
            .onChange(of: settings.value(.continueReading) && settings.value(.recentsEnabled)) { _, isOn in
                if !isOn { Task { await ReadingPictures.forget(but: []) } }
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
                Toggle("Show Vaults' Encrypted Files", isOn: binding(settings, .showStorageLocations))
                    .accessibilityIdentifier("settings.files.storage-locations")
            } header: {
                Text("Browse")
            } footer: {
                Text(
                    "Lists the folders that hold a vault's encrypted files. They are normally not listed: a vault's files are reached through the vault."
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
