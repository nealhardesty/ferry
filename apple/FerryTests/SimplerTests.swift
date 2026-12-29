import FerryCore
import Foundation
import Testing

@testable import Ferry

// The three things made simpler after 0.4.0: the iPad's one sidebar, a
// sync that starts when it is made, and the wizard for a Google client ID.
//
// Every client ID here is made up. One of the true length is put together
// at run time, so that no text in the repository has the shape of a real
// one (`make secrets-check`).

/// A made-up client ID of the length Google's are: twelve digits and
/// thirty-two characters.
private let fakeKey = String(repeating: "ab12", count: 8)
private let fakeID = "123456789012-\(fakeKey).apps.googleusercontent.com"
private let fakeReversed = "com.googleusercontent.apps.123456789012-\(fakeKey)"

@Suite("A Google client ID, recognised")
struct GoogleClientIDTests {
    @Test("the bare ID, with space around it")
    func bare() throws {
        let found = try #require(GoogleClientID(exactly: "  \(fakeID)\n"))
        #expect(found.value == fakeID)
        #expect(found.projectNumber == "123456789012")
        #expect(found.reversed == fakeReversed)
    }

    @Test("the reversed scheme the console shows for an iOS client")
    func reversed() throws {
        #expect(try #require(GoogleClientID(exactly: fakeReversed)).value == fakeID)
        #expect(GoogleClientID(in: "\(fakeReversed):/oauth2redirect")?.value == fakeID)
    }

    @Test("an ID among other text: a copied line, an email, a note")
    func amongText() {
        #expect(GoogleClientID(in: "Client ID\t\(fakeID)\nCreated 27 Dec 2026")?.value == fakeID)
        #expect(GoogleClientID(in: "iOS URL scheme: \(fakeReversed)")?.value == fakeID)
        // A keyboard that capitalised it.
        #expect(GoogleClientID(in: fakeID.uppercased())?.value == fakeID)
        // Among text is not "exactly".
        #expect(GoogleClientID(exactly: "Client ID \(fakeID)") == nil)
    }

    @Test("what is not one")
    func refusals() {
        for text in [
            "", "hello", ".apps.googleusercontent.com", "abc.apps.googleusercontent.com",
            "123-abc.apps.googleusercontent.com", "123456789012-.apps.googleusercontent.com",
            "123456789012-\(fakeKey).apps.example.com", "com.googleusercontent.apps.",
        ] {
            #expect(GoogleClientID(in: text) == nil, "\(text) was taken for a client ID")
        }
    }

    @Test("shown masked, with the project number whole")
    func masked() throws {
        let found = try #require(GoogleClientID(in: fakeID))
        #expect(found.masked == "123456789012-ab12…ab12.apps.googleusercontent.com")
        #expect(!found.masked.contains(fakeKey))
    }

    @Test("the property list Google offers for an iOS client")
    func plist() throws {
        let keyed: [String: Any] = [
            "CLIENT_ID": fakeID, "REVERSED_CLIENT_ID": fakeReversed, "PLIST_VERSION": "1",
            "BUNDLE_ID": "com.roadwaffle.ferry",
        ]
        for format in [PropertyListSerialization.PropertyListFormat.xml, .binary] {
            let data = try PropertyListSerialization.data(fromPropertyList: keyed, format: format, options: 0)
            #expect(GoogleClientID(plist: data)?.value == fakeID)
            #expect(GoogleClientID(file: data)?.value == fakeID)
        }
        // Only the reversed form, and under a key nobody promised.
        let odd = try PropertyListSerialization.data(
            fromPropertyList: ["Nested": ["Scheme": fakeReversed]], format: .xml, options: 0)
        #expect(GoogleClientID(plist: odd)?.value == fakeID)
        // A property list with no client in it, and something that is no list.
        let other = try PropertyListSerialization.data(fromPropertyList: ["A": "b"], format: .xml, options: 0)
        #expect(GoogleClientID(plist: other) == nil)
        #expect(GoogleClientID(plist: Data("not a plist".utf8)) == nil)
    }

    @Test("a small text file that holds one, and a large file that is not read")
    func files() {
        let json = #"{"installed":{"client_id":"\#(fakeID)","project_id":"ferry"}}"#
        #expect(GoogleClientID(file: Data(json.utf8))?.value == fakeID)
        let large = Data(repeating: 0x20, count: 300 * 1024) + Data(fakeID.utf8)
        #expect(GoogleClientID(file: large) == nil)
    }

    @Test("the link and the QR code, and nothing else under the scheme")
    func link() throws {
        let found = try #require(GoogleClientID(in: fakeID))
        let link = try #require(found.link)
        #expect(link.absoluteString == "ferry://google-client?id=\(fakeID)")
        #expect(GoogleClientID(link: link) == found)
        #expect(GoogleClientID(scanned: link.absoluteString) == found)
        #expect(GoogleClientID(scanned: fakeID) == found)
        #expect(GoogleClientID(link: try #require(URL(string: "ferry://sync/3"))) == nil)
        #expect(GoogleClientID(link: try #require(URL(string: "https://google-client?id=\(fakeID)"))) == nil)
        #expect(GoogleClientID(link: try #require(URL(string: "ferry://google-client?id=nothing"))) == nil)
        #expect(GoogleClientID(scanned: "WIFI:S:Home;T:WPA;P:secret;;") == nil)
    }

    @Test("the download's name is a hint")
    func downloadName() {
        #expect(GoogleClientID.looksLikeDownload(named: "client_\(fakeID).plist"))
        #expect(GoogleClientID.looksLikeDownload(named: "GoogleService-Info.plist") == false)
        #expect(GoogleClientID.looksLikeDownload(named: "notes.txt") == false)
    }
}

