import FerryCore
import Foundation
import Testing
import UIKit

@testable import Ferry

/// Paths as a device spells them (the owner's report, 2026-12-28), and
/// answers as the system has been seen to give them.
private enum Seen {
    static let id = "2A6A7975-6CE1-40F0-B7D0-18A6E64C0D89"
    static let app = "/private/var/mobile/Containers/Data/Application/\(id)/Documents"
    static let provider = "/private/var/mobile/Containers/Shared/AppGroup/\(id)/File Provider Storage"
    static let cloud = "/private/var/mobile/Library/Mobile Documents"
    static let cloudDrive = cloud + "/com~apple~CloudDocs"
}

@Suite("What a picked folder is called (SPEC §8.1)")
struct PickedNameTests {
    private func decide(_ path: String, _ answers: [String?] = [], app: String? = nil) -> PickedName {
        PickedName.decide(
            PickedPlace.of(path), onDisk: path.split(separator: "/").last.map(String.init) ?? "",
            answers: answers, app: app, pad: true)
    }

    @Test("Documents is never the silent result, whatever the system answers")
    func neverDocuments() {
        let useless: [[String?]] = [
            [], [nil], ["Documents"], ["documents", nil], [Seen.id], [Seen.app], ["  "], ["Documents", Seen.id],
        ]
        for path in [Seen.app, Seen.cloud + "/iCloud~md~obsidian/Documents", "/private/var/mobile/Elsewhere/Documents"]
        {
            for answers in useless {
                let found = decide(path, answers)
                #expect(found.asks, "\(path) \(answers) was named \(found.name) without asking")
                #expect(PickedName.tells(found.name), "\(found.name) is suggested")
            }
        }
    }

    @Test("The app's name is used when any of the system's answers holds it")
    func answered() {
        #expect(decide(Seen.app, ["Documents", "Pages"]) == PickedName(name: "Pages", asks: false))
    }

    @Test("A folder inside an app's folder says which app, and asks when nobody knows")
    func inside() {
        let path = Seen.app + "/Scans/2026"
        #expect(decide(path, ["2026"], app: "Scanner") == PickedName(name: "2026 in Scanner", asks: false))
        #expect(decide(path, ["2026"]) == PickedName(name: "2026", asks: true))
    }

    @Test("An app's folder in iCloud Drive is suggested by its maker's name")
    func cloudApp() {
        let top = Seen.cloud + "/iCloud~md~obsidian/Documents"
        #expect(decide(top, ["Documents"]) == PickedName(name: "Obsidian", asks: true))
        #expect(decide(top, ["Obsidian Notes"]) == PickedName(name: "Obsidian Notes", asks: false))
        #expect(decide(top + "/Work", ["Work"]) == PickedName(name: "Work in Obsidian", asks: true))
    }

    @Test("Whole places have the bare names, and a plain folder its own")
    func places() {
        #expect(decide(Seen.cloudDrive) == PickedName(name: "iCloud Drive", asks: false))
        #expect(decide(Seen.cloudDrive + "/Taxes", ["Taxes"]) == PickedName(name: "Taxes", asks: false))
        #expect(decide(Seen.provider) == PickedName(name: "On My iPad", asks: true))
        #expect(decide(Seen.provider + "/Holiday") == PickedName(name: "Holiday", asks: false))
        #expect(decide("/private/var/mobile/Media/USB/Holiday") == PickedName(name: "Holiday", asks: false))
        #expect(WholePlace.iCloudDrive.isTop(Seen.cloudDrive))
        #expect(!WholePlace.iCloudDrive.isTop(Seen.cloudDrive + "/Taxes"))
        #expect(WholePlace.onDevice.isTop(Seen.provider))
        #expect(!WholePlace.onDevice.isTop(Seen.app))
    }

