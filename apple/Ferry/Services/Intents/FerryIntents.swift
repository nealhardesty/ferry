import AppIntents
import FerryCore
import Foundation
import Synchronization

/// What the actions work with: the app's own core and wake parts. A unit
/// test puts a stand-in here.
enum IntentHost {
    private static let override = Mutex<WakeSession.Parts?>(nil)
    /// False in a unit test, where the system's long-running wrapper has
    /// nothing to attach to: the same work then runs without it.
    private static let inline = Mutex(false)

    static func parts() async -> WakeSession.Parts {
        if let parts = override.withLock({ $0 }) { return parts }
        return await MainActor.run { AppRuntime.shared.wakeParts }
    }

    static var runsInline: Bool { inline.withLock { $0 } }

    static func standIn(_ parts: WakeSession.Parts?) {
        override.withLock { $0 = parts }
        inline.withLock { $0 = parts != nil }
    }

    /// A started core, or the error in the words Shortcuts shows.
    static func core() async throws -> any CoreClient {
        let core = await parts().core
        try await core.start()
        return core
    }
}

// MARK: Entities

/// A sync, as a parameter (SPEC §21.1). Its name is the person's own; no
/// file name is ever part of it.
struct SyncEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Sync"
    static let defaultQuery = SyncEntityQuery()

    let id: Int
    let name: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", image: .init(systemName: "arrow.triangle.2.circlepath"))
    }
}

struct SyncEntityQuery: EntityQuery {
    func entities(for identifiers: [Int]) async throws -> [SyncEntity] {
        try await suggestedEntities().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [SyncEntity] {
        let core = try await IntentHost.core()
        return try await core.syncs().map { SyncEntity(id: Int($0.sync.id), name: $0.sync.settings.name) }
    }
}

/// A vault, as a parameter.
struct VaultEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Vault"
    static let defaultQuery = VaultEntityQuery()

    let id: Int
    let name: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", image: .init(systemName: "lock.shield"))
    }
}

struct VaultEntityQuery: EntityQuery {
    func entities(for identifiers: [Int]) async throws -> [VaultEntity] {
        try await suggestedEntities().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [VaultEntity] {
        let core = try await IntentHost.core()
        return try await core.vaults().map { VaultEntity(id: Int($0.vault.id), name: $0.vault.name) }
    }
}

/// A favourite folder, as a parameter. A favourite inside a vault is not
/// offered: its name is a file name from a vault, and Shortcuts shows
/// parameters with the app locked (SPEC §14.3).
struct FavouriteEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Favorite Folder"
    static let defaultQuery = FavouriteEntityQuery()

    let id: Int
    let name: String
    let locationId: Int
    let path: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", image: .init(systemName: "star"))
    }
}

struct FavouriteEntityQuery: EntityQuery {
    func entities(for identifiers: [Int]) async throws -> [FavouriteEntity] {
        try await suggestedEntities().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [FavouriteEntity] {
        let core = try await IntentHost.core()
        let vaults = Set(try await core.locations().filter { $0.kind == .vault }.map(\.id))
        return try await core.favourites()
            .filter { $0.isFolder && !vaults.contains($0.locationId) }
            .map { FavouriteEntity(id: Int($0.id), name: $0.name, locationId: Int($0.locationId), path: $0.path) }
    }
}

// MARK: Results

/// How a run ended, to branch on with an If action.
enum SyncOutcomeValue: String, AppEnum {
    case ran
    case nothingToDo
    case waiting
    case needsApproval
    case failed

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Sync Outcome"
    static let caseDisplayRepresentations: [SyncOutcomeValue: DisplayRepresentation] = [
        .ran: "Ran",
        .nothingToDo: "Nothing to Do",
        .waiting: "Waiting",
        .needsApproval: "Needs approval",
        .failed: "Failed",
    ]

    init(_ kind: RunOutcomeKind) {
        switch kind {
        case .ran: self = .ran
        case .nothingToDo: self = .nothingToDo
        case .waiting: self = .waiting
        case .needsApproval: self = .needsApproval
        case .failed: self = .failed
        }
    }
}

/// What Run Sync returns.
struct SyncRunResult: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Sync Result"