@Suite("The sidebar's line about every sync")
struct SidebarSyncSummaryTests {
    @Test("none yet, a count, one running, and those that want a look first")
    func words() {
        #expect(SidebarSyncSummary([]).words == "None yet")
        #expect(SidebarSyncSummary([.upToDate]).words == "1 sync")
        #expect(SidebarSyncSummary([.upToDate, .off, .due]).words == "3 syncs")
        #expect(SidebarSyncSummary([.upToDate, .syncing]).words == "Syncing now")
        #expect(SidebarSyncSummary([.syncing, .needsApproval]).words == "1 needs attention")
        let several = SidebarSyncSummary([.failed("x"), .overdue(nil), .issues, .waiting(nil), .notRunYet])
        #expect(several.needsALook == 3)
        #expect(several.words == "3 need attention")
        #expect(SidebarSyncSummary([.upToDate], conflicts: 2).words == "2 conflicts to resolve")
    }

    @Test("waiting is not a fault, and neither is a sync that is off")
    func waitingIsNotAFault() {
        #expect(SidebarSyncSummary([.waiting("locked"), .off, .cancelled, .due, .notRunYet]).needsALook == 0)
    }
}

@Suite("The Google Drive wizard")
@MainActor
struct DriveWizardTests {
    private func session() async -> SetupSession {
        let core = PreviewCore(setup: PreviewSetup(scenario: .fresh, delay: .zero))
        let session = SetupSession(core: core, services: .preview())
        await session.start()
        return session
    }

    @Test("the short way has two steps at Google and the long way six; the Drive API is in both")
    func steps() {
        #expect(DriveWizardStep.steps(for: .justMe).map(\.kind) == [.personalClient, .driveAPI])
        #expect(
            DriveWizardStep.steps(for: .several).map(\.kind)
                == [.project, .driveAPI, .consent, .scope, .publish, .client])
        // Every step opens a page of Google's, over https.
        for step in DriveWizardStep.steps(for: .justMe) + DriveWizardStep.steps(for: .several) {
            #expect(step.page.url.scheme == "https")
            #expect(step.page.url.host()?.hasSuffix("google.com") == true)
        }
    }

    @Test("coming back from a step's page ticks it and opens the next; a tick can be taken back")
    func ticks() async {
        let model = DriveWizardModel(session: await session())
        #expect(model.current == .personalClient)
        #expect(!model.readyForID)
        model.cameBack()
        #expect(model.done.isEmpty, "coming back from nowhere ticks nothing")

        model.leaving(for: .personalClient)
        model.cameBack()
        #expect(model.done == [.personalClient])
        #expect(model.current == .driveAPI)
        model.leaving(for: .driveAPI)
        model.cameBack()
        #expect(model.readyForID)
        #expect(model.current == nil)

        model.setDone(.personalClient, false)
        #expect(model.current == .personalClient)
        #expect(!model.readyForID)
    }

    @Test("the other way keeps the tick both ways share, and the ticks outlive the screen")
    func routes() async {
        let session = await session()
        let model = DriveWizardModel(session: session)
        model.setDone(.personalClient, true)
        model.setDone(.driveAPI, true)
        model.choose(.several)
        #expect(model.done == [.driveAPI])
        #expect(model.current == .project)

        let again = DriveWizardModel(session: session)
        #expect(again.route == .several)
        #expect(again.done == [.driveAPI])
        again.finished()
        #expect(DriveWizardModel(session: session).route == .justMe)
    }

    @Test("an ID is taken from text, a file, a QR code and a link, and what holds none is said to hold none")
    func taking() async throws {
        let session = await session()
        let model = DriveWizardModel(session: session)
        #expect(!model.take(text: "nothing of the kind"))
        #expect(model.intake == .nothing(.pasted))
        #expect(model.clientID == nil)

        #expect(model.take(text: "Client ID: \(fakeID)"))
        #expect(model.clientID?.value == fakeID)
        #expect(model.intake == .taken(.pasted))
        #expect(model.current == nil, "with the ID in hand, Google's steps are behind")
        #expect(model.readyForID)
        #expect(
            session.services.clientIDs.googleClientID() == fakeID, "kept in the Keychain's stand-in, for the next try")

        model.forgetClientID()
        #expect(model.clientID == nil)
        #expect(session.services.clientIDs.googleClientID() == nil)

        let plist = try PropertyListSerialization.data(
            fromPropertyList: ["CLIENT_ID": fakeID], format: .xml, options: 0)
        #expect(model.take(file: plist))
        #expect(model.intake == .taken(.file))
        model.forgetClientID()

        #expect(model.take(scanned: "ferry://google-client?id=\(fakeID)"))
        #expect(model.intake == .taken(.scanned))
        model.forgetClientID()

        let inbox = DriveClientInbox()
        inbox.pending = GoogleClientID(exactly: fakeID)
        model.takePending(from: inbox)
        #expect(model.clientID?.value == fakeID)
        #expect(inbox.pending == nil)
    }

    @Test("signing in goes on to a listing and ends connected, with how much it saw")
    func connected() async throws {
        let session = await session()
        let model = DriveWizardModel(session: session)
        model.take(text: fakeID)
        await model.signIn.signIn()
        #expect(model.signIn.problem == nil)
        guard case .connected = model.signIn.stage else {
            Issue.record("ended at \(model.signIn.stage), not connected")
            return
        }
        #expect(model.signIn.location != nil)
    }

    @Test("a link opens the wizard with its ID; a link with none goes nowhere")
    func link() throws {
        let url = try #require(URL(string: "ferry://google-client?id=\(fakeID)"))
        #expect(FerryLink.destination(for: url) == .driveSetup(try #require(GoogleClientID(exactly: fakeID))))
        #expect(FerryLink.destination(for: try #require(URL(string: "ferry://google-client?id=hello"))) == nil)
        #expect(FerryLink.destination(for: try #require(URL(string: "ferry://google-client"))) == nil)
    }

    @Test("a property list opened in Ferry is read for an ID and for nothing else")
    func openedFile() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("client-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let good = folder.appendingPathComponent("client.plist")
        try PropertyListSerialization.data(
            fromPropertyList: ["CLIENT_ID": fakeID, "BUNDLE_ID": "com.roadwaffle.ferry"], format: .xml, options: 0
        ).write(to: good)
        #expect(FerryLink.destination(for: good) == .driveSetup(try #require(GoogleClientID(exactly: fakeID))))
        let other = folder.appendingPathComponent("Info.plist")
        try PropertyListSerialization.data(fromPropertyList: ["CFBundleName": "Other"], format: .xml, options: 0)
            .write(to: other)
        #expect(FerryLink.destination(for: other) == .noClientID)
    }
}

