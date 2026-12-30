import FerryCore
import Foundation
import Testing

@testable import Ferry

/// A session over the stand-in core, started, with no delays.
@MainActor
private func makeSession(
    _ scenario: PreviewScenario = .populated, services: SetupServices = .preview()
) async -> SetupSession {
    let core = PreviewCore(setup: PreviewSetup(scenario: scenario, delay: .zero))
    let session = SetupSession(core: core, services: services)
    await session.start()
    return session
}

@Suite("Vault screens' models")
@MainActor
struct SetupVaultTests {
    @Test("A vault is created, locked, refused a wrong password and opened by the right one")
    func createLockUnlock() async throws {
        let session = await makeSession(.firstLocation)
        let create = CreateVaultModel(session: session, locationId: 1)
        await create.prepare()
        #expect(!create.canCreate)

        create.name = "Papers"
        create.password = "correct horse battery staple"
        create.confirmation = "correct horse battery"
        #expect(create.mismatch)
        #expect(!create.canCreate)
        create.confirmation = create.password
        // The notice is read, not switched on: Create is offered at once.
        #expect(create.canCreate)
        await create.create()
        guard case .done(let made) = create.stage else {
            Issue.record("not created: \(String(describing: create.problem))")
            return
        }
        #expect(made.unlocked)
        #expect(create.password.isEmpty, "the password is dropped once used")

        // It is kept in a folder of its own, as a location of its own.
        let storage = try #require(session.location(made.vault.storageLocationId))
        #expect(storage.path.hasSuffix("/Papers"))
        #expect(session.vault(made.vault.id)?.unlocked == true)

        let detail = VaultDetailModel(session: session, vaultId: made.vault.id)
        await detail.lock()
        #expect(session.vault(made.vault.id)?.unlocked == false)

        let unlock = UnlockVaultModel(session: session, vaultId: made.vault.id)
        unlock.password = "not the password"
        await unlock.unlock()
        #expect(unlock.stage == .waiting)
        #expect(unlock.refusals == 1)
        #expect(unlock.problem != nil)
        #expect(session.vault(made.vault.id)?.unlocked == false)

        unlock.password = "correct horse battery staple"
        await unlock.unlock()
        #expect(unlock.stage == .unlocked)
        #expect(unlock.password.isEmpty)
        #expect(session.vault(made.vault.id)?.unlocked == true)
    }

    @Test("A short password, or a missing name, says what is missing")
    func createSaysWhatIsMissing() async {
        let session = await makeSession(.firstLocation)
        let model = CreateVaultModel(session: session, locationId: 1)
        await model.prepare()
        #expect(model.missing != nil)
        model.name = "Papers"
        model.password = "short"
        model.confirmation = "short"
        #expect(model.strength.level == .tooShort)
        #expect(!model.canCreate)
    }

    @Test("Removing a vault forgets it and leaves its storage location")
    func removeKeepsFiles() async throws {
        let session = await makeSession()
        let vault = try #require(session.vaults.first)
        let storage = vault.vault.storageLocationId
        let model = VaultDetailModel(session: session, vaultId: vault.vault.id)
        await model.remove()
        #expect(model.removed)
        #expect(session.vault(vault.vault.id) == nil)
        #expect(session.location(storage) != nil, "the encrypted files' location stays")
    }

    @Test("An existing vault is found in a location and added")
    func addExisting() async throws {
        let session = await makeSession()
        let model = AddVaultModel(session: session, locationId: 6)
        await model.look()
        #expect(model.finding == .found)
        #expect(model.canAdd)
        await model.add()
        let added = try #require(model.added)
        #expect(!added.unlocked)
        #expect(session.vault(storedIn: 6) != nil)
    }

    @Test("A location with no vault in it is refused in words")
    func addRefusesAPlainFolder() async {
        let session = await makeSession()
        let model = AddVaultModel(session: session, locationId: 1)
        await model.look()
        if case .refused = model.finding {} else { Issue.record("expected a refusal, got \(model.finding)") }
        #expect(!model.canAdd)
    }