    @Property(title: "Outcome") var outcome: SyncOutcomeValue
    @Property(title: "Sync") var name: String
    @Property(title: "Reason") var reason: String
    @Property(title: "Files Copied") var files: Int
    @Property(title: "Conflicts") var conflicts: Int
    @Property(title: "Had Problems") var hadIssues: Bool
    @Property(title: "Summary") var summary: String

    init() {
        outcome = .failed
        name = ""
        reason = ""
        files = 0
        conflicts = 0
        hadIssues = false
        summary = ""
    }

    init(_ run: RunSummary) {
        self.init()
        outcome = SyncOutcomeValue(run.outcome)
        name = run.name
        reason = run.reason
        files = run.files
        conflicts = run.conflicts
        hadIssues = run.hadIssues
        summary = run.sentence
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(summary)")
    }
}

/// What Run What Is Due returns.
struct DueRunResult: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Due Syncs Result"

    @Property(title: "Syncs Run") var ran: Int
    @Property(title: "Syncs Waiting") var waiting: Int
    @Property(title: "Syncs Failed") var failed: Int
    @Property(title: "Syncs Needing Approval") var needApproval: Int
    @Property(title: "Summary") var summary: String

    init() {
        ran = 0
        waiting = 0
        failed = 0
        needApproval = 0
        summary = ""
    }

    init(_ due: DueSummary) {
        self.init()
        ran = due.ran
        waiting = due.waiting
        failed = due.failed
        needApproval = due.needApproval
        summary = due.sentence
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(summary)")
    }
}

/// What Get Sync Status returns.
struct SyncStatusResult: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Sync Status"

    @Property(title: "Sync") var name: String
    @Property(title: "State") var state: String
    @Property(title: "State in Words") var stateWords: String
    @Property(title: "Last Run") var lastRun: Date?
    @Property(title: "Last Result") var lastResult: String
    @Property(title: "Next Run") var nextRun: Date?
    @Property(title: "Open Conflicts") var conflicts: Int
    @Property(title: "Problems") var issues: Int
    @Property(title: "Summary") var summary: String

    init() {
        name = ""
        state = ""
        stateWords = ""
        lastRun = nil
        lastResult = ""
        nextRun = nil
        conflicts = 0
        issues = 0
        summary = ""
    }

    init(_ status: StatusSummary) {
        self.init()
        name = status.name
        state = status.state
        stateWords = status.stateWords
        lastRun = status.lastRun
        lastResult = status.lastResult
        nextRun = status.nextRun
        conflicts = status.conflicts
        issues = status.issues
        summary = status.sentence
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(summary)")
    }
}

// MARK: Running syncs

/// Sync Now, in code Run Sync (SPEC §21.1): one sync, now, whether or not it is due. The
/// long-running form of action: it carries on past the half minute an
/// ordinary background action gets, reports progress, and stops the run
/// cleanly if the system or the person ends it.
struct RunSyncIntent: LongRunningIntent, CancellableIntent {
    static let title: LocalizedStringResource = "Sync Now"
    static let description = IntentDescription(
        "Runs one of your syncs now and says how it ended.", categoryName: "Syncs")
    static let supportedModes: IntentModes = .background

    @Parameter(title: "Sync") var sync: SyncEntity

    static var parameterSummary: some ParameterSummary {
        Summary("Sync \(\.$sync) now")
    }

    init() {}

    init(sync: SyncEntity) {
        self.sync = sync
    }

    func perform() async throws -> some IntentResult & ReturnsValue<SyncRunResult> & ProvidesDialog {
        let parts = await IntentHost.parts()
        let syncId = Int64(sync.id)
        let name = sync.name
        let session = WakeSession(source: .shortcut, syncId: syncId, parts: parts)
        let progress = self.progress
        let work: @Sendable () async -> WakeEntry = {
            let follower = RunFollower(core: parts.core, syncId: syncId) { run in
                guard let run, let fraction = run.fraction else { return }
                progress.totalUnitCount = 1000
                progress.completedUnitCount = Int64(fraction * 1000)
            }
            defer { follower.stop() }
            return await session.run()
        }
        let entry: WakeEntry
        if IntentHost.runsInline {
            entry = await work()
        } else {
            entry = try await performBackgroundTask(operation: work, onCancel: { _ in session.expire() })
        }
        let summary = IntentActions.runSummary(of: entry, syncId: syncId, name: name)
        return .result(value: SyncRunResult(summary), dialog: IntentDialog(stringLiteral: summary.sentence))
    }
}