@Suite("What went wrong with a Google sign-in")
struct DriveSignInFaultTests {
    private func auth(_ message: String) -> FerryError {
        .Auth(detail: ErrorDetail(code: "drive.sign-in", retryable: false, path: nil, message: message))
    }

    @Test("Google's own names are told apart, each to the step that mends it")
    func named() {
        let cases: [(String, DriveSignInFault, DriveWizardStep.Kind?)] = [
            ("Google refused the sign-in: invalid_client: The OAuth client was not found.", .unknownClient, .client),
            ("Google refused the sign-in: deleted_client: The OAuth client was deleted.", .unknownClient, .client),
            ("Google refused the sign-in: redirect_uri_mismatch: Bad Request", .wrongClientType, .client),
            ("Google refused the sign-in: unauthorized_client: Unauthorized", .wrongClientType, .client),
            ("Google refused the sign-in: client_user_mismatch", .notTheOwner, nil),
            ("Google refused the sign-in: org_internal", .organisationOnly, nil),
            ("Google refused the sign-in: admin_policy_enforced", .adminPolicy, nil),
            ("Google refused the sign-in: invalid_grant: Token has been expired or revoked.", .expired, .publish),
            (
                "accessNotConfigured: Google Drive API has not been used in project 123456789012 before or it is disabled.",
                .driveAPIOff, .driveAPI
            ),
            ("PERMISSION_DENIED: SERVICE_DISABLED", .driveAPIOff, .driveAPI),
            ("insufficientPermissions: Request had insufficient authentication scopes.", .driveNotGranted, nil),
        ]
        for (message, fault, step) in cases {
            #expect(DriveSignInFault(auth(message)) == fault, "\(message)")
            #expect(fault.step == step)
            #expect(fault.problem().advice != nil)
        }
    }

    @Test("what Google does not name is not guessed at")
    func unnamed() {
        #expect(DriveSignInFault(auth("Google refused the sign-in: server_error")) == nil)
        #expect(DriveSignInFault(auth("The network connection was lost.")) == nil)
    }

    @Test("every page Google shows instead of answering has words, and those with a step point at one of the wizard's")
    func refusals() {
        let kinds = Set(DriveWizardStep.steps(for: .several).map(\.kind))
        #expect(DriveBrowserRefusal.all.count >= 4)
        for refusal in DriveBrowserRefusal.all {
            if let step = refusal.step { #expect(kinds.contains(step)) }
        }
        #expect(Set(DriveBrowserRefusal.all.map(\.id)).count == DriveBrowserRefusal.all.count)
    }
}

@Suite("A new sync, with nothing asked that has an answer")
@MainActor
struct NewSyncDefaultsTests {
    private func place(_ id: Int64, _ name: String, kind: LocationKind = .device, path: String = "") -> LocationRecord {
        LocationRecord(
            id: id, name: name, kind: kind, connectionId: nil, path: path, vaultId: nil, hasBookmark: false,
            abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: false, parentLocationId: nil,
            parentPath: nil)
    }

    @Test("it is two-way, runs when Ferry opens and when files change, and reviews nothing")
    func defaults() {
        let model = SyncFormModel(core: PreviewCore(), start: nil)
        #expect(model.mode == .twoWay)
        #expect(model.runsOnOpen)
        #expect(model.runsOnChange)
        #expect(!model.reviewFirstRun)
        #expect(!model.canSave, "with no folders there is nothing to start")
    }

    @Test("its name is made from its two folders")
    func name() {
        let photos = place(1, "Photos")
        let nas = place(2, "NAS", kind: .remote)
        let all = [photos, nas]
        #expect(SyncPlaces.suggestedName(hub: photos, target: nil, among: all) == "Photos")
        #expect(SyncPlaces.suggestedName(hub: photos, target: nas, among: all) == "Photos and NAS")
        #expect(SyncPlaces.suggestedName(hub: nil, target: nas, among: all) == "NAS")
        #expect(SyncPlaces.suggestedName(hub: nil, target: nil, among: all) == nil)
        // A folder Ferry made for the sync does not name it.
        let own = place(4, "Photos (Hidden from Other Apps)", path: "/support/Private/Photos")
        #expect(SyncPlaces.suggestedName(hub: photos, target: own, among: all + [own]) == "Photos")
        // Two folders of one name: said once.
        let twin = place(3, "photos", kind: .remote)
        #expect(SyncPlaces.suggestedName(hub: photos, target: twin, among: all + [twin]) == "Photos")
    }
}

@Suite("Why a first run stopped to ask")
struct FirstRunWordsTests {
    private let names = SideNames(hub: "Photos", target: "NAS")