    @Test("Password strength grows with length and variety")
    func strength() {
        #expect(PasswordStrength.assess("").level == .empty)
        #expect(PasswordStrength.assess("abc").level == .tooShort)
        #expect(PasswordStrength.assess("password").level <= .weak)
        #expect(PasswordStrength.assess("aaaaaaaaaaaa").level <= .weak)
        #expect(PasswordStrength.assess("correct horse battery staple").level >= .good)
        #expect(PasswordStrength.assess("T7#qLm2!vX9@pZ4&").level >= .good)
    }
}

@Suite("Connection form")
@MainActor
struct SetupConnectionTests {
    @Test("A form knows whether anything was typed in it, so that a swipe closes only an untouched one")
    func typedOrUntouched() async throws {
        let session = await makeSession()
        let new = ConnectionFormModel(session: session, kind: .smb)
        #expect(!new.hasTyped)
        new.host = "nas.local"
        #expect(new.hasTyped)
        new.host = ""
        #expect(!new.hasTyped, "emptied again, there is nothing to lose")
        new.secret = "secret"
        #expect(new.hasTyped)

        let record = try #require(session.connections.first)
        let editing = ConnectionFormModel(session: session, editing: record)
        #expect(!editing.hasTyped, "what is saved already was not typed now")
        editing.name += "!"
        #expect(editing.hasTyped)

        let found = ConnectionFormModel(session: session, kind: .smb)
        found.host = "found.local"
        found.begin()
        #expect(!found.hasTyped, "a server that was found filled it in")
    }

    @Test("An SMB connection to one share fails its test, then passes, offers shares, and is saved with a location")
    func smbFailsThenPasses() async throws {
        let session = await makeSession(.fresh)
        let model = ConnectionFormModel(session: session, kind: .smb)
        #expect(model.missing != nil)
        model.host = "nas.local"
        model.user = "sam"
        model.secret = PreviewSetup.refusedPassword
        #expect(model.missing == nil)
        #expect(!model.canSave, "nothing is saved before a test passes")

        await model.runTest()
        #expect(model.report?.ok == false)
        #expect(model.report?.state == .needsSignIn)
        #expect(!model.canSave)
        #expect(!model.canSaveForLater, "a refused sign-in is not saved for later")

        model.secret = "right"
        await model.runTest()
        #expect(model.report?.ok == true)
        #expect(!model.shares.isEmpty)
        #expect(model.canSave, "all shares, unless the person says otherwise")
        model.sharesChoice = .one
        #expect(model.needsShare)
        #expect(!model.canSave)
        await model.add()
        #expect(model.saved == nil, "One Share with no name is never saved as all of them")

        let share = try #require(model.shares.first)
        await model.choose(share: share)
        #expect(model.share == share.name)
        #expect(model.canSave)

        await model.save()
        let saved = try #require(model.saved)
        #expect(model.secret.isEmpty, "the password is dropped once saved")
        #expect(session.connection(saved.id) != nil)
        #expect(model.location?.connectionId == saved.id)
    }

    @Test("Changing the form after a passing test asks for another test")
    func changeNeedsRetest() async {
        let session = await makeSession(.fresh)
        let model = ConnectionFormModel(session: session, kind: .smb)
        model.host = "nas.local"
        model.sharesChoice = .one
        model.share = "home"
        model.user = "sam"
        model.secret = "right"
        await model.runTest()
        #expect(model.canSave)
        model.host = "other.local"
        #expect(!model.canSave)
    }

    @Test("A server that does not answer can be saved for later")
    func unreachableSavedForLater() async {
        let session = await makeSession(.fresh)
        let model = ConnectionFormModel(session: session, kind: .smb)
        model.host = PreviewSetup.offlineHost
        model.sharesChoice = .one
        model.share = "home"
        model.signIn = .guest
        await model.runTest()
        #expect(model.report?.state == .unreachable)
        #expect(!model.canSave)
        #expect(model.canSaveForLater)
        await model.save(forLater: true)
        #expect(model.saved != nil)
    }