/// Sync Everything Due, in code Run Due Syncs: every sync that is owed and can run, and every sync
/// with the automation trigger. The action for a nightly automation.
struct RunDueSyncsIntent: LongRunningIntent, CancellableIntent {
    static let title: LocalizedStringResource = "Sync Everything Due"
    static let description = IntentDescription(
        "Runs every sync that is due, and every sync set to run from Shortcuts. Does nothing when nothing is due.",
        categoryName: "Syncs")
    static let supportedModes: IntentModes = .background

    init() {}

    func perform() async throws -> some IntentResult & ReturnsValue<DueRunResult> & ProvidesDialog {
        let parts = await IntentHost.parts()
        let session = WakeSession(source: .shortcut, parts: parts)
        let work: @Sendable () async -> WakeEntry = { await session.run() }
        let entry: WakeEntry
        if IntentHost.runsInline {
            entry = await work()
        } else {
            entry = try await performBackgroundTask(operation: work, onCancel: { _ in session.expire() })
        }
        if let failure = entry.failure { throw IntentFailure.core(failure) }
        let summary = IntentActions.dueSummary(of: entry)
        return .result(value: DueRunResult(summary), dialog: IntentDialog(stringLiteral: summary.sentence))
    }
}

/// Get Sync Status. Works with the app locked: it holds no file name.
struct GetSyncStatusIntent: AppIntent {
    static let title: LocalizedStringResource = "Get Sync Status"
    static let description = IntentDescription(
        "Says a sync's status: its state, last run, next run, and its conflicts and problems.",
        categoryName: "Syncs")
    static let supportedModes: IntentModes = .background

    @Parameter(title: "Sync") var sync: SyncEntity

    static var parameterSummary: some ParameterSummary {
        Summary("Get the status of \(\.$sync)")
    }

    init() {}

    init(sync: SyncEntity) {
        self.sync = sync
    }

    func perform() async throws -> some IntentResult & ReturnsValue<SyncStatusResult> & ProvidesDialog {
        let core = try await IntentHost.core()
        let syncId = Int64(sync.id)
        guard let found = try await core.syncs().first(where: { $0.sync.id == syncId }) else {
            throw IntentFailure.gone
        }
        let standing = try? await core.syncStanding(id: syncId)
        let status = IntentActions.status(of: found, standing: standing)
        return .result(value: SyncStatusResult(status), dialog: IntentDialog(stringLiteral: status.sentence))
    }
}

// MARK: Vaults

struct LockVaultIntent: AppIntent {
    static let title: LocalizedStringResource = "Lock Vault"
    static let description = IntentDescription("Locks one vault.", categoryName: "Vaults")
    static let supportedModes: IntentModes = .background

    @Parameter(title: "Vault") var vault: VaultEntity

    static var parameterSummary: some ParameterSummary {
        Summary("Lock \(\.$vault)")
    }

    init() {}

    init(vault: VaultEntity) {
        self.vault = vault
    }

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let core = try await IntentHost.core()
        let wasOpen = try await core.lockVault(id: Int64(vault.id))
        return .result(dialog: wasOpen ? "“\(vault.name)” is locked." : "“\(vault.name)” was already locked.")
    }
}

struct LockAllVaultsIntent: AppIntent {
    static let title: LocalizedStringResource = "Lock All Vaults"
    static let description = IntentDescription("Locks every vault that is open.", categoryName: "Vaults")
    static let supportedModes: IntentModes = .background

    init() {}

    func perform() async throws -> some IntentResult & ReturnsValue<Int> & ProvidesDialog {
        let core = try await IntentHost.core()
        let locked = Int(try await core.lockAllVaults())
        return .result(
            value: locked,
            dialog: IntentDialog(
                stringLiteral: locked == 0
                    ? String(localized: "No vault was open.")
                    : SyncFormat.inflected("Locked ^[\(locked) vault](inflect: true).")))
    }
}

/// Unlock Vault: opens Ferry, which asks for Face ID or the password
/// itself. A vault is never unlocked from outside the app (SPEC §21.1).
struct UnlockVaultIntent: AppIntent {
    static let title: LocalizedStringResource = "Unlock Vault"
    static let description = IntentDescription("Opens Ferry to unlock a vault.", categoryName: "Vaults")
    static let supportedModes: IntentModes = .foreground(.immediate)