    private func stop(_ code: String, conflicts: UInt64? = nil, toHub: UInt64? = nil, toTarget: UInt64? = nil)
        -> SyncGuard
    {
        SyncGuard(
            code: code, side: nil, removes: nil, files: nil, percent: nil, needed: nil, available: nil,
            conflicts: conflicts, toHub: toHub, toTarget: toTarget, message: code)
    }

    @Test("files a first run cannot settle are counted, with both folders named")
    func conflicts() {
        let one = stop("first_run_conflicts", conflicts: 1).sentence(names)
        #expect(one.contains("1 file in Photos and NAS:"))
        #expect(one.hasPrefix("1 file in Photos and NAS"))
        let many = stop("first_run_conflicts", conflicts: 12).sentence(names)
        #expect(many.contains("12 files in Photos and NAS:"))
        #expect(!many.contains("^["), "the counted word was left as markup")
    }

    @Test("folders with nothing in common say what merging them would copy, each way")
    func unrelated() {
        let said = stop("unrelated_folders", toHub: 3, toTarget: 40).sentence(names)
        #expect(said.contains("40 files would be copied to NAS"))
        #expect(said.contains("3 files to Photos"))
    }

    @Test("every reason has a title and a symbol of its own")
    func titles() {
        let codes = ["first_run", "first_run_conflicts", "unrelated_folders", "needs_preview", "too_many_deletes"]
        #expect(Set(codes.map { String(localized: stop($0).title) }).count == codes.count)
        for code in ["first_run_conflicts", "unrelated_folders"] { #expect(stop(code).symbol != "hand.raised") }
    }
}

@Suite("Where a folder really is")
struct PlaceWhereTests {
    private let container = "/var/mobile/Containers/Data/Application/0000"

    private func device(_ path: String, bookmark: Bool = false, kind: LocationKind = .device) -> LocationRecord {
        LocationRecord(
            id: 1, name: "x", kind: kind, connectionId: nil, path: path, vaultId: nil, hasBookmark: bookmark,
            abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: false, parentLocationId: nil,
            parentPath: nil)
    }

    @Test("Ferry's own folder, and a folder inside it, are in the Files app, with the way there spelt out")
    func inFiles() throws {
        let top = PlaceWhere.of(device(container + "/Documents"))
        #expect(top == .files(crumbs: [DeviceFolderName.current, "Ferry"], path: container + "/Documents"))
        #expect(top.isInFilesApp)
        let inside = PlaceWhere.of(device(container + "/Documents/Photos"), inside: "/2026/")
        #expect(inside.sentence.contains("\(DeviceFolderName.current) › Ferry › Photos › 2026"))
        #expect(inside.sentence.contains("Other apps can open and save here"))
        let url = try #require(inside.filesURL)
        #expect(url.scheme == "shareddocuments")
        #expect(url.path == container + "/Documents/Photos/2026")
    }

    @Test("a private folder is outside Documents, says that nothing else can see it, and has no Files link")
    func hidden() {
        let place = PlaceWhere.of(device(container + "/Library/Application Support/Private/Photos"))
        #expect(place == .hidden)
        #expect(!place.isInFilesApp)
        #expect(place.filesURL == nil)
        #expect(place.sentence.contains("not in the Files app"))
    }

    @Test("Ferry's iCloud folder, a picked folder, a vault and a server each say what they are")
    func others() {
        let cloud = container + "/Library/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents/Scans"
        let own = PlaceWhere.of(device(cloud, kind: .iCloud))
        #expect(own.sentence.contains("iCloud Drive › Ferry › Scans"))
        #expect(own.filesURL != nil)
        let picked = PlaceWhere.of(
            device("/private/var/mobile/Containers/Shared/AppGroup/1/File Provider Storage/X", bookmark: true))
        #expect(picked == .picked(inICloud: false))
        #expect(picked.filesURL == nil)
        #expect(PlaceWhere.of(device("", kind: .vault)) == .vault)
        #expect(PlaceWhere.of(device("share/files", kind: .remote)) == .server)
    }

    @Test("a space in a folder's name survives in the link")
    func spaces() throws {
        let url = try #require(PlaceWhere.of(device(container + "/Documents/UI Test To")).filesURL)
        #expect(url.absoluteString.hasSuffix("/Documents/UI%20Test%20To"))
        #expect(url.absoluteString.hasPrefix("shareddocuments:///"))
    }
}

@Suite("One-tap sync: what a folder's menu offers, and where the other side goes")
@MainActor
struct QuickSyncTests {
    private static let documents = "/var/mobile/Containers/Data/Application/0000/Documents"

    private func place(
        _ id: Int64, _ name: String, _ kind: LocationKind, path: String = "", parent: Int64? = nil,
        parentPath: String? = nil
    ) -> LocationRecord {
        LocationRecord(
            id: id, name: name, kind: kind, connectionId: kind == .remote ? 1 : nil, path: path, vaultId: nil,
            hasBookmark: false, abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: parent != nil,
            parentLocationId: parent, parentPath: parentPath)
    }

    private var places: [LocationRecord] {
        [
            place(1, "On My iPhone", .device, path: Self.documents),
            place(2, "NAS", .remote, path: "files"),
            place(3, "Papers", .vault),
            place(
                4, "Hidden", .device,
                path: "/var/mobile/Containers/Data/Application/0000/Library/Application Support/Private/X"),
        ]
    }