    @Test("A WebDAV server whose certificate nobody vouches for shows it, and is trusted only when accepted")
    func webDavCertificate() async {
        let session = await makeSession(.fresh)
        let model = ConnectionFormModel(session: session, kind: .webDav)
        model.url = "https://\(PreviewSetup.selfSignedHost)/dav"
        model.user = "sam"
        model.secret = "right"
        await model.runTest()
        #expect(model.certificateToTrust?.fingerprint == PreviewSetup.selfSignedFingerprint)
        #expect(model.report == nil, "nothing was tested yet")

        model.declineCertificate()
        #expect(model.pinnedCertificate == nil)
        #expect(model.problem != nil)

        await model.runTest()
        await model.trustCertificate()
        #expect(model.pinnedCertificate == PreviewSetup.selfSignedFingerprint)
        if case .webDav(let dav) = model.draft().settings {
            #expect(dav.pinnedCertificate == PreviewSetup.selfSignedFingerprint)
        } else {
            Issue.record("not a WebDAV draft")
        }
    }

    @Test("A password over http:// is asked about before it is saved")
    func plainHTTPAsksFirst() async {
        let session = await makeSession(.fresh)
        let model = ConnectionFormModel(session: session, kind: .webDav)
        model.url = "http://files.example/dav"
        model.user = "sam"
        model.secret = "right"
        #expect(model.sendsPasswordInTheClear)
        await model.runTest()
        await model.save()
        #expect(model.asksAboutPlainHTTP)
        #expect(model.saved == nil)
        await model.acceptPlainHTTP()
        #expect(model.saved != nil)
    }

    @Test("The form says what is missing, kind by kind")
    func missing() async {
        let session = await makeSession(.fresh)
        let s3 = ConnectionFormModel(session: session, kind: .s3)
        s3.bucket = "photos"
        s3.accessKey = "AKIDEXAMPLE"
        #expect(s3.missing != nil)
        s3.secret = "secret"
        #expect(s3.missing == nil)
        s3.endpoint = "not an address"
        #expect(s3.missing != nil)

        let dav = ConnectionFormModel(session: session, kind: .webDav)
        dav.url = "https://sam:pw@files.example/dav"
        #expect(dav.missing != nil, "a password in the address is refused")
        dav.url = "https://files.example/dav"
        #expect(dav.missing == nil)
    }

    @Test("Editing a connection keeps the stored secret when none is typed")
    func editKeepsSecret() async throws {
        let session = await makeSession()
        let record = try #require(session.connection(1))
        let model = ConnectionFormModel(session: session, editing: record)
        #expect(model.secret.isEmpty)
        #expect(model.missing == nil)
        #expect(model.draft().secret == nil)
        model.name = "Attic NAS"
        await model.save()
        #expect(session.connection(1)?.name == "Attic NAS")
        #expect(session.connection(1)?.hasSecret == true)
    }

    @Test("Testing an edit uses the stored secret and saves nothing")
    func editTestSavesNothing() async throws {
        let session = await makeSession()
        let record = try #require(session.connection(1))
        let model = ConnectionFormModel(session: session, editing: record)
        await model.runTest()
        #expect(model.report?.ok == true, "the stored password stood in for the empty field")

        model.host = PreviewSetup.offlineHost
        await model.runTest()
        #expect(model.report?.ok == false)
        #expect(session.connection(1) == record, "nothing was saved by testing")
        let stored = try await session.core.connections().first { $0.id == 1 }
        #expect(stored == record)
    }
}

@Suite("Google Drive sign-in")
@MainActor
struct SetupDriveTests {
    /// The shape of a client ID and nothing more: no such client exists.
    static let sampleClient = "1234567890-abcdefghijklmnop.apps.googleusercontent.com"

