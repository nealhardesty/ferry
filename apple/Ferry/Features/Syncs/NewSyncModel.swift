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

/// The schedule a sync's form can set (SPEC §5.3, "Scheduled"): every so
/// many minutes, fifteen at the least, or once a day at a local time. A
/// cron expression is the command line's; the form keeps one it finds.
enum SyncSchedule: Hashable, Sendable {
    case none
    case every(minutes: Int)
    case daily(hour: Int, minute: Int)

    /// The intervals the form offers.
    static let intervals = [15, 30, 60, 120, 180, 360, 720]

    var trigger: SyncTrigger? {
        switch self {
        case .none: nil
        case .every(let minutes): .every(minutes: UInt32(clamping: max(15, minutes)))
        case .daily(let hour, let minute):
            .daily(hour: UInt8(clamping: min(23, max(0, hour))), minute: UInt8(clamping: min(59, max(0, minute))))
        }
    }

    init(_ trigger: SyncTrigger) {
        switch trigger {
        case .every(let minutes): self = .every(minutes: Int(minutes))
        case .daily(let hour, let minute): self = .daily(hour: Int(hour), minute: Int(minute))
        default: self = .none
        }
    }

    var isDaily: Bool {
        if case .daily = self { return true }
        return false
    }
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
    /// Folders of the first folder that a new sync skips from the start,
    /// by their paths in it (SPEC §6.15). Nothing is written before the
    /// sync is made, so leaving New Sync leaves nothing behind.
    private(set) var skipped: Set<String> = []
    var mode: SyncMode = .twoWay
    var conflictRule: ConflictRule = .keepBoth
    /// Runs each time Ferry opens (SPEC §5.3, "On open").
    var runsOnOpen = true
    /// Runs a few seconds after a file in one of its folders changes
    /// (SPEC §5.7, "On change"). On for a new sync: a sync that waits to
    /// be told is not what "keep these the same" asks for.
    var runsOnChange = false
    var changeDelaySecs = 5
    /// Its schedule, when it has one.
    var schedule: SyncSchedule = .none
    /// Runs when Shortcuts runs Run What Is Due (SPEC §21.1): the
    /// automation trigger.
    var runsFromShortcuts = false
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
    /// Show the first run's plan and wait for a yes before it applies
    /// (SPEC §6.10, D-19). Off: a first run that is not risky goes ahead.
    var reviewFirstRun = false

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
    /// A new sync's form as it was opened, with what the screen that
    /// opened it had already answered.
    @ObservationIgnored private var opened: SyncDraft?

    init(core: any CoreClient, start: NewSyncStart? = nil) {
        self.core = core
        editing = nil
        runsOnChange = true
        hub = start?.hub
        if let target = start?.target { targets = [target] }
        if let mode = start?.mode { self.mode = mode }
        if let name = start?.name {
            self.name = name
            nameIsOwn = true
        }
        opened = draft
    }

    /// Whether anything was chosen or typed in New Sync, which a swipe or a
    /// tap beside the sheet would lose. A name Ferry made is not that.
    var hasChoices: Bool {
        guard let opened else { return false }
        if !skipped.isEmpty || (nameIsOwn && trimmedName != opened.name) { return true }
        return draft(named: opened.name) != opened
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
        runsFromShortcuts = settings.triggers.contains(.automation)
        for trigger in settings.triggers {
            switch trigger {
            case .manual, .onOpen, .automation:
                continue
            case .onChange(let delay):
                runsOnChange = true
                changeDelaySecs = Int(delay)
            case .every, .daily:
                // The form shows one schedule; a second, which only the
                // command line can add, is kept as it is.
                if schedule == .none { schedule = SyncSchedule(trigger) } else { keptTriggers.append(trigger) }
            case .cron:
                keptTriggers.append(trigger)
            }
        }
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
        reviewFirstRun = settings.reviewFirstRun
        enabled = settings.enabled
        oldestModifiedMs = settings.oldestModifiedMs
        mobileMaxSize = settings.mobileMaxSize
    }

    /// Triggers stored on the sync that the form cannot show or change: a
    /// cron expression, or a second schedule. They are kept as they are.
    var hasUnrunTriggers: Bool { !keptTriggers.isEmpty }

    /// Whether the sync, as the form stands, would run with nobody there:
    /// the moment to ask about notifications (SPEC §22.3).
    var runsUnattended: Bool { schedule != .none || runsOnChange || runsFromShortcuts || !keptTriggers.isEmpty }

    /// The triggers as the form stands, in a fixed order.
    var triggers: [SyncTrigger] {
        var triggers: [SyncTrigger] = [.manual]
        if runsOnOpen { triggers.append(.onOpen) }
        if runsOnChange { triggers.append(.onChange(delaySecs: UInt32(clamping: max(1, changeDelaySecs)))) }
        if let scheduled = schedule.trigger { triggers.append(scheduled) }
        if runsFromShortcuts { triggers.append(.automation) }
        return triggers + keptTriggers
    }