    private func scene(_ destination: QuickSync.Destination? = nil) -> QuickSync.Scene {
        QuickSync.Scene(syncs: [], locations: places, destination: destination)
    }

    @Test("with nowhere known to sync to, a folder here is asked about; with somewhere, it is one tap")
    func destinationKnownOrNot() {
        #expect(QuickSync.offer(locationId: 1, path: "Photos", in: scene()) == .choose)
        let nas = QuickSync.Destination(locationId: 2, folder: "Backups")
        #expect(
            QuickSync.offer(locationId: 1, path: "/Trips/Photos/", in: scene(nas))
                == .syncTo(destination: nas, path: "Backups/Photos", label: "NAS › Backups"))
        // The top of a place goes by the place's name.
        let top = QuickSync.Destination(locationId: 2, folder: "")
        #expect(
            QuickSync.offer(locationId: 1, path: "", in: scene(top))
                == .syncTo(destination: top, path: "On My iPhone", label: "NAS"))
    }

    @Test("a folder on a server comes down to Ferry's own folder, whatever else is remembered")
    func remoteComesHere() {
        let own = QuickSync.Destination(locationId: 1, folder: "")
        let remembered = QuickSync.Destination(locationId: 2, folder: "Backups")
        #expect(
            QuickSync.offer(locationId: 2, path: "Films/2026", in: scene(remembered))
                == .syncTo(destination: own, path: "2026", label: "On My iPhone"))
        // With no folder of Ferry's own among the places, it is asked.
        var none = scene()
        none.locations.removeAll { $0.id == 1 }
        #expect(QuickSync.offer(locationId: 2, path: "Films", in: none) == .choose)
        // A private folder is not Ferry's own folder for this.
        #expect(QuickSync.ownFolder(in: places)?.id == 1)
    }

    @Test("one tap never sends a folder into itself, a vault's inside anywhere, or anything into a locked vault")
    func refusals() {
        let here = QuickSync.Destination(locationId: 1, folder: "Photos")
        #expect(QuickSync.offer(locationId: 1, path: "Photos", in: scene(here)) == .choose, "into itself")
        let beside = QuickSync.Destination(locationId: 1, folder: "Synced")
        #expect(
            QuickSync.offer(locationId: 1, path: "Photos", in: scene(beside))
                == .syncTo(destination: beside, path: "Synced/Photos", label: "On My iPhone › Synced"))
        #expect(QuickSync.offer(locationId: 1, path: "Synced", in: scene(beside)) == .choose, "its own parent")
        let nas = QuickSync.Destination(locationId: 2, folder: "")
        #expect(QuickSync.offer(locationId: 3, path: "Taxes", in: scene(nas)) == .choose, "a vault's inside")
        var locked = scene(nas)
        locked.locked = [3: "Papers"]
        #expect(QuickSync.offer(locationId: 3, path: "", in: locked) == .refused(.lockedVault("Papers")))
        #expect(QuickSync.offer(locationId: 1, path: ".sync-trash/2026-12-21", in: scene(nas)) == .refused(.ferrysOwn))
        // A destination that is gone, or is a locked vault, is no destination.
        #expect(
            QuickSync.offer(locationId: 1, path: "Photos", in: scene(.init(locationId: 99, folder: ""))) == .choose)
        locked.destination = .init(locationId: 3, folder: "")
        #expect(QuickSync.offer(locationId: 1, path: "Photos", in: locked) == .choose)
    }

    @Test("where a sync's second folder is, is where the next folder goes: beside it")
    func remembering() {
        let folder = place(9, "x", .remote, parent: 2, parentPath: "/Backups/Photos/")
        let all = places + [folder]
        #expect(QuickSync.destination(after: folder, among: all) == .init(locationId: 2, folder: "Backups"))
        #expect(QuickSync.destination(after: places[1], among: all) == .init(locationId: 2, folder: ""))
        #expect(QuickSync.destination(after: places[3], among: all) == nil, "a private folder")
        #expect(QuickSync.destination(after: places[2], among: all) == nil, "a vault")
        #expect(QuickSync.Destination(argument: "2:Backups/Old") == .init(locationId: 2, folder: "Backups/Old"))
        #expect(QuickSync.Destination(argument: "1") == .init(locationId: 1, folder: ""))
        #expect(QuickSync.Destination(argument: "x") == nil)
    }

    @Test("a folder that is a sync's first folder is offered Sync Now, or Stop Sync while one runs")
    func carried() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        var scene = session.quickScene
        scene.destination = nil
        for sync in session.syncs {
            let hub = try #require(session.location(sync.sync.settings.hubLocationId))
            let top = try #require(SyncPlaces.place(of: hub, among: session.locations))
            guard scene.locked[top.id] == nil else { continue }
            let offer = QuickSync.offer(locationId: top.id, path: SyncPlaces.folder(of: hub), in: scene)
            // Two samples may share a first folder: either is an honest answer.
            switch offer {
            case .syncNow(_, _, let partOf): #expect(!partOf, "\(sync.sync.settings.name): \(offer)")
            case .stop: break
            default: Issue.record("\(sync.sync.settings.name) is not offered Sync Now: \(offer)")
            }
        }
    }

    @Test("one tap makes the sync, names it after the folder, starts it, says so, and remembers where")
    func oneTap() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let app = AppModel(core: core)
        _ = try await core.createFolder(locationId: 1, path: "One Tap")
        _ = try await core.createFolder(locationId: 1, path: "Synced")
        let destination = QuickSync.Destination(locationId: 1, folder: "Synced")
        let before = session.syncs.count
        await session.quickSync(locationId: 1, path: "One Tap", to: destination, app: app)
        #expect(session.problem == nil)
        #expect(session.syncs.count == before + 1)
        let made = try #require(session.syncs.first { $0.sync.settings.name == "One Tap" })
        #expect(made.sync.settings.mode == .twoWay)
        #expect(!made.sync.settings.reviewFirstRun)
        let target = try #require(made.targets.first.flatMap { session.location($0.locationId) })
        #expect(SyncPlaces.folder(of: target) == "Synced/One Tap")
        #expect(session.quickNotice?.syncId == made.sync.id)
        #expect(session.quickNotice?.text.contains("Syncing One Tap to") == true)
        // It runs, and with nothing to disagree about it asks nothing.
        await SyncFixture.eventually("the one-tap sync ran") {
            session.sync(made.sync.id)?.lastRun != nil && !session.canCancel(made.sync.id)
        }
        #expect(session.status(of: try #require(session.sync(made.sync.id))) != .needsApproval)
        // The folder is now offered Sync Now.
        #expect(
            QuickSync.offer(locationId: 1, path: "One Tap", in: session.quickScene)
                == .syncNow(syncId: made.sync.id, name: "One Tap", partOf: false))
        // Cancel takes the sync away again and says what became of the files.
        await session.cancelQuickSync(made.sync.id, core: core)
        #expect(session.sync(made.sync.id) == nil)
        #expect(session.quickNotice?.syncId == nil)
        #expect(session.quickNotice?.text.contains("stays where it is") == true)
    }
}