    @Test("Signing in makes the account, its connection and a location, and drops the app's copy of the client ID")
    func signIn() async throws {
        let session = await makeSession(.fresh)
        let model = DriveSignInModel(session: session)
        #expect(!model.canSignIn)
        model.clientID = "hello"
        #expect(!model.canSignIn)
        model.clientID = "  \(Self.sampleClient)\n"
        #expect(model.canSignIn)

        await model.signIn()
        #expect(model.problem == nil)
        let location = try #require(model.location)
        let connection = try #require(session.connections.first { $0.kind == .googleDrive })
        #expect(location.connectionId == connection.id)
        #expect(connection.name == "Google Drive")
        let account = try #require(model.accounts.first)
        #expect(connection.accountId == account.id)
        #expect(account.state == .ok)
        #expect(session.services.clientIDs.googleClientID() == nil, "the core keeps it with the account now")
    }

    @Test("Declining on Google's page says so and adds nothing; closing the sheet says nothing")
    func declinedAndClosed() async {
        for outcome in [PreviewWebSignIn.Outcome.declined, .closed] {
            let session = await makeSession(.fresh, services: .preview(web: PreviewWebSignIn(outcome: outcome)))
            let model = DriveSignInModel(session: session)
            model.clientID = Self.sampleClient
            await model.signIn()
            #expect(model.location == nil)
            #expect(session.connections.isEmpty)
            #expect(model.accounts.isEmpty)
            #expect((model.problem != nil) == (outcome == .declined))
            #expect(!model.isWorking)
            #expect(session.services.clientIDs.googleClientID() == Self.sampleClient, "kept for the next try")
        }
    }

    @Test("With the Drive box left unticked it says to tick it, and adds nothing")
    func driveLeftUnticked() async throws {
        let session = await makeSession(.fresh, services: .preview(web: PreviewWebSignIn(outcome: .unticked)))
        let model = DriveSignInModel(session: session)
        model.clientID = Self.sampleClient
        await model.signIn()
        #expect(model.fault == .driveNotGranted)
        let advice = try #require(model.problem?.advice)
        #expect(String(localized: advice).contains("tick"))
        #expect(model.location == nil && session.connections.isEmpty && model.accounts.isEmpty)
    }

    @Test("Signing out leaves the connection needing sign-in, and signing in again mends it with nothing new made")
    func signOutAndAgain() async throws {
        let session = await makeSession(.fresh)
        let model = DriveSignInModel(session: session)
        model.clientID = Self.sampleClient
        await model.signIn()
        let account = try #require(model.accounts.first)
        let connection = try #require(model.connection(for: account))

        await model.signOut(account)
        let out = try #require(model.accounts.first)
        #expect(out.state == .needsSignIn)
        #expect(session.connection(connection.id)?.state == .needsSignIn)
        #expect(try await session.core.driveNeedsSignIn(accountId: account.id))

        await model.signInAgain(out)
        #expect(model.problem == nil)
        #expect(model.renewed?.id == account.id)
        #expect(model.accounts.count == 1)
        #expect(model.accounts.first?.state == .ok)
        #expect(session.connections.count == 1)
        #expect(session.locations.filter { $0.id != session.ownFolderId }.count == 1)
        #expect(session.connection(connection.id)?.state == .ok)
    }

    @Test("A second account's Drive is told apart by its address")
    func secondAccount() async throws {
        let session = await makeSession(.fresh)
        let first = DriveSignInModel(session: session)
        first.clientID = Self.sampleClient
        await first.signIn()
        let second = DriveSignInModel(session: session)
        second.clientID = Self.sampleClient
        await second.signIn()
        let names = session.connections.filter { $0.kind == .googleDrive }.map(\.name).sorted()
        #expect(names == ["Google Drive", "Google Drive (\(PreviewSetup.googleLogin))"])
    }
}

@Suite("Picked folders and vault storage")
@MainActor
struct SetupFolderTests {
    private func core() -> PreviewCore { PreviewCore(setup: PreviewSetup(scenario: .fresh, delay: .zero)) }

    private func started(_ core: PreviewCore, folders: PreviewDeviceFolders) async -> SetupSession {
        let session = SetupSession(core: core, services: .preview(folders: folders))
        await session.start()
        return session
    }

