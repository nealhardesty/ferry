import FerryCore
import Foundation
import SwiftUI
import Testing

@testable import Ferry

/// A vault that locks takes its open files with it, and one that is being
/// read does not lock (SPEC §10.5).
@MainActor
@Suite("A file that is open as its vault locks")
struct VaultLockTests {
    /// Travel, unlocked, is the vault whose inside is location 7.
    private let inside: Int64 = 7

    private func services() async throws -> (PreviewCore, BrowseServices, Int64) {
        let core = BrowseFixture.core()
        let services = BrowseServices(core: core, drafts: EditorDrafts.memory, lastPlace: nil)
        services.start()
        await BrowseFixture.eventually("the vaults are not known") { !services.vaults.isEmpty && services.restored }
        return (core, services, try #require(services.insides[inside]))
    }

    private func request(_ core: PreviewCore, _ location: Int64, _ path: String) async throws -> ViewerRequest {
        ViewerRequest(items: [try await BrowseFixture.item(core, location, path)], index: 0)
    }

    @Test(
        "Whatever locks it, both panes close what is in the vault and nothing else",
        arguments: [
            LockReason.user, .idle, .appLock, .removed, .stopped,
        ])
    func closes(reason: LockReason) async throws {
        let (core, services, vault) = try await services()
        let deck = services.deck
        deck.openOther()
        deck.main.viewer = try await request(core, inside, "Passport scan.png")
        deck.second.viewer = try await request(core, 1, "Timetable 2026.pdf")
        // Text that was not saved asks nothing: it can be saved no more.
        deck.main.chrome.holdsClose = true
        deck.main.sheet = PaneSheetRequest(
            id: ViewerScreen.contentsSheet, isForm: false, content: AnyView(EmptyView()), closed: {})
        core.send(.vaultLocked(vaultId: vault, reason: reason))
        await BrowseFixture.eventually("the file is still shown") { deck.main.viewer == nil }
        #expect(!deck.main.chrome.holdsClose && deck.main.sheet == nil)
        #expect(deck.main.closedByLock == ClosedByLock(locationId: inside, reason: reason))
        #expect(deck.second.viewer != nil, "a file of another place was closed")
        #expect(deck.second.closedByLock == nil)
        core.send(.vaultUnlocked(vaultId: vault))
        await BrowseFixture.eventually("it still speaks of the lock") { deck.main.closedByLock == nil }
    }

    /// Whether the vault was unlocked in each list that another one replaced.
    @MainActor
    private final class Said {
        var unlocked: [Bool?] = []

        func follow(_ services: BrowseServices, inside: Int64) {
            withObservationTracking {
                _ = services.vaults
            } onChange: {
                // Called before the new list is there, by whoever sets it.
                MainActor.assumeIsolated {
                    self.unlocked.append(services.vault(inside: inside)?.unlocked)
                    self.follow(services, inside: inside)
                }
            }
        }
    }

    @Test("A vault that locks says so before its lists are read again")
    func rowSaysLocked() async throws {
        let (core, services, vault) = try await services()
        let said = Said()
        said.follow(services, inside: inside)
        // The sample core still holds it for unlocked, and so does the list
        // that is read from there: the one between says "locked".
        core.send(.vaultLocked(vaultId: vault, reason: .user))
        await BrowseFixture.eventually("the lists were not read again") { said.unlocked.count >= 2 }
        #expect(said.unlocked == [true, false])
    }

    @Test("The screen on which the vault was locked stays, and a zip of the vault goes")
    func sheetAndZip() async throws {
        let (core, services, vault) = try await services()
        let pane = services.pane
        pane.show(BrowseFixture.ref(inside))
        pane.push(
            .archive(ArchiveRef(archive: BrowseFixture.place(inside, "Old.zip"), inner: "", title: "Old.zip")))
        pane.sheet = PaneSheetRequest(id: "settings", isForm: true, content: AnyView(EmptyView()), closed: {})
        core.send(.vaultLocked(vaultId: vault, reason: .user))
        await BrowseFixture.eventually("the zip is still shown") { pane.path.isEmpty }
        #expect(pane.sheet != nil)
        #expect(pane.root == BrowseFixture.ref(inside), "the folder itself stays, and says that it is locked")
    }

    @Test("With Ferry itself the files close at once, before the core has said a word")
    func appLock() async throws {
        let (core, services, _) = try await services()
        services.pane.viewer = try await request(core, inside, "Itinerary.md")
        services.closeAllVaults()
        #expect(services.pane.viewer == nil)
        #expect(services.pane.closedByLock?.reason == .appLock)
    }

    @Test("What is read aloud out of a vault is silent at once, before any view has gone")
    func readAloud() async throws {
        let (core, services, _) = try await services()
        let request = try await request(core, inside, "Itinerary.md")
        let item = try #require(request.items.first)
        let reader = PDFReader(item: item, core: core, keepsBookmarks: false)
        services.pane.viewer = request
        services.pane.chrome.readers = [item: reader]
        reader.speech.start(at: 0)
        #expect(reader.speech.state == .speaking)
        services.closeAllVaults()
        #expect(reader.speech.state == .off)
    }

    @Test("Unsaved text waits in memory through a lock, and goes when the vault is removed")
    func text() async throws {
        let (core, services, vault) = try await services()
        let memory = MemoryDrafts()
        let item = try await BrowseFixture.item(core, inside, "Itinerary.md")
        func open() async throws -> EditorModel {
            let model = EditorModel(file: try await core.openFile(item: item) { _ in }, core: core, drafts: memory)
            model.load()
            return model
        }
        let model = try await open()
        let before = model.text
        model.text = before + "Cabin 12\n"
        let pane = services.pane
        pane.viewer = ViewerRequest(items: [item], index: 0)
        pane.chrome.keepText = { model.keepThroughLock() }
        core.send(.vaultLocked(vaultId: vault, reason: .appLock))
        await BrowseFixture.eventually("the file is still shown") { pane.viewer == nil }
        #expect(pane.chrome.keepText == nil)
        // No folder of the vault stands under it, to say so.
        #expect(services.notice != nil)

        let again = try await open()
        #expect(again.text == before + "Cabin 12\n" && again.isDirty && again.isEditing && again.offeredDraft == nil)
        #expect(await again.save())
        #expect(memory.all().isEmpty)

        // Kept where the app keeps it, and gone with the vault.
        EditorDrafts.memory.keep(
            EditorDraft(
                locationId: inside, path: "Itinerary.md", text: "x", keptAtMs: 1, seenSize: nil, seenModifiedMs: nil,
                seenVersion: nil))
        #expect(services.keepsText(in: inside) && !services.keepsText(in: 1))
        // Locked already, so that no word of a lock comes with it.
        _ = try await core.lockVault(id: vault)
        try await core.removeVault(id: vault)
        await BrowseFixture.eventually("the text outlived the vault") { !services.keepsText(in: inside) }
    }

    @Test("A vault hears of use at most once a minute, and more often when it locks sooner")
    func use() async throws {
        let (_, services, _) = try await services()
        let long = try #require(services.vaults.first { $0.unlocked })
        let pause = VaultUse.pause(lockAfter: long.lockAfterSecs)
        var time = ContinuousClock().now
        var asked = 0
        let use = VaultUse(now: { time }, ask: { _ in asked += 1 })
        let file = BrowseFixture.place(inside, "Itinerary.md")
        for _ in 0..<20 {
            use.used(file, in: long)
            time += pause / 10
        }
        #expect(asked == 2, "asked \(asked) times in twice its pause")
        use.forget(long.vault.id)
        use.used(file, in: long)
        #expect(asked == 3, "a vault unlocked again begins anew")
        #expect(VaultUse.pause(lockAfter: 600) == .seconds(60))
        #expect(VaultUse.pause(lockAfter: 60) == .seconds(6))
        #expect(VaultUse.pause(lockAfter: 3600) == .seconds(60))
        for vault in services.vaults where !vault.unlocked { use.used(file, in: vault) }
        #expect(asked == 3, "a locked vault was asked")
    }
}
