import FerryCore
import Observation
import SwiftUI

/// What New Sync starts from, when another screen opens it with part of the
/// answer already given (the one-tap entries of SPEC §17.1).
struct NewSyncStart: Equatable, Sendable {
    var hub: Int64?
    var target: Int64?
    var mode: SyncMode?
    var name: String?
}

/// A sync as it is made or edited: the three questions of SPEC §16.2 (what,
/// where to, how) and the options behind Advanced, checked as they change.
@MainActor
@Observable
final class SyncFormModel {
    let core: any CoreClient
    /// The sync being edited. `nil`: a new one.
    let editing: Int64?

    var name = ""
    /// Whether the name was typed, as opposed to suggested from the folder.
    var nameIsOwn = false
    var hub: Int64?
    var targets: [Int64] = []
    var mode: SyncMode = .twoWay
    var conflictRule: ConflictRule = .keepBoth
    /// Runs each time Ferry opens (SPEC §5.3, "On open"). The only trigger
    /// besides by hand that has a caller in this build.
    var runsOnOpen = true
    /// Use this sync's own conditions and not the default in Settings.
    var ownConditions = false
    var conditions = SyncConditions(
        wifiOnly: true, wifiNames: [], charging: false, tailscale: false, notLowPower: false)
    var filterText = ""
    var includeGit = false
    var limitsSize = false
    var maxSizeMB = 500
    var guardPercent = 25
    var useTrash = true
    var trashDays = 30

    /// The hub and a target are one folder, or one inside the other: the
    /// sync cannot be saved (SPEC §6.12).
    private(set) var overlap: Problem?
    /// Other syncs whose folders are nested with these: allowed, and said.
    private(set) var warnings: [SyncWarning] = []
    private(set) var saving = false
    var problem: Problem?

    /// Triggers the form does not show and must not lose: a schedule made
    /// from the command line stays on the sync when it is edited here.
    private var keptTriggers: [SyncTrigger] = []
    private var enabled = true
    private var oldestModifiedMs: Int64?
    private var mobileMaxSize: UInt64?

    init(core: any CoreClient, start: NewSyncStart? = nil) {
        self.core = core
        editing = nil
        hub = start?.hub
        if let target = start?.target { targets = [target] }
        if let mode = start?.mode { self.mode = mode }
        if let name = start?.name {
            self.name = name
            nameIsOwn = true
        }
    }

    init(core: any CoreClient, editing sync: SyncOverview) {
        self.core = core
        editing = sync.sync.id
        let settings = sync.sync.settings
        name = settings.name
        nameIsOwn = true
        hub = settings.hubLocationId
        targets = sync.targets.map(\.locationId)
        mode = settings.mode
        conflictRule = settings.conflictRule
        runsOnOpen = settings.triggers.contains(.onOpen)
        keptTriggers = settings.triggers.filter { $0 != .onOpen && $0 != .manual }
        if let own = settings.conditions {
            ownConditions = true
            conditions = own
        }
        filterText = settings.filterText
        includeGit = settings.includeGit
        if let size = settings.maxFileSize {
            limitsSize = true
            maxSizeMB = max(1, Int(size / 1_000_000))
        }
        guardPercent = Int(settings.guardPercent)
        useTrash = settings.useTrash
        trashDays = Int(settings.trashDays)
        enabled = settings.enabled
        oldestModifiedMs = settings.oldestModifiedMs
        mobileMaxSize = settings.mobileMaxSize
    }

    /// Triggers stored on the sync that the form cannot show or change: a
    /// schedule. It runs when due while Ferry is open (`SyncsSession`).
    var hasUnrunTriggers: Bool { !keptTriggers.isEmpty }

    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var canSave: Bool {
        hub != nil && !targets.isEmpty && overlap == nil && !trimmedName.isEmpty && !saving
    }

    /// Suggests a name from the first folder, until one is typed.
    func suggestName(from locationName: String) {
        guard !nameIsOwn, editing == nil else { return }
        name = locationName
    }

    func setHub(_ id: Int64) async {
        hub = id
        targets.removeAll { $0 == id }
        await check()
    }

    func addTarget(_ id: Int64) async {
        if !targets.contains(id), id != hub { targets.append(id) }
        await check()
    }

    func removeTarget(_ id: Int64) async {
        targets.removeAll { $0 == id }
        await check()
    }

    /// Asks the core whether these folders can be one sync.
    func check() async {
        guard let hub, !targets.isEmpty else {
            overlap = nil
            warnings = []
            return
        }
        do {
            warnings = try await core.checkSyncFolders(hub: hub, targets: targets, except: editing)
            overlap = nil
        } catch {
            let error = FerryError.from(error)
            warnings = []
            overlap =
                error.code == SyncCode.overlap
                ? Problem(
                    "These folders overlap.",
                    advice: "A sync cannot join a folder to itself, or to a folder inside it. Choose another folder.",
                    error: error) : Problem(error)
        }
    }

    var draft: SyncDraft {
        var triggers: [SyncTrigger] = [.manual]
        if runsOnOpen { triggers.append(.onOpen) }
        triggers += keptTriggers
        return SyncDraft(
            name: trimmedName, hubLocationId: hub ?? 0, targetLocationIds: targets, mode: mode,
            conflictRule: conflictRule, triggers: triggers, conditions: ownConditions ? conditions : nil,
            filterText: filterText, includeGit: includeGit,
            maxFileSize: limitsSize ? UInt64(maxSizeMB) * 1_000_000 : nil, oldestModifiedMs: oldestModifiedMs,
            mobileMaxSize: mobileMaxSize, guardPercent: UInt8(clamping: guardPercent),
            trashDays: UInt32(clamping: trashDays), useTrash: useTrash, enabled: enabled)
    }

    /// Saves. A new sync has run nothing yet: its first run shows its plan
    /// and waits (SPEC §6.10).
    func save() async -> SyncOverview? {
        guard canSave else { return nil }
        saving = true
        defer { saving = false }
        do {
            if let editing {
                return try await core.updateSync(id: editing, draft: draft)
            }
            let created = try await core.addSync(draft: draft)
            warnings = created.warnings
            await SyncPlaces.namePrivateFolders(of: created.sync, core: core)
            return created.sync
        } catch {
            let error = FerryError.from(error)
            if error.code == SyncCode.overlap {
                await check()
            } else {
                problem = Problem(error)
            }
            return nil
        }
    }
}