    @Test("What the report says of a folder holds no name and no ID")
    func facts() {
        let path = Seen.app + "/Secret Plans"
        let facts = FolderFacts(
            path: path, before: [.init(question: "localized name", value: "Secret Plans")],
            after: [
                .init(question: "localized name", value: Seen.id), .init(question: "display name", value: path),
                .init(question: "promised name", value: "Diary"), .init(question: "iCloud container", value: nil),
            ])
        let line = facts.line
        for word in ["Secret", "Plans", "Diary", Seen.id] { #expect(!line.contains(word), "\(line)") }
        #expect(line.contains("> Containers > Data > Application > <id> > <documents> > <folder>;"))
        #expect(line.contains("localized name as on disk"))
        #expect(line.contains("localized name an ID"))
        #expect(line.contains("another name (5 letters)"))
        #expect(FolderFacts.shape(Seen.cloud + "/iCloud~md~obsidian/Documents").hasSuffix("<container> > <documents>"))
    }

    @Test("A person's folder called what the system calls one of its own is still not named")
    func borrowedNames() {
        #expect(FolderFacts.shape(Seen.cloudDrive + "/Library/Data").hasSuffix("<iCloud Drive> > <folder> > <folder>"))
        #expect(FolderFacts.shape(Seen.app + "/Documents").hasSuffix("<id> > <documents> > <folder>"))
        let stick = FolderFacts.shape("/private/var/mobile/Stick/Shared/Documents")
        #expect(stick == "private > var > mobile > <folder> > <folder> > <folder>")
        #expect(FolderFacts.kind(of: "Documents", path: Seen.app + "/Library") == "<documents>")
    }

    @Test("A folder really picked and opened is asked about, and its last four answers are kept")
    func kept() throws {
        let name = "ferry.facts." + UUID().uuidString
        let store = try #require(UserDefaults(suiteName: name))
        defer { store.removePersistentDomain(forName: name) }
        let folder = URL.temporaryDirectory.appending(path: "Holiday Plans", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let answers = FolderFacts.ask(folder)
        #expect(answers.contains { $0.value == "Holiday Plans" })
        for _ in 0..<5 {
            FolderFacts.notePicked(FolderFacts(path: folder.path, before: answers, after: answers), store: store)
        }
        #expect(FolderFacts.picked(store).count == 4)
        #expect(!FolderFacts.picked(store).joined().contains("Holiday"))
    }

    @Test("The question is filled in already and has one button")
    @MainActor
    func question() {
        let alert = SystemFolderAsking.question(suggesting: "App Folder") { _ in }
        alert.loadViewIfNeeded()
        #expect(alert.textFields?.first?.text == "App Folder")
        #expect(alert.actions.map(\.title) == ["Save"])
    }
}

@Suite("Locations say what they are (SPEC §8.1)")
@MainActor
struct WholePlaceTests {
    /// Counts what was asked, and answers.
    private final class Asked: FolderAsking {
        func pickFile(startingAt: URL?) async -> URL? { nil }
        var names: [String] = []
        var starts: [URL?] = []
        var answer: String?
        var choice: URL?

        func pick(startingAt start: URL?) async -> URL? {
            starts.append(start)
            return choice
        }
        func name(suggesting suggestion: String) async -> String? {
            names.append(suggestion)
            return answer
        }
    }

    private func started(_ core: PreviewCore, _ asked: Asked) async -> SetupSession {
        let session = SetupSession(core: core, services: .preview(asking: asked))
        await session.start()
        return session
    }

    private func core() -> PreviewCore {
        PreviewCore(setup: PreviewSetup(scenario: .firstLocation, delay: .zero))
    }

    private func url(_ path: String) -> URL { URL(fileURLWithPath: path, isDirectory: true) }

    private func add(_ core: PreviewCore, _ name: String, _ path: String, picked: Bool = true) async throws -> Int64 {
        try await core.addLocation(
            draft: LocationDraft(
                name: name, connectionId: nil, path: path,
                bookmark: picked ? PreviewDeviceFolders.bookmark(for: path) : nil, createFolder: false, probe: false)
        ).id
    }

    @Test("An app's folder is asked about once; a folder inside it then says the app by itself")
    func asksOnce() async throws {
        let asked = Asked()
        asked.answer = " Obsidian "
        let session = await started(core(), asked)
        let top = try await session.addPickedFolder(url(Seen.app))
        #expect(top.name == "Obsidian")
        #expect(asked.names == ["App Folder"])
        let inside = try await session.addPickedFolder(url(Seen.app + "/Work"))
        #expect(inside.name == "Work in Obsidian")
        #expect(try await session.addPickedFolder(url(Seen.app)).id == top.id, "the same folder twice")
        #expect(asked.names.count == 1)
    }

    @Test("Closed or cleared, the question leaves the suggestion")
    func cleared() async throws {
        for answer in [nil, "", "  "] as [String?] {
            let asked = Asked()
            asked.answer = answer
            let session = await started(core(), asked)
            #expect(try await session.addPickedFolder(url(Seen.app)).name == "App Folder")
        }
    }

    @Test("A location already called Documents, or an ID, is asked about after launch; a chosen name is not")
    func existing() async throws {
        let core = core()
        let untold = try await add(core, "Documents", Seen.app)
        let cloud = try await add(core, "com~apple~CloudDocs", Seen.cloudDrive)
        let chosen = try await add(core, "My Notes", Seen.app + "/Notes")
        let asked = Asked()
        asked.answer = "VLC"
        let session = await started(core, asked)
        await session.namePickedFolders()
        #expect(session.location(untold)?.name == "VLC")
        #expect(session.location(cloud)?.name == "iCloud Drive")
        #expect(session.location(chosen)?.name == "My Notes")
        #expect(Set(asked.names) == ["App Folder"])
    }

    @Test("Ferry's own folders say Ferry: old default names are put right, a chosen one stays")
    func own() async throws {
        #expect(DeviceFolderName.corrected("On My iPad", pad: true) == "Ferry on My iPad")
        #expect(DeviceFolderName.corrected("On My iPhone", pad: true) == "Ferry on My iPad")
        #expect(DeviceFolderName.corrected("Ferry on My iPhone", pad: true) == "Ferry on My iPad")
        #expect(DeviceFolderName.corrected("Ferry on My iPad", pad: true) == nil)
        #expect(DeviceFolderName.corrected("My files", pad: true) == nil)
        let help = DeviceFolderName.fitted("Ferry on My iPhone, On My iPhone", pad: true)
        #expect(help == "Ferry on My iPad, On My iPad")

        let core = core()
        _ = try await core.renameLocation(id: 1, name: DeviceFolderName.current)
        let cloud = try await add(
            core, "iCloud Drive", Seen.cloud + "/iCloud~com~roadwaffle~ferry/Documents", picked: false)
        let session = await started(core, Asked())
        #expect(session.location(1)?.name == SetupSession.ownLocationName)
        #expect(session.location(1)?.deviceCaption == "Only Ferry's folder")
        #expect(session.location(cloud)?.name == "Ferry in iCloud Drive")
        #expect(session.location(cloud)?.deviceCaption == "Only Ferry's folder")

        _ = try await core.renameLocation(id: 1, name: "Kitchen")
        #expect(await started(core, Asked()).location(1)?.name == "Kitchen")
    }

    @Test("Use All of iCloud Drive opens at its top and has the bare name; asked again, it is there")
    func iCloudDrive() async throws {
        let asked = Asked()
        asked.choice = url(Seen.cloudDrive)
        let session = await started(core(), asked)
        let model = WholePlacesModel(session: session)
        let record = try #require(await model.use(.iCloudDrive))
        #expect(record.name == "iCloud Drive")
        #expect(record.deviceCaption == "All of iCloud Drive")
        #expect(asked.starts.first??.path.hasSuffix("/Mobile Documents/com~apple~CloudDocs") == true)
        #expect(model.isAdded(.iCloudDrive))
        #expect(await model.use(.iCloudDrive)?.id == record.id)
        #expect(asked.starts.count == 1)
        #expect(asked.names.isEmpty)
    }

    @Test("Use All of On My iPhone: the top, a folder inside, Ferry's own, and nothing chosen")
    func onDevice() async throws {
        let asked = Asked()
        let session = await started(core(), asked)
        let model = WholePlacesModel(session: session)
        #expect(await model.use(.onDevice) == nil)
        #expect(model.notes[.onDevice] != nil, "closing the picker says what can be done")
        #expect(model.problem == nil)

        let documents = try await session.core.folders().documentsDir
        #expect(asked.starts.first??.path == documents)
        asked.choice = url(documents)
        #expect(await model.use(.onDevice) == nil)
        #expect(session.ownFolderPicked == nil, "said beside the button, not in an alert too")
        #expect(session.locations.count == 1)

        asked.choice = url(Seen.provider + "/Holiday")
        #expect(await model.use(.onDevice)?.name == "Holiday")
        #expect(!model.isAdded(.onDevice))

        asked.choice = url(Seen.provider)
        #expect(await model.use(.onDevice)?.name == DeviceFolderName.current)
        #expect(model.isAdded(.onDevice))
        #expect(model.notes[.onDevice] == nil)
        #expect(asked.names.isEmpty)
    }

    @Test("The card shows once to an install past Welcome, and never after Welcome or once closed")
    func card() async {
        let core = core()
        let services = SetupServices.preview()
        services.defaults.welcomeDone = true
        let past = SetupSession(core: core, services: services)
        await past.start(launch: SetupLaunch())
        #expect(past.offersWholePlaces)
        past.dismissWholePlaces()
        let later = SetupSession(core: core, services: services)
        await later.start(launch: SetupLaunch())
        #expect(!later.offersWholePlaces)

        let fresh = SetupSession(
            core: PreviewCore(setup: PreviewSetup(scenario: .fresh, delay: .zero)), services: .preview())
        await fresh.start(launch: SetupLaunch())
        #expect(fresh.showsWelcome && !fresh.offersWholePlaces)
        fresh.finishWelcome()
        #expect(!fresh.offersWholePlaces)
        #expect(fresh.services.defaults.wholePlacesOffered)
    }

    @Test("On Welcome both places can be taken, one after the other, and then Continue")
    func welcome() async {
        let session = SetupSession(
            core: PreviewCore(setup: PreviewSetup(scenario: .fresh, delay: .zero)), services: .preview())
        await session.start(launch: SetupLaunch())
        let model = WelcomeModel(session: session, suggestedName: "Test")
        model.next()
        model.next()
        await model.useAll(of: .iCloudDrive)
        #expect(model.step == .location)
        #expect(model.location?.name == "iCloud Drive")
        await model.useAll(of: .onDevice)
        #expect(model.wholePlaces.isAdded(.iCloudDrive) && model.wholePlaces.isAdded(.onDevice))
        model.skipLocation()
        #expect(model.step == .done)
    }
}