@Suite("The signs of a vault in a folder's listing")
struct VaultSignsTests {
    private func find(_ entries: [(String, Bool)]) -> VaultSigns.Finding? {
        VaultSigns.find(in: entries.map { (name: $0.0, isFolder: $0.1) })
    }

    @Test("the settings file, the key file and the folder d together are a vault")
    func present() {
        #expect(find([("vault.cryptomator", false), ("masterkey.cryptomator", false), ("d", true)]) == .vault)
        // What else is in the folder changes nothing: Cryptomator leaves a
        // note for whoever opens it, and backups of the key.
        #expect(
            find([
                ("IMPORTANT.rtf", false), ("d", true), ("masterkey.cryptomator", false),
                ("masterkey.cryptomator.1A2B3C4D.bkup", false), ("vault.cryptomator", false),
            ]) == .vault)
    }

    @Test("the key file and d without the settings file are a vault of the older format")
    func legacy() {
        #expect(find([("masterkey.cryptomator", false), ("d", true), ("m", true)]) == .legacy)
    }

    @Test("a vault with its key file or its d folder missing is said to be exactly that")
    func incomplete() {
        #expect(find([("vault.cryptomator", false), ("d", true)]) == .incomplete(missing: "masterkey.cryptomator"))
        #expect(find([("vault.cryptomator", false), ("masterkey.cryptomator", false)]) == .incomplete(missing: "d"))
    }

    @Test("a file that merely has one of the names, in an ordinary folder, is not a vault")
    func merelyNamed() {
        #expect(find([("vault.cryptomator", false), ("Notes.txt", false), ("Photos", true)]) == nil)
        #expect(find([("masterkey.cryptomator", false), ("Notes.txt", false)]) == nil)
        #expect(find([("d", true), ("e", true)]) == nil)
        // The names the wrong way round: a folder called like the file, a file called d.
        #expect(find([("vault.cryptomator", true), ("masterkey.cryptomator", true), ("d", true)]) == nil)
        #expect(find([("Vault.Cryptomator", false), ("MASTERKEY.cryptomator", false), ("D", true)]) == nil)
        #expect(find([]) == nil)
    }
}

@Suite("A folder picked in the system's picker: its name, and whether it is Ferry's own")
struct PickedFolderTests {
    private let app = "/private/var/mobile/Containers/Data/Application/1A2B/Documents"

    @Test("an app's own folder is offered the app's name, not the Documents it is on disk")
    func appRoot() {
        #expect(PickedFolderName.name(shown: "Pages", onDisk: "Documents") == "Pages")
        #expect(PickedFolderName.appFolder(holding: app)?.below == "")
    }

    @Test("a folder deeper in another app's folder is offered the app and the folder")
    func deeper() {
        let inside = PickedFolderName.appFolder(holding: app + "/Scans/2026")
        #expect(inside?.root == app)
        #expect(inside?.below == "Scans/2026")
        #expect(PickedFolderName.name(shown: "2026", onDisk: "2026", app: "Scanner") == "Scanner › 2026")
        // The app's name unread: the folder's own.
        #expect(PickedFolderName.name(shown: "2026", onDisk: "2026", app: nil) == "2026")
    }

    @Test("a plain folder keeps its name, and one with no shown name falls back to the name on disk")
    func plain() {
        #expect(PickedFolderName.name(shown: "Holiday", onDisk: "Holiday") == "Holiday")
        #expect(PickedFolderName.name(shown: nil, onDisk: "Holiday") == "Holiday")
        #expect(PickedFolderName.name(shown: "  ", onDisk: "Holiday") == "Holiday")
        #expect(PickedFolderName.appFolder(holding: "/private/var/mobile/Library/Mobile Documents/x/Documents") == nil)
        #expect(PickedFolderName.appFolder(holding: "/Volumes/USB/Documents") == nil)
    }

    @Test("Ferry's own folder is known however its path is spelt, and so is a folder inside it")
    func ownFolder() {
        let own = "/var/mobile/Containers/Data/Application/1A2B/Documents"
        #expect(PickedFolderName.below(app, in: own) == "")
        #expect(PickedFolderName.below(own + "/", in: app) == "")
        #expect(PickedFolderName.below(app + "/Photos/2026", in: own) == "Photos/2026")
        #expect(PickedFolderName.below("/var/mobile/Containers/Data/Application/9Z9Z/Documents", in: own) == nil)
        #expect(PickedFolderName.below(own + "s", in: own) == nil, "a name that only begins the same")
        #expect(PickedFolderName.below("/var/mobile", in: own) == nil, "the folder above")
    }
}