    @Test("A folder the system moved is followed at launch: the core gets the new path and a fresh bookmark")
    func movedFolderIsFollowed() async throws {
        let core = core()
        let before = await started(core, folders: PreviewDeviceFolders())
        let old = "/private/var/mobile/Containers/Shared/AppGroup/AAAA/File Provider Storage/Notes"
        let new = "/private/var/mobile/Containers/Shared/AppGroup/BBBB/File Provider Storage/Notes"
        let added = try await before.addPickedFolder(URL(filePath: old))
        #expect(added.hasBookmark)
        #expect(try await core.locationBookmark(id: added.id) == PreviewDeviceFolders.bookmark(for: old))

        // The next launch: the same bookmark resolves somewhere else.
        let after = await started(core, folders: PreviewDeviceFolders(moved: [old: new]))
        #expect(after.lostFolders.isEmpty)
        #expect(after.location(added.id)?.path == new)
        #expect(try await core.locationBookmark(id: added.id) == PreviewDeviceFolders.bookmark(for: new))
    }

    @Test("A folder that cannot be opened is marked lost, and picking it again mends the same location")
    func lostFolderIsPickedAgain() async throws {
        let core = core()
        let before = await started(core, folders: PreviewDeviceFolders())
        let old = "/private/var/mobile/Library/Mobile Documents/Scans"
        let added = try await before.addPickedFolder(URL(filePath: old))

        let folders = PreviewDeviceFolders(lost: [old])
        let after = await started(core, folders: folders)
        #expect(after.lostFolders == [added.id])
        #expect(after.location(added.id)?.path == old, "nothing is changed for a folder that is only lost")

        let again = "/private/var/mobile/Library/Mobile Documents/Scans 2"
        try await after.repickFolder(for: added.id, url: URL(filePath: again))
        #expect(after.lostFolders.isEmpty)
        #expect(after.location(added.id)?.path == again)
        #expect(after.locations.count == before.locations.count, "no second location was made")

        try await after.removeLocation(added.id)
        #expect(folders.closedPaths == [again])
    }

    @Test("The location Create Vault makes for the encrypted files is hidden from places while its vault is there")
    func vaultStorageIsHidden() async throws {
        let session = await makeSession(.firstLocation)
        let create = CreateVaultModel(session: session, locationId: 1)
        await create.prepare()
        create.name = "Papers"
        create.password = "correct horse battery staple"
        create.confirmation = create.password
        await create.create()
        guard case .done(let made) = create.stage else {
            Issue.record("not created: \(String(describing: create.problem))")
            return
        }
        let storage = made.vault.storageLocationId
        #expect(session.hiddenStorageLocations == [storage])
        #expect(await VaultStorage.hidden(core: session.core, vaults: session.vaults) == [storage])
        #expect(made.isStored(in: storage))

        // A second session, as after a restart, reads it from the core.
        let later = SetupSession(core: session.core, services: .preview())
        await later.start()
        #expect(later.hiddenStorageLocations == [storage])

        // Without its vault the location shows again, so the files can be found.
        try await session.core.removeVault(id: made.vault.id)
        await session.refresh()
        #expect(session.hiddenStorageLocations.isEmpty)
        #expect(session.location(storage) != nil)
    }

    @Test("A location the user added is never hidden, even with a vault at its top")
    func ownLocationStaysVisible() async {
        let session = await makeSession()
        #expect(session.vaults.isEmpty == false)
        #expect(session.hiddenStorageLocations.isEmpty)
    }
}

@Suite("Session, settings, welcome and App Lock")
@MainActor
struct SetupSessionTests {
    @Test("A first launch shows Welcome, and finishing it is remembered")
    func welcomeShowsOnce() async {
        let services = SetupServices.preview()
        let core = PreviewCore(setup: PreviewSetup(scenario: .fresh, delay: .zero))
        let session = SetupSession(core: core, services: services)
        await session.start(launch: SetupLaunch())
        #expect(session.showsWelcome)

        let welcome = WelcomeModel(session: session, suggestedName: "Test Phone")
        welcome.next()
        await welcome.saveName()
        #expect(session.settings.value(.deviceName) == "Test Phone")
        await welcome.useOwnFolder()
        #expect(welcome.step == .done)
        #expect(session.storageLocations.count == 1)
        welcome.finish()
        #expect(!session.showsWelcome)
        #expect(services.defaults.welcomeDone)
        #expect(session.openRequest == welcome.location?.id)
        #expect(!session.needsWelcome)
    }

