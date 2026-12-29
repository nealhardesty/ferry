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

/// How far a run has got: one mapping for every picture of it.
@Suite("How far a sync has got")
struct SyncProgressTests {
    @Test("Not known yet is never drawn as a part, least of all as all of it")
    func unknown() {
        #expect(SyncProgress(nil) == .unknown)
        #expect(SyncProgress(nil).fraction == nil)
        #expect(SyncProgress(.nan) == .unknown)
        #expect(SyncProgress(nil).spoken == "Working out what to do")
    }

    @Test("Nothing, a part and all of it are what they are")
    func parts() {
        #expect(SyncProgress(0) == .part(0))
        #expect(SyncProgress(0.42) == .part(0.42))
        #expect(SyncProgress(1) == .part(1))
        #expect(SyncProgress(1.7) == .part(1), "never more than all")
        #expect(SyncProgress(-0.2) == .part(0), "never less than nothing")
        #expect(SyncProgress(0).spoken.contains("0"))
        #expect(SyncProgress(0.42).spoken.contains("42"))
        #expect(SyncProgress(1).spoken.contains("100"))
    }

    @Test("A run says nothing until it has a plan, then a true part that never goes back")
    func forward() {
        var run = LiveRun(runId: 1, syncId: 2)
        run.apply(.syncPairScanning(runId: 1, pairId: 21))
        #expect(run.fraction == nil, "still comparing: no total to be a part of")
        run.apply(
            .syncPairPlanned(
                runId: 1, pairId: 21, summary: PreviewSyncs.summary(toTarget: 4, bytesToTarget: 400), guards: []))
        #expect(run.fraction == 0, "planned and nothing done is nothing, not all")
        run.apply(
            .syncItemStarted(runId: 1, pairId: 21, itemId: 1, path: "a", action: .copy, side: .target, bytes: 100))
        run.apply(.syncItemProgress(runId: 1, itemId: 1, bytesDone: 50, bytesTotal: 100))
        #expect(run.fraction == 0.125, "by bytes: half of one file of four")
        run.apply(.syncItemFinished(runId: 1, pairId: 21, itemId: 1, path: "a", state: .done, code: nil))
        #expect(run.fraction == 0.25)
        // The folder is planned again: its count starts again, what is shown does not.
        run.apply(
            .syncPairPlanned(
                runId: 1, pairId: 21, summary: PreviewSyncs.summary(toTarget: 4, bytesToTarget: 400), guards: []))
        #expect(run.fraction == 0.25)
    }

    @Test("With no bytes to move, it goes by files")
    func byFiles() {
        var run = LiveRun(runId: 1, syncId: 2)
        run.apply(
            .syncPairPlanned(
                runId: 1, pairId: 21, summary: PreviewSyncs.summary(toTarget: 2, bytesToTarget: 0), guards: []))
        run.apply(.syncItemStarted(runId: 1, pairId: 21, itemId: 1, path: "a", action: .copy, side: .target, bytes: 0))
        run.apply(.syncItemFinished(runId: 1, pairId: 21, itemId: 1, path: "a", state: .done, code: nil))
        #expect(run.fraction == 0.5)
    }

    @Test("The strip shows one run's own figure, and none while it is unknown")
    func strip() {
        let scanning = SyncStrip.Running(syncId: 1, name: "Photos", done: 0, total: 0, fraction: nil)
        #expect(scanning.known == nil)
        #expect(SyncStrip.line([scanning])?.fraction == nil)
        // By bytes, although three of four files are done.
        let part = SyncStrip.Running(syncId: 1, name: "Photos", done: 3, total: 4, fraction: 0.1)
        #expect(SyncStrip.line([part])?.fraction == 0.1)
        // Nothing heard of bytes: by files.
        let files = SyncStrip.Running(syncId: 1, name: "Photos", done: 1, total: 4, fraction: nil)
        #expect(files.known == 0.25)
    }
}