@Suite("Ferry's own folder, added a second time as a picked folder")
@MainActor
struct OwnFolderDuplicateTests {
    private let documents = "/var/mobile/Containers/Data/Application/1A2B/Documents"

    private func device(_ id: Int64, _ name: String, _ path: String, picked: Bool) -> LocationRecord {
        LocationRecord(
            id: id, name: name, kind: .device, connectionId: nil, path: path, vaultId: nil, hasBookmark: picked,
            abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: false, parentLocationId: nil,
            parentPath: nil)
    }

    @Test("a picked folder that is Ferry's Documents, or inside it, is found; the built-in one and other apps' are not")
    func detection() {
        let own = device(1, "On My iPad", documents, picked: false)
        let whole = device(2, "Documents", "/private" + documents, picked: true)
        let inside = device(3, "Photos", documents + "/Photos", picked: true)
        let other = device(4, "Pages", "/var/mobile/Containers/Data/Application/9Z9Z/Documents", picked: true)
        let found = OwnFolderDuplicate.find(in: [own, whole, inside, other], documents: documents, own: 1)
        #expect(found.map(\.location.id) == [2, 3])
        #expect(found.map(\.below) == ["", "Photos"])
        #expect(OwnFolderDuplicate.find(in: [own, whole], documents: nil, own: 1).isEmpty)
    }

    @Test("a picked folder that is Ferry's own says it is in the Files app under Ferry")
    func whereItIs() {
        PlaceWhere.ownDocuments = documents
        defer { PlaceWhere.ownDocuments = nil }
        let whole = device(2, "Documents", "/private" + documents, picked: true)
        #expect(PlaceWhere.of(whole, inside: "Photos").sentence.contains("Ferry › Photos"))
        let other = device(4, "Pages", "/var/mobile/Containers/Data/Application/9Z9Z/Documents", picked: true)
        #expect(PlaceWhere.of(other) == .picked(inICloud: false))
    }

    @Test("switching moves each sync's side to the built-in folder and changes nothing else about it")
    func repoint() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let sync = try #require(session.syncs.first)
        let hub = sync.sync.settings.hubLocationId
        let changes = try #require(OwnFolderDuplicate.repoint(session.syncs, from: hub, to: 9_999))
        #expect(!changes.isEmpty)
        for change in changes {
            let before = try #require(session.sync(change.syncId)).sync.settings
            #expect(change.draft.hubLocationId == (before.hubLocationId == hub ? 9_999 : before.hubLocationId))
            #expect(!change.draft.targetLocationIds.contains(hub))
            #expect(change.draft.name == before.name)
            #expect(change.draft.mode == before.mode)
            #expect(change.draft.triggers == before.triggers)
            #expect(change.draft.filterText == before.filterText)
            #expect(change.draft.reviewFirstRun == before.reviewFirstRun)
        }
        #expect(OwnFolderDuplicate.repoint(session.syncs, from: 123_456, to: 9_999)?.isEmpty == true)
        // A sync that would end with the same folder on both sides is not made.
        let target = try #require(sync.targets.first?.locationId)
        #expect(OwnFolderDuplicate.repoint([sync], from: hub, to: target) == nil)
    }
}

@Suite("Moving a sync's folder between hidden and the Files app")
@MainActor
struct FolderVisibilityTests {
    private let documents = "/c/Documents"
    private let support = "/c/Library/Application Support"

    private func device(_ name: String, _ path: String, picked: Bool = false, hidden: Bool = false) -> LocationRecord {
        LocationRecord(
            id: 7, name: name, kind: .device, connectionId: nil, path: path, vaultId: nil, hasBookmark: picked,
            abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: hidden, parentLocationId: nil,
            parentPath: nil)
    }

    @Test("a hidden folder can be shown, a shown one hidden, and nothing else can be moved")
    func directions() {
        func direction(_ location: LocationRecord) -> FolderVisibility.Direction? {
            FolderVisibility.direction(for: location, documents: documents, support: support)
        }
        #expect(direction(device("Photos (Hidden from Other Apps)", support + "/Private/Photos")) == .show)
        #expect(direction(device("Photos", documents + "/Photos")) == .hide)
        // Ferry's own folder itself, a deeper folder, a picked one, a sync's sub-folder, another app's.
        #expect(direction(device("On My iPad", documents)) == nil)
        #expect(direction(device("Deep", documents + "/A/B")) == nil)
        #expect(direction(device("Picked", documents + "/Photos", picked: true)) == nil)
        #expect(direction(device("Sub", documents + "/Photos", hidden: true)) == nil)
        #expect(direction(device("Other", "/other/Documents/Photos")) == nil)
    }

    @Test("the folder keeps its name, takes a free one on a clash, and the location loses or gains the words")
    func destinations() {
        let hidden = device("Photos (Hidden from Other Apps)", support + "/Private/Photos")
        let shown = FolderVisibility.destination(
            for: hidden, .show, documents: documents, support: support, taken: ["photos", "Photos 2"])
        #expect(shown.path == documents + "/Photos 3")
        #expect(shown.name == "Photos")
        let old = device("Photos (Private in Ferry)", support + "/Private/Photos")
        #expect(
            FolderVisibility.destination(for: old, .show, documents: documents + "/", support: support, taken: [])
                .path == documents + "/Photos")
        let back = FolderVisibility.destination(
            for: device("Photos", documents + "/Photos"), .hide, documents: documents, support: support, taken: [])
        #expect(back.path == support + "/Private/Photos")
        #expect(back.name == "Photos (Hidden from Other Apps)")
    }
}

