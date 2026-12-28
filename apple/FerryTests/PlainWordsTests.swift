import FerryCore
import Foundation
import Testing

@testable import Ferry

private func error(_ make: (ErrorDetail) -> FerryError, _ code: String, retryable: Bool = false) -> FerryError {
    make(ErrorDetail(code: code, retryable: retryable, path: nil, message: "library text"))
}

@Suite("An error offers its next step as a button")
@MainActor
struct ProblemStepTests {
    private let vault = ProblemStep.Scene(lockedVault: (7, "Papers"), connectionId: nil, canRetry: true)
    private let server = ProblemStep.Scene(lockedVault: nil, connectionId: 3, canRetry: false)

    @Test("Locked offers Unlock when the vault is known, whatever else could be done")
    func locked() {
        let locked = error(FerryError.Locked, "vault.locked")
        #expect(ProblemStep.step(for: locked, in: vault) == .unlock(vaultId: 7, name: "Papers"))
        #expect(ProblemStep.step(for: locked, in: ProblemStep.Scene()) == nil)
    }

    @Test("A refused sign-in offers Sign In when the connection is known")
    func auth() {
        let refused = error(FerryError.Auth, "store.auth")
        #expect(ProblemStep.step(for: refused, in: server) == .signIn(connectionId: 3))
        #expect(ProblemStep.step(for: refused, in: ProblemStep.Scene()) == nil)
    }

    @Test("iCloud Drive being off offers the Settings app")
    func settings() {
        #expect(
            ProblemStep.step(for: error(FerryError.Unsupported, CloudCode.unavailable), in: ProblemStep.Scene())
                == .openSettings)
    }

    @Test("Try Again is offered only where the screen can repeat it and it could work")
    func again() {
        let retry = ProblemStep.Scene(canRetry: true)
        #expect(ProblemStep.step(for: error(FerryError.Unreachable, "store.unreachable"), in: retry) == .tryAgain)
        #expect(ProblemStep.step(for: error(FerryError.Unreachable, "store.unreachable"), in: server) == nil)
        #expect(ProblemStep.step(for: error(FerryError.Conflict, "files.exists"), in: retry) == nil)
        #expect(
            ProblemStep.step(for: error(FerryError.Conflict, "files.changed", retryable: true), in: retry) == .tryAgain)
        #expect(ProblemStep.step(for: error(FerryError.NotFound, "store.not_found"), in: retry) == nil)
    }

    @Test("The alert says what happened and what to do; the code is a Details line, never the message")
    func words() {
        let taken = error(FerryError.Conflict, "files.exists")
        let plain = Problem(taken)
        #expect(plain.alertTitle == "Something with that name is already there.")
        #expect(plain.alertMessage == "Choose another name. Nothing was replaced.\n\nDetails: files.exists")
        let titled = Problem(taken, title: "Could not rename “a.txt”", in: 1)
        #expect(titled.alertTitle == "Could not rename “a.txt”")
        #expect(titled.alertMessage.hasPrefix("Something with that name is already there. Choose another name."))
        #expect(!titled.alertMessage.contains("library text"))
        let own = Problem("The sync could not be made.")
        #expect(own.alertMessage.isEmpty)
    }

    @Test("Each kind of conflict has its own sentence; only a changed file is said to have changed")
    func conflicts() {
        let changed = "The file changed while Ferry was working on it."
        let codes = [
            "files.exists", "store.conflict.folder_not_empty", "store.conflict.not_a_folder", "location.in-use",
            "connection.in-use", "vault.in-use", "location.is-vault", "vault.exists", "vault.already-added",
            "sync.not_stopped", "sync.trash.in-the-way", "save.ended", "transfers.system.busy", "db.in-use",
            "an.unknown.code",
        ]
        var seen: Set<String> = []
        for code in codes {
            let headline = String(localized: error(FerryError.Conflict, code).headline)
            #expect(headline != changed, "\(code)")
            #expect(!headline.contains(code))
            seen.insert(headline)
        }
        #expect(seen.count >= 11)
        #expect(String(localized: error(FerryError.Conflict, "files.changed").headline) == changed)
    }
}

