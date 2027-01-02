import FerryCore
import Foundation
import Runestone
import Testing
import UIKit

@testable import Ferry

@Suite("The editor's languages, colours and brackets (SPEC §22.2)")
@MainActor
struct EditorLanguageTests {
    @Test("A language is chosen by extension; an unknown one is plain")
    func languages() {
        #expect(SyntaxLanguage(extension: "swift") == .swift)
        #expect(SyntaxLanguage(extension: "RS") == .rust)
        #expect(SyntaxLanguage(extension: "json") == .json)
        #expect(SyntaxLanguage(extension: "md") == .markdown)
        #expect(SyntaxLanguage(extension: "h") == .c)
        #expect(SyntaxLanguage(extension: "tsx") == .typescript)
        #expect(SyntaxLanguage(extension: "yml") == .yaml)
        #expect(SyntaxLanguage(extension: "svg") == .html)
        #expect(SyntaxLanguage(extension: "txt") == .plain)
        #expect(SyntaxLanguage(extension: "sql") == .plain, "no grammar is linked for it")
        #expect(SyntaxLanguage.plain.grammar == nil)
    }

    @Test(
        "Every language but plain has its grammar linked, and the editor takes each", arguments: SyntaxLanguage.allCases
    )
    func grammars(language: SyntaxLanguage) {
        let view = TextView(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        view.text = "let name = \"let it be\" // let go\n# Title\n{ \"a\": [1, 2] }\n"
        if let grammar = language.grammar {
            view.setLanguageMode(TreeSitterLanguageMode(language: grammar, languageProvider: EmbeddedLanguages()))
        } else {
            #expect(language == .plain)
            view.setLanguageMode(PlainTextLanguageMode())
        }
        view.layoutIfNeeded()
        #expect(view.text.hasPrefix("let name"), "colouring never changes the text")
    }

    @Test("A language inside another is found by the name it goes by there")
    func embedded() {
        let provider = EmbeddedLanguages()
        #expect(provider.treeSitterLanguage(named: "markdown_inline") != nil)
        #expect(provider.treeSitterLanguage(named: "javascript") != nil)
        #expect(provider.treeSitterLanguage(named: "sh") != nil)
        #expect(provider.treeSitterLanguage(named: "swift") != nil)
        #expect(provider.treeSitterLanguage(named: "cobol") == nil)
        #expect(SyntaxLanguage(embedded: "js") == .javascript)
        #expect(SyntaxLanguage(embedded: "c++") == .cpp)
        #expect(SyntaxLanguage(embedded: "nonsense") == .plain)
    }

    @Test("The grammars' names for runs of text become the editor's tokens")
    func tokens() {
        #expect(SyntaxToken(highlightName: "keyword") == .keyword)
        #expect(SyntaxToken(highlightName: "keyword.function") == .keyword)
        #expect(SyntaxToken(highlightName: "string.special") == .string)
        #expect(SyntaxToken(highlightName: "comment") == .comment)
        #expect(SyntaxToken(highlightName: "number") == .number)
        #expect(SyntaxToken(highlightName: "function.method") == .function)
        #expect(SyntaxToken(highlightName: "type.builtin") == .type)
        #expect(SyntaxToken(highlightName: "text.title") == .heading)
        #expect(SyntaxToken(highlightName: "text.uri") == .link)
        #expect(SyntaxToken(highlightName: "variable") == nil, "plain names keep the text colour")

        let theme = EditorTheme()
        let light = UITraitCollection(userInterfaceStyle: .light)
        #expect(
            theme.textColor(for: "keyword")?.resolvedColor(with: light)
                == SyntaxToken.keyword.colour.resolvedColor(with: light))
        #expect(theme.textColor(for: "variable") == nil)
        #expect(theme.fontTraits(for: "keyword").contains(.bold))
        #expect(theme.fontTraits(for: "comment").contains(.italic))
    }