@Suite("Removing something with what depends on it")
@MainActor
struct RemovalPlanTests {
    private func world() async throws -> (
        core: any CoreClient, locations: [LocationRecord], vaults: [VaultRecord], syncs: [SyncOverview],
        connections: [ConnectionRecord]
    ) {
        let core = SyncFixture.core()
        return (
            core, try await core.locations(), try await core.vaults().map(\.vault), try await core.syncs(),
            try await core.connections()
        )
    }

    @Test("a location's plan names every sync that uses it, and the button says how many")
    func location() async throws {
        let world = try await world()
        let sync = try #require(world.syncs.first)
        let hub = sync.sync.settings.hubLocationId
        let plan = try #require(
            RemovalPlan.make(.location(hub), locations: world.locations, vaults: world.vaults, syncs: world.syncs))
        let users = world.syncs.filter {
            $0.sync.settings.hubLocationId == hub || $0.targets.contains { $0.locationId == hub }
        }
        #expect(Set(users.map(\.sync.id)).isSubset(of: Set(plan.syncs.map(\.id))))
        #expect(plan.locations.last?.id == hub)
        #expect(plan.action.contains("Remove Location and"))
        #expect(plan.message().contains(sync.sync.settings.name))
        #expect(plan.message().contains("No file is deleted"))
        // A running one is said, and stopped first.
        let running = try #require(
            RemovalPlan.make(
                .location(hub), locations: world.locations, vaults: world.vaults, syncs: world.syncs,
                running: [sync.sync.id]))
        #expect(running.running.contains(sync.sync.settings.name))
        #expect(running.message().contains("stopped first"))
    }

    @Test("a location nothing uses is removed alone, and says only that")
    func alone() throws {
        let location = LocationRecord(
            id: 50, name: "Spare", kind: .device, connectionId: nil, path: "/x/Spare", vaultId: nil,
            hasBookmark: false, abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: false,
            parentLocationId: nil, parentPath: nil)
        let plan = try #require(RemovalPlan.make(.location(50), locations: [location], vaults: [], syncs: []))
        #expect(plan.syncs.isEmpty && plan.vaults.isEmpty)
        #expect(plan.locations.map(\.id) == [50])
        #expect(plan.action == "Remove Location")
        #expect(RemovalPlan.make(.location(51), locations: [location], vaults: [], syncs: []) == nil)
    }

    @Test("a vault's storage takes the vault, and the vault's syncs, with it")
    func vaultStorage() async throws {
        let world = try await world()
        let vault = try #require(world.vaults.first)
        let plan = try #require(
            RemovalPlan.make(
                .location(vault.storageLocationId), locations: world.locations, vaults: world.vaults,
                syncs: world.syncs))
        #expect(plan.vaults.contains { $0.id == vault.id })
        #expect(plan.message().contains("its encrypted files stay"))
        // The vault's inside goes with the vault, not as a location of its own.
        if let inside = vault.locationId { #expect(!plan.locations.contains { $0.id == inside }) }
        let own = try #require(
            RemovalPlan.make(.vault(vault.id), locations: world.locations, vaults: world.vaults, syncs: world.syncs))
        #expect(own.vaults.isEmpty)
        #expect(own.action.hasPrefix("Remove Vault"))
    }

    @Test("a connection takes its locations; carried out, nothing of it is left and nothing else is gone")
    func connection() async throws {
        let world = try await world()
        let connection = try #require(
            world.connections.first { connection in world.locations.contains { $0.connectionId == connection.id } })
        let plan = try #require(
            RemovalPlan.make(
                .connection(connection.id), locations: world.locations, vaults: world.vaults, syncs: world.syncs,
                connections: world.connections))
        let on = world.locations.filter { $0.connectionId == connection.id }.map(\.id)
        #expect(Set(on).isSubset(of: Set(plan.locations.map(\.id))))
        try await plan.carryOut(core: world.core, syncsSession: nil)
        let after = try await world.core.locations()
        #expect(!after.contains { $0.connectionId == connection.id })
        #expect(try await !world.core.connections().contains { $0.id == connection.id })
        let left = Set(try await world.core.syncs().map(\.sync.id))
        #expect(left.isDisjoint(with: plan.syncs.map(\.id)))
        #expect(left.count == world.syncs.count - plan.syncs.count)
    }
}

@Suite("What is said of a connection")
struct ConnectionWordsTests {
    @Test("never reached, connected with how long ago, Tailscale off, needs sign-in")
    func words() {
        let now = Date(timeIntervalSince1970: 2_000_000)
        func words(_ state: ConnectionState, _ code: String? = nil, ago: TimeInterval? = nil) -> String {
            ConnectionStateLabel.words(
                state, code: code, lastSuccessMs: ago.map { Int64((now.timeIntervalSince1970 - $0) * 1000) }, now: now)
        }
        #expect(words(.unknown) == "Not checked yet")
        #expect(words(.ok) == "Connected")
        #expect(words(.ok, ago: 10) == "Connected")
        #expect(words(.ok, ago: 300).hasPrefix("Connected · "))
        #expect(words(.unreachable, "store.unreachable.tailscale_off", ago: 300) == "Tailscale is off")
        #expect(words(.unreachable, "store.unreachable") == "Can't reach it")
        #expect(words(.needsSignIn, "store.auth") == "Needs sign-in")
    }
}