    @Test("Welcome does not show once something is set up")
    func welcomeNotForReturningUsers() async {
        let core = PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
        let session = SetupSession(core: core, services: .preview())
        await session.start(launch: SetupLaunch())
        #expect(!session.showsWelcome)
    }

    @Test("A setting is changed in the core and read back")
    func settingsRoundTrip() async {
        let core = PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
        let store = SettingsStore(core: core)
        await store.load()
        #expect(store.value(.theme) == "system")
        #expect(await store.set(.theme, to: "dark"))
        #expect(await store.set(.vaultLockAfterSecs, to: 300))
        #expect(await store.set(.accentColour, to: "teal"))

        let again = SettingsStore(core: core)
        await again.load()
        #expect(again.value(.theme) == "dark")
        #expect(again.value(.vaultLockAfterSecs) == 300)
        #expect(again.value(.accentColour) == "teal")
        #expect(again.colourScheme == .dark)
        #expect(again.isChanged(.theme))
        await again.reset(.theme)
        #expect(again.value(.theme) == "system")
    }

    @Test("Turning App Lock on needs the owner; locking locks every vault")
    func appLock() async {
        let session = await makeSession()
        let anyOpen = session.vaults.contains { $0.unlocked }
        #expect(anyOpen)
        #expect(await session.appLock.setEnabled(true) == .success)
        #expect(session.appLock.isEnabled)

        await session.appLock.lock()
        #expect(session.appLock.isLocked)
        await session.refresh()
        let stillOpen = session.vaults.filter(\.unlocked).count
        #expect(stillOpen == 0, "App Lock locks every vault (SPEC §14.3)")

        await session.appLock.unlock()
        #expect(!session.appLock.isLocked)
    }

    @Test("A refused Face ID leaves App Lock as it was")
    func appLockRefused() async {
        let session = await makeSession(
            services: .preview(authenticator: PreviewAuthenticator(result: .failed)))
        #expect(await session.appLock.setEnabled(true) == .failed)
        #expect(!session.appLock.isEnabled)
    }

    @Test("A location in use cannot be removed; one that is free can")
    func removeGuard() async throws {
        let session = await makeSession()
        let use = try await session.core.locationUse(id: 2)
        #expect(!use.removable, "a vault keeps its files there")
        await #expect(throws: FerryError.self) { try await session.removeLocation(2) }
        #expect(session.location(2) != nil)

        try await session.removeLocation(5)
        #expect(session.location(5) == nil)
    }

    @Test("Launch arguments name the sheet to open")
    func launchSheets() {
        #expect(SetupLaunch.sheet(named: "create-vault") == .createVault(locationId: nil))
        #expect(SetupLaunch.sheet(named: "create-vault:4") == .createVault(locationId: 4))
        #expect(SetupLaunch.sheet(named: "unlock:1") == .unlock(vaultId: 1))
        #expect(SetupLaunch.sheet(named: "unlock") == nil)
        #expect(SetupLaunch.sheet(named: "nonsense") == nil)
    }

    @Test("A Google client ID is recognised by its shape, and kept only in the store given")
    func clientID() {
        #expect(DriveSignInModel.looksLikeClientID(SetupDriveTests.sampleClient))
        #expect(!DriveSignInModel.looksLikeClientID("hello"))
        let store = PreviewClientIDStore()
        store.setGoogleClientID("x.apps.googleusercontent.com")
        #expect(store.googleClientID() == "x.apps.googleusercontent.com")
        store.setGoogleClientID(nil)
        #expect(store.googleClientID() == nil)
    }

    @Test("Only a vault's kept password is guarded by the owner's presence")
    func guardedSecrets() {
        #expect(KeychainSecretStore.isGuarded("vault.3.password"))
        #expect(!KeychainSecretStore.isGuarded("connection.3.secret"))
        #expect(!KeychainSecretStore.isGuarded("account.1.token"))
    }
}