    @Test("Every token's colour can be read on the page in both appearances (SPEC §22.7)")
    func contrast() {
        func luminance(_ colour: UIColor) -> Double {
            var (r, g, b, a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
            colour.getRed(&r, green: &g, blue: &b, alpha: &a)
            func channel(_ v: CGFloat) -> Double {
                let v = Double(v)
                return v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
        }
        for style in [UIUserInterfaceStyle.light, .dark] {
            let traits = UITraitCollection(userInterfaceStyle: style)
            let page = luminance(UIColor.systemBackground.resolvedColor(with: traits))
            for token in SyntaxToken.allCases where ![.comment, .punctuation].contains(token) {
                let ink = luminance(token.colour.resolvedColor(with: traits))
                let ratio = (max(ink, page) + 0.05) / (min(ink, page) + 0.05)
                #expect(ratio >= 4.5, "\(token) has \(ratio):1 in \(style == .dark ? "dark" : "light")")
            }
        }
    }

    @Test("The bracket beside the caret finds its partner, counting the ones nested between")
    func brackets() throws {
        let text = "f(a[1], { b: (c) })" as NSString
        let outer = try #require(BracketMatch.ranges(in: text, caret: 2))
        #expect(outer.0.location == 1)
        #expect(outer.1.location == text.length - 1)
        // Just after the last bracket: the same pair, found backwards.
        let back = try #require(BracketMatch.ranges(in: text, caret: text.length))
        #expect(back.0.location == 1 && back.1.location == text.length - 1)
        let square = try #require(BracketMatch.ranges(in: text, caret: 3))
        #expect(square.0.location == 3 && square.1.location == 5)
        #expect(BracketMatch.ranges(in: "no brackets" as NSString, caret: 3) == nil)
        #expect(BracketMatch.ranges(in: "(never closed" as NSString, caret: 0) == nil)
        #expect(BracketMatch.ranges(in: "" as NSString, caret: 0) == nil)
    }
}

@Suite("Unsaved text is kept against a crash, and a vault's never on disk (SPEC §22.2, §10.5)", .serialized)
@MainActor
struct EditorDraftTests {
    /// A draft store in a folder of its own.
    private func disk() -> (DiskDrafts, URL) {
        let folder = FileManager.default.temporaryDirectory.appending(path: "drafts-\(UUID().uuidString)")
        return (DiskDrafts(folder: folder), folder)
    }

    private func files(in folder: URL) -> [URL] {
        (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
    }

    private func open(
        _ core: PreviewCore, _ location: Int64, _ path: String, drafts: (any DraftKeeping)?
    ) async throws -> EditorModel {
        let item = try await BrowseFixture.item(core, location, path)
        let file = try await core.openFile(item: item) { _ in }
        let model = EditorModel(file: file, core: core, drafts: drafts)
        model.draftDelay = .milliseconds(10)
        model.load()
        return model
    }

    @Test("Typing is written to a draft; after a crash the file opens with the text offered back")
    func keptAndOffered() async throws {
        let core = BrowseFixture.core()
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }

        let first = try await open(core, 1, "Shopping.txt", drafts: drafts)
        #expect(first.offeredDraft == nil)
        first.isEditing = true
        first.text += "Lamp oil\n"
        await BrowseFixture.eventually("the draft is written") {
            drafts.draft(locationId: 1, path: "Shopping.txt") != nil
        }
        #expect(files(in: folder).count == 1)
        // The file itself is untouched.
        #expect(
            core.world.node(BrowseFixture.place(1, "Shopping.txt"))?.content
                == Data("Rope, 20 m\nBrass polish\nTea\n".utf8))

        // The app dies here. A new store over the same folder is what the
        // next launch has.
        let later = DiskDrafts(folder: folder)
        #expect(later.all().map(\.path) == ["Shopping.txt"])
        let second = try await open(core, 1, "Shopping.txt", drafts: later)
        let offered = try #require(second.offeredDraft)
        #expect(offered.text == "Rope, 20 m\nBrass polish\nTea\nLamp oil\n")
        #expect(!second.draftIsFromOlderFile)
        #expect(!second.isDirty, "nothing is put back unasked")

        second.restoreDraft()
        #expect(second.text == offered.text)
        #expect(second.isDirty && second.isEditing)
        #expect(await second.save())
        #expect(later.all().isEmpty, "a saved file has no draft")
        #expect(files(in: folder).isEmpty)
    }

    @Test("Leaving the app writes the draft at once; reverting or discarding removes it")
    func nowAndGone() async throws {
        let core = BrowseFixture.core()
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }
        let model = try await open(core, 1, "Shopping.txt", drafts: drafts)
        model.draftDelay = .seconds(60)
        model.text += "Wicks\n"
        #expect(drafts.all().isEmpty, "not yet: the pause has not passed")
        model.keepDraftNow()
        #expect(drafts.all().count == 1)
        model.revert()
        #expect(drafts.all().isEmpty)

        model.text += "Wicks\n"
        model.keepDraftNow()
        let again = try await open(core, 1, "Shopping.txt", drafts: drafts)
        #expect(again.offeredDraft != nil)
        again.discardDraft()
        #expect(again.offeredDraft == nil)
        #expect(drafts.all().isEmpty)
    }