    @Parameter(title: "Vault") var vault: VaultEntity

    static var parameterSummary: some ParameterSummary {
        Summary("Unlock \(\.$vault)")
    }

    init() {}

    @MainActor
    func perform() async throws -> some IntentResult {
        AppRouter.shared.go(.unlockVault(Int64(vault.id)))
        return .result()
    }
}

// MARK: Files

/// Open Folder: a favourite, in Browse. Opens Ferry, which asks for the
/// app lock first when it is on.
struct OpenFolderIntent: AppIntent {
    static let title: LocalizedStringResource = "Open Folder"
    static let description = IntentDescription("Opens one of your favorite folders in Ferry.", categoryName: "Files")
    static let supportedModes: IntentModes = .foreground(.immediate)

    @Parameter(title: "Folder") var folder: FavouriteEntity

    static var parameterSummary: some ParameterSummary {
        Summary("Open \(\.$folder)")
    }

    init() {}

    @MainActor
    func perform() async throws -> some IntentResult {
        AppRouter.shared.go(.folder(locationId: Int64(folder.locationId), path: folder.path))
        return .result()
    }
}

/// Save to Ferry: files into a favourite folder, by the same road as the
/// share sheet (SPEC §21.6). With Ferry locked or the core not running
/// they wait in the inbox and are filed when Ferry is next open.
struct SaveToFerryIntent: AppIntent {
    static let title: LocalizedStringResource = "Save to Ferry"
    static let description = IntentDescription("Saves files into one of your favorite folders.", categoryName: "Files")
    static let supportedModes: IntentModes = .background

    @Parameter(title: "Files", supportedContentTypes: [.item]) var files: [IntentFile]
    @Parameter(title: "Folder") var folder: FavouriteEntity

    static var parameterSummary: some ParameterSummary {
        Summary("Save \(\.$files) to \(\.$folder)")
    }

    init() {}

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let core = try await IntentHost.core()
        guard let favourite = try await core.favourites().first(where: { Int($0.id) == folder.id }) else {
            throw IntentFailure.gone
        }
        var taken: [(name: String, data: Data)] = []
        for file in files { taken.append((file.filename, try await file.data(contentType: .item))) }
        let saved = try await IntentActions.save(files: taken, to: favourite, core: core)
        return .result(
            dialog: IntentDialog(
                stringLiteral: SyncFormat.inflected("Saved ^[\(saved) file](inflect: true) to “\(favourite.name)”.")))
    }
}

/// An action's failure, in words Shortcuts shows.
enum IntentFailure: Error, CustomLocalizedStringResourceConvertible {
    case gone
    case core(String)

    var localizedStringResource: LocalizedStringResource {
        switch self {
        case .gone: "That is no longer in Ferry. Choose it again in the shortcut."
        case .core(let code): "Ferry could not do that (\(code))."
        }
    }
}

// MARK: App Shortcuts

/// The actions offered without any setting up: in Spotlight, to Siri, and
/// at the top of Ferry's page in the Shortcuts app.
struct FerryShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: RunDueSyncsIntent(),
            phrases: [
                "Sync everything due in \(.applicationName)",
                "Sync with \(.applicationName)",
                "Run my \(.applicationName) syncs",
            ],
            shortTitle: "Sync Everything Due", systemImageName: "moon.stars")
        AppShortcut(
            intent: RunSyncIntent(),
            phrases: [
                "Sync \(\.$sync) in \(.applicationName)",
                "Sync \(\.$sync) now in \(.applicationName)",
            ],
            shortTitle: "Sync Now", systemImageName: "arrow.triangle.2.circlepath")
        AppShortcut(
            intent: GetSyncStatusIntent(),
            phrases: [
                "Status of \(\.$sync) in \(.applicationName)",
                "How is \(\.$sync) in \(.applicationName)",
            ],
            shortTitle: "Sync Status", systemImageName: "info.circle")
        AppShortcut(
            intent: LockAllVaultsIntent(),
            phrases: ["Lock my \(.applicationName) vaults", "Lock all vaults in \(.applicationName)"],
            shortTitle: "Lock All Vaults", systemImageName: "lock.shield")
    }
}