@Suite("A sync's main button does what it says")
@MainActor
struct SyncStartTests {
    @Test("Stop while running; Turn On and Sync when off; Unlock and Sync behind a locked vault; else Sync Now")
    func table() {
        #expect(SyncStart.of(running: true, enabled: false, lockedVault: (1, "V"), needsApproval: true) == .stop)
        #expect(
            SyncStart.of(running: false, enabled: false, lockedVault: (1, "V"), needsApproval: false) == .turnOnAndSync)
        #expect(
            SyncStart.of(running: false, enabled: true, lockedVault: (1, "V"), needsApproval: true)
                == .unlockAndSync(vaultId: 1, name: "V"))
        #expect(SyncStart.of(running: false, enabled: true, lockedVault: nil, needsApproval: true) == .review)
        #expect(SyncStart.of(running: false, enabled: true, lockedVault: nil, needsApproval: false) == .syncNow)
        #expect(SyncStart.turnOnAndSync.title == "Turn On and Sync")
        #expect(SyncStart.unlockAndSync(vaultId: 1, name: "V").title == "Unlock “V” and Sync")
    }

    @Test("A screen of a sync knows which sync it is about")
    func routes() {
        #expect(SyncRoute.trash(4).syncId == 4)
        #expect(SyncRoute.run(runId: 9, syncId: 4).syncId == 4)
        #expect(SyncRoute.conflicts(nil).syncId == nil)
    }
}

@Suite("Offered means it works")
@MainActor
struct OfferedTests {
    @Test("Edit is offered on a text file only where Save can work, and says why otherwise")
    func edit() {
        #expect(ItemMenu.cannotEdit(canWrite: true, size: 12) == nil)
        #expect(ItemMenu.cannotEdit(canWrite: true, size: nil) == nil)
        #expect(ItemMenu.cannotEdit(canWrite: false, size: 12) == "Read-only")
        #expect(ItemMenu.cannotEdit(canWrite: true, size: UInt64(EditorModel.editLimit) + 1) == "Too large to edit")
    }

    @Test("Resolving a conflict says what the sync's trash really does")
    func trash() {
        let names = SideNames(hub: "Photos", target: "NAS")
        let kept = ConflictCard.consequence(
            isFolder: false, names: names, mode: .twoWay, useTrash: true, trashDays: 7)
        #expect(kept.contains("7 days"))
        let none = ConflictCard.consequence(
            isFolder: false, names: names, mode: .twoWay, useTrash: false, trashDays: 7)
        #expect(none.contains("deleted permanently"))
        #expect(!none.contains("goes to trash"))
    }
}

@Suite("Move and Copy start where the things are")
@MainActor
struct DestinationStartTests {
    @Test("The picker opens in the folder the selection is in, with the folders above it behind Back")
    func start() {
        let request = DestinationRequest(locationId: 2, paths: ["Documents/Tax/a.pdf"], move: true)
        let path = DestinationPicker.start(for: request, name: "NAS")
        #expect(path.map(\.path) == ["", "Documents", "Documents/Tax"])
        #expect(path.allSatisfy { $0.locationId == 2 })
        let top = DestinationRequest(locationId: 2, paths: ["a.pdf"], move: false)
        #expect(DestinationPicker.start(for: top, name: "NAS").map(\.path) == [""])
        let incoming = DestinationRequest(locationId: 0, paths: [], move: false, incoming: true)
        #expect(DestinationPicker.start(for: incoming, name: "").isEmpty)
    }
}

@Suite("A control that cannot be used says why")
@MainActor
struct WhyNotTests {
    @Test("New Sync says what is missing beside Start Syncing")
    func newSync() {
        let model = SyncFormModel(core: SyncFixture.core())
        #expect(model.whyNot == "Choose both folders first.")
        #expect(!model.canSave)
    }
}