    @Test("A draft of a file that has changed since says so")
    func olderFile() async throws {
        let core = BrowseFixture.core()
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }
        let model = try await open(core, 1, "Shopping.txt", drafts: drafts)
        model.text += "Wicks\n"
        model.keepDraftNow()
        _ = try core.world.write(
            BrowseFixture.place(1, "Shopping.txt"), content: Data("Changed elsewhere\n".utf8), replace: true)
        let again = try await open(core, 1, "Shopping.txt", drafts: drafts)
        #expect(again.offeredDraft != nil)
        #expect(again.draftIsFromOlderFile)
    }

    /// The connection now leads to another server, where a file of the same
    /// name has the same size and time.
    private func leadElsewhere(_ core: PreviewCore, _ location: Int64) {
        core.setup.change { state in
            for index in state.locations.indices where state.locations[index].id == location {
                state.locations[index].placeNumber += 1
            }
        }
    }

    private func content(_ core: PreviewCore) -> Data? {
        core.world.node(BrowseFixture.place(1, "Shopping.txt"))?.content
    }

    @Test("A text from before its connection led elsewhere is not saved over the file there without asking")
    func anotherPlace() async throws {
        let core = BrowseFixture.core()
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }
        let model = try await open(core, 1, "Shopping.txt", drafts: drafts)
        let there = content(core)
        model.text += "Wicks\n"
        leadElsewhere(core, 1)
        #expect(await model.save() == false)
        #expect(model.saveState == .changedUnderneath)
        #expect(content(core) == there)
        // The person says so, and from then on it is a file like any.
        #expect(await model.save(rule: .overwrite))
        model.text += "Oil\n"
        #expect(await model.save())
    }

    @Test("A draft from before its connection led elsewhere asks when it is put back and saved")
    func draftFromAnotherPlace() async throws {
        let core = BrowseFixture.core()
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }
        let first = try await open(core, 1, "Shopping.txt", drafts: drafts)
        first.text += "Wicks\n"
        first.keepDraftNow()
        leadElsewhere(core, 1)

        // As the real core opens a file of a server: as a working copy, of
        // the file that is there now.
        let item = try await BrowseFixture.item(core, 1, "Shopping.txt")
        var file = try await core.openFile(item: item) { _ in }
        file.workingCopy = "copy"
        let model = EditorModel(file: file, core: core, drafts: drafts)
        model.load()
        #expect(model.draftIsFromOlderFile)
        model.restoreDraft()
        #expect(model.file.workingCopy == nil, "the core would compare with the file that is there now")
        // Closed once more, unsaved: it is still a text from the old place.
        model.keepDraftNow()
        #expect(drafts.all().first?.seenPlace == 0)
        let there = content(core)
        #expect(await model.save() == false)
        #expect(model.saveState == .changedUnderneath)
        #expect(await model.save(rule: .keepBoth))
        #expect(model.savedAs != nil)
        #expect(content(core) == there, "Keep Both leaves the file there alone")
    }

    @Test("A draft from before places had numbers is of the first place")
    func draftWithoutPlace() throws {
        let old = #"{"locationId":1,"path":"a.txt","text":"x","keptAtMs":1,"seenSize":1}"#
        let draft = try JSONDecoder().decode(EditorDraft.self, from: Data(old.utf8))
        #expect(draft.seen.place == 0)
        #expect(draft.seen.matches(FileStamp(size: 1, modifiedMs: nil, version: nil, place: 0)))
        #expect(!draft.seen.matches(FileStamp(size: 1, modifiedMs: nil, version: nil, place: 1)))
    }

    @Test("A draft on disk is protected, left out of backups, and named by nothing a person could read")
    func onDisk() throws {
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }
        drafts.keep(
            EditorDraft(
                locationId: 1, path: "Letters/To the harbour master.txt", text: "Dear Sir", keptAtMs: 1, seenSize: 8,
                seenModifiedMs: 2, seenVersion: "v1"))
        let file = try #require(files(in: folder).first)
        #expect(!file.lastPathComponent.contains("harbour"))
        #expect(!file.lastPathComponent.contains("Letters"))
        var kept = folder
        kept.removeCachedResourceValue(forKey: .isExcludedFromBackupKey)
        #expect(try kept.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
        #expect(drafts.draft(locationId: 1, path: "Letters/To the harbour master.txt")?.text == "Dear Sir")
        drafts.remove(locationId: 1, path: "Letters/To the harbour master.txt")
        #expect(files(in: folder).isEmpty)
    }

    @Test("A vault's files, and those of a folder inside one, may never have a draft on disk")
    func vaultsStayInMemory() async throws {
        let core = BrowseFixture.core()
        let locations = try await core.locations()
        let vaults = locations.filter { $0.kind == .vault || $0.vaultId != nil }
        #expect(!vaults.isEmpty, "the sample has a vault")
        for vault in vaults {
            #expect(!EditorDrafts.mayKeepOnDisk(locationId: vault.id, among: locations), "\(vault.name)")
            #expect(EditorDrafts.keeper(locationId: vault.id, among: locations) is MemoryDrafts)
        }
        let plain = try #require(locations.first { $0.id == 1 })
        #expect(EditorDrafts.mayKeepOnDisk(locationId: plain.id, among: locations))
        #expect(EditorDrafts.keeper(locationId: plain.id, among: locations) is DiskDrafts)
        // A location nobody knows is not vouched for.
        #expect(!EditorDrafts.mayKeepOnDisk(locationId: 4_040, among: locations))
        #expect(!EditorDrafts.mayKeepOnDisk(locationId: 1, among: []))
    }

    @Test("Editing a file in a vault writes nothing of it to the drafts folder, and locking forgets what memory held")
    func vaultEditWritesNothing() async throws {
        let core = BrowseFixture.core()
        let locations = try await core.locations()
        // Travel (7) is an unlocked vault in the sample.
        let vault = try #require(locations.first { $0.id == 7 })
        #expect(vault.kind == .vault)
        let text = try await BrowseFixture.item(core, 7, "Itinerary.md")

        let onDisk = EditorDrafts.folder
        let before = Set(files(in: onDisk).map(\.lastPathComponent))
        let keeper = EditorDrafts.keeper(locationId: 7, among: locations)
        let model = try await open(core, 7, text.path, drafts: keeper)
        model.text += "SECRET-ITINERARY-LINE\n"
        model.keepDraftNow()
        #expect(
            EditorDrafts.memory.draft(locationId: 7, path: text.path)?.text.contains("SECRET-ITINERARY-LINE") == true)

        let after = files(in: onDisk)
        #expect(Set(after.map(\.lastPathComponent)) == before, "nothing new in the drafts folder")
        for file in after {
            let bytes = (try? Data(contentsOf: file)) ?? Data()
            #expect(bytes.range(of: Data("SECRET-ITINERARY-LINE".utf8)) == nil)
        }
        #expect(EditorDrafts.disk.draft(locationId: 7, path: text.path) == nil)

        // Removing the vault forgets them.
        EditorDrafts.memory.forget(in: [7])
        #expect(EditorDrafts.memory.draft(locationId: 7, path: text.path) == nil)
    }

    @Test("Browse offers a draft found at launch, and forgets one whose location is gone")
    func offeredAtLaunch() async throws {
        let core = BrowseFixture.core()
        let (drafts, folder) = disk()
        defer { try? FileManager.default.removeItem(at: folder) }
        drafts.keep(
            EditorDraft(
                locationId: 404, path: "gone.txt", text: "x", keptAtMs: 1, seenSize: nil, seenModifiedMs: nil,
                seenVersion: nil))
        drafts.keep(
            EditorDraft(
                locationId: 1, path: "Shopping.txt", text: "Rope\n", keptAtMs: 2, seenSize: nil, seenModifiedMs: nil,
                seenVersion: nil))
        let services = BrowseServices(core: core, drafts: drafts, lastPlace: nil)
        await services.reloadDefinitions()
        services.offerKeptDraft()
        let offered = try #require(services.keptDraft)
        #expect(offered.path == "Shopping.txt")
        #expect(drafts.all().map(\.path) == ["Shopping.txt"], "the orphan was removed")

        await services.openKeptDraft(offered)
        #expect(services.keptDraft == nil)
        #expect(services.viewer?.items.map(\.path) == ["Shopping.txt"])
        #expect(drafts.all().count == 1, "opening does not discard: the editor offers the text")

        services.viewer = nil
        services.offerKeptDraft()
        services.discardKeptDraft(try #require(services.keptDraft))
        #expect(drafts.all().isEmpty)
    }
}

@Suite("Where working copies are")
struct WorkingCopyPlaceTests {
    /// SPEC §9.3: not in the caches, and not in the backup.
    @Test("working copies lie with the app's data and are left out of the backup")
    func place() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "folders-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        func path(_ name: String) -> String { root.appending(path: name).path(percentEncoded: false) }
        let folders = AppFolders(
            config: CoreConfig(
                documentsDir: path("Documents"), supportDir: path("Support"), cachesDir: path("Caches"),
                tempDir: path("tmp")))
        folders.leaveWorkingCopiesOutOfBackup()
        var kept = folders.workingCopies
        #expect(kept.path(percentEncoded: false).hasPrefix(path("Support")))
        kept.removeCachedResourceValue(forKey: .isExcludedFromBackupKey)
        #expect(try kept.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
    }
}