    /// The time of a daily schedule as a date today, for the time picker.
    var dailyTime: Date {
        get {
            guard case .daily(let hour, let minute) = schedule else { return Self.time(hour: 2, minute: 0) }
            return Self.time(hour: hour, minute: minute)
        }
        set {
            let parts = Calendar.current.dateComponents([.hour, .minute], from: newValue)
            schedule = .daily(hour: parts.hour ?? 2, minute: parts.minute ?? 0)
        }
    }

    static func time(hour: Int, minute: Int) -> Date {
        Calendar.current.date(bySettingHour: hour, minute: minute, second: 0, of: Date()) ?? Date()
    }

    // MARK: Named Wi-Fi networks (SPEC §5.4)

    /// Adds a network's name to the condition. Names are compared exactly,
    /// as iOS spells them, so only surrounding space is trimmed.
    func addWifiName(_ name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !conditions.wifiNames.contains(trimmed) else { return }
        setWifiNames(conditions.wifiNames + [trimmed])
    }

    func removeWifiName(_ name: String) {
        setWifiNames(conditions.wifiNames.filter { $0 != name })
    }

    private func setWifiNames(_ names: [String]) {
        let old = conditions
        conditions = SyncConditions(
            // Naming a network is a Wi-Fi condition by itself.
            wifiOnly: names.isEmpty ? old.wifiOnly : true, wifiNames: names, charging: old.charging,
            tailscale: old.tailscale, notLowPower: old.notLowPower)
    }

    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var canSave: Bool {
        hub != nil && !targets.isEmpty && overlap == nil && !trimmedName.isEmpty && !saving
    }

    /// Why Start Syncing or Save cannot be pressed, said beside it.
    var whyNot: String? {
        if saving { return nil }
        if hub == nil || targets.isEmpty { return String(localized: "Choose both folders first.") }
        if overlap != nil { return String(localized: "These folders overlap. Choose another.") }
        if trimmedName.isEmpty { return String(localized: "Give the sync a name.") }
        return nil
    }

    /// Suggests a name from the first folder, until one is typed.
    func suggestName(from locationName: String) {
        guard !nameIsOwn, editing == nil else { return }
        name = locationName
    }

    /// Names a new sync after its two folders, until a name is typed
    /// (`SyncPlaces.suggestedName(hub:target:)`).
    func suggestName(among locations: [LocationRecord]) {
        guard !nameIsOwn, editing == nil else { return }
        let hubSide = hub.flatMap { id in locations.first { $0.id == id } }
        let targetSide = targets.first.flatMap { id in locations.first { $0.id == id } }
        guard let suggested = SyncPlaces.suggestedName(hub: hubSide, target: targetSide, among: locations) else {
            return
        }
        name = suggested
    }

    func setHub(_ id: Int64) async {
        if hub != id { skipped = [] }
        hub = id
        targets.removeAll { $0 == id }
        await check()
    }

    /// Switches a folder of the first folder on or off. What is switched
    /// inside a folder that is off goes with it: one file is enough.
    func setSkipped(_ path: String, _ skip: Bool) {
        if skip {
            skipped = skipped.filter { !$0.hasPrefix(path + "/") }
            skipped.insert(path)
        } else {
            skipped.remove(path)
        }
    }

    /// The folder above this one that is switched off, if one is.
    func skippedAbove(_ path: String) -> String? {
        skipped.first { path.hasPrefix($0 + "/") }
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

    var draft: SyncDraft { draft(named: trimmedName) }

    private func draft(named name: String) -> SyncDraft {
        SyncDraft(
            name: name, hubLocationId: hub ?? 0, targetLocationIds: targets, mode: mode,
            conflictRule: conflictRule, triggers: triggers, conditions: ownConditions ? conditions : nil,
            filterText: filterText, includeGit: includeGit,
            maxFileSize: limitsSize ? UInt64(maxSizeMB) * 1_000_000 : nil, oldestModifiedMs: oldestModifiedMs,
            mobileMaxSize: mobileMaxSize, guardPercent: UInt8(clamping: guardPercent),
            trashDays: UInt32(clamping: trashDays), useTrash: useTrash, enabled: enabled,
            reviewFirstRun: reviewFirstRun)
    }

    /// Saves. A new sync has run nothing yet; whoever made it starts it
    /// (`SyncsSession.showAndRun`), and its first run goes ahead unless it
    /// is risky or the sync asks to review it (SPEC §6.10, D-19).
    func save() async -> SyncOverview? {
        guard canSave else { return nil }
        saving = true
        defer { saving = false }
        do {
            if let editing {
                return try await core.updateSync(id: editing, draft: draft)
            }
            let created =
                skipped.isEmpty
                ? try await core.addSync(draft: draft)
                : try await core.addSync(draft: draft, skipping: skipped.sorted()).created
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
