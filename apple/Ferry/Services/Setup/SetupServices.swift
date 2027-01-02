import Foundation

/// What the setup screens need from the platform, gathered so a preview or a
/// test can replace all of it at once.
struct SetupServices: Sendable {
    var authenticator: any DeviceAuthenticator
    var web: any WebSignIn
    var discovery: any ServerDiscovering
    var folders: any DeviceFolders
    var clientIDs: any ClientIDStore
    var defaults: SetupDefaults
    /// iCloud Drive (SPEC §8.2).
    var icloud: any ICloudAccount = ICloud.account
    /// The folder picker, and the question what a folder is called.
    var asking: any FolderAsking = SystemFolderAsking()
    /// Where the Ferry PIN is kept and checked (SPEC §14.3).
    var pin: any PinVerifier = StoredPinVerifier.keychain()
    /// Opening the picked folder the backups go into (SPEC §13).
    var access: PickedAccess = .system

    /// The real ones.
    static func live() -> SetupServices {
        var services = SetupServices(
            authenticator: SystemAuthenticator(), web: SystemWebSignIn(),
            discovery: BonjourDiscovery(), folders: SystemDeviceFolders(), clientIDs: KeychainClientIDStore(),
            defaults: .standard)
        #if DEBUG
            // Folders that no picker gave need no leave to be opened.
            if ScriptedPicks.isOn {
                services.folders = PreviewDeviceFolders()
                services.access = .preview
            }
        #endif
        return services
    }

    #if DEBUG
        /// Stand-ins that touch nothing.
        static func preview(
            authenticator: any DeviceAuthenticator = PreviewAuthenticator.fromLaunch(),
            folders: any DeviceFolders = PreviewDeviceFolders(),
            web: any WebSignIn = PreviewWebSignIn(),
            icloud: any ICloudAccount = PretendICloudAccount(signedIn: true, folder: ICloud.pretendFolder()),
            asking: any FolderAsking = PreviewFolderAsking()
        ) -> SetupServices {
            SetupServices(
                authenticator: authenticator, web: web,
                discovery: PreviewDiscovery(), folders: folders, clientIDs: PreviewClientIDStore(),
                defaults: .volatile(), icloud: icloud, asking: asking,
                pin: StoredPinVerifier(vault: MemoryPinVault(), cost: .test), access: .preview)
        }
    #endif
}

/// The few things the app remembers that are not settings (SPEC §18 lists
/// those, and they live in the core's database): whether Welcome has been
/// seen, and which vaults may be opened by background runs.
struct SetupDefaults: @unchecked Sendable {
    // UserDefaults is documented as thread-safe.
    private let store: UserDefaults

    static let standard = SetupDefaults(store: .standard)

    #if DEBUG
        /// A store of its own that starts empty and is never written to disk
        /// under the app's name: for previews and tests.
        static func volatile() -> SetupDefaults {
            let name = "ferry.preview." + UUID().uuidString
            let store = UserDefaults(suiteName: name) ?? .standard
            store.removePersistentDomain(forName: name)
            return SetupDefaults(store: store)
        }
    #endif

    /// The user has asked Ferry to look for servers on the local network
    /// once, so it may look again without being asked (SPEC §22.3).
    var looksForServers: Bool {
        get { store.bool(forKey: "FerryLooksForServers") }
        nonmutating set { store.set(newValue, forKey: "FerryLooksForServers") }
    }

    /// How far the Google Drive wizard has got (SPEC §8.5): which way
    /// through it was chosen and which steps are ticked, so that leaving
    /// for Google's pages and coming back, even to a Ferry that iOS has
    /// restarted meanwhile, finds it as it was left. Never the client ID:
    /// that is in the Keychain.
    var driveWizardRoute: String? {
        get { store.string(forKey: "FerryDriveWizardRoute") }
        nonmutating set { store.set(newValue, forKey: "FerryDriveWizardRoute") }
    }

    /// A value of several parts, as JSON: small things of this device that
    /// have a type of their own.
    func decoded<Value: Decodable>(_ key: String) -> Value? {
        store.data(forKey: key).flatMap { try? JSONDecoder().decode(Value.self, from: $0) }
    }

    func encode<Value: Encodable>(_ value: Value?, _ key: String) {
        store.set(value.flatMap { try? JSONEncoder().encode($0) }, forKey: key)
    }

    var driveWizardDone: [String] {
        get { store.stringArray(forKey: "FerryDriveWizardDone") ?? [] }
        nonmutating set { store.set(newValue, forKey: "FerryDriveWizardDone") }
    }

    /// Ferry's own folder was removed from Locations on purpose: launch
    /// does not put it back (SPEC §8.1).
    var ownFolderRemoved: Bool {
        get { store.bool(forKey: "FerryOwnFolderRemoved") }
        nonmutating set { store.set(newValue, forKey: "FerryOwnFolderRemoved") }
    }

    /// The two "Use All of …" offers have been seen, on Welcome or on the
    /// card in Browse, and the card is not shown again.
    var wholePlacesOffered: Bool {
        get { store.bool(forKey: "FerryWholePlacesOffered") }
        nonmutating set { store.set(newValue, forKey: "FerryWholePlacesOffered") }
    }

    var welcomeDone: Bool {
        get { store.bool(forKey: "FerryWelcomeDone") }
        nonmutating set { store.set(newValue, forKey: "FerryWelcomeDone") }
    }
}
