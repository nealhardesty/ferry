import FerryCore
import Observation
import SwiftUI

/// Restore from a Backup (SPEC §13): the file, its passphrase when it has
/// one, what it holds, and then what is left to do.
@MainActor
@Observable
final class RestoreModel {
    enum Step: Equatable {
        /// No file yet, or the last one could not be used.
        case choose
        case reading
        case passphrase
        case contents
        case restoring
        case done
    }

    private let session: SetupSession
    private var core: any CoreClient { session.core }

    private(set) var step: Step = .choose
    private(set) var contents: BackupContents?
    /// The items that are shown one by one.
    private(set) var items: [BackupItem] = []
    private(set) var chosen: Set<String> = []
    /// How many things came in.
    private(set) var added = 0
    /// The passphrase of the file is the one for this device's own backups
    /// from now on.
    private(set) var keptPassphrase = false
    var passphrase = ""
    var problem: Problem?

    /// The copy of the file among the temporary files.
    private var source: URL?
    /// The opened file, secrets included: let go of as soon as it is used.
    private var file: (any BackupFileProtocol)?

    /// The app's own note of which locations Create Vault made. Its numbers
    /// mean nothing on another device: what it says is carried over by name.
    private static let vaultStorage = "setting:" + SetupSession.vaultStorageKey

    init(session: SetupSession) { self.session = session }

    // MARK: The file

    func pick() async {
        let start = await startingFolder()
        guard let url = await session.services.asking.pickFile(startingAt: start) else { return }
        await open(url)
    }

    /// Where the picker opens: where this device's copies go, or Ferry's
    /// own folder in iCloud Drive, where another device's would be.
    private func startingFolder() async -> URL? {
        if case .picked(let bookmark, _) = session.services.defaults.backupPlace {
            var stale = false
            return try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale)
        }
        return await session.services.icloud.ownFolder()?
            .appending(path: BackupPlace.folderName, directoryHint: .isDirectory)
    }

    /// Reads a file the person chose. `fetched`: it is a copy already.
    func open(_ url: URL, fetched: Bool = false) async {
        letGo()
        problem = nil
        step = .reading
        do {
            source = fetched ? url : try await Task.detached { try BackupFolder.fetch(url) }.value
            try await read(passphrase: nil)
        } catch let error as FerryError {
            failed(error)
        } catch {
            problem = Problem(
                "The file could not be read.", advice: "Check that it is still there, then choose it again.",
                error: FerryError.from(error))
            step = .choose
        }
    }

    func openWithPassphrase() async {
        guard !passphrase.isEmpty, step == .passphrase else { return }
        problem = nil
        step = .reading
        do {
            try await read(passphrase: passphrase)
        } catch {
            failed(FerryError.from(error))
        }
    }

    private func read(passphrase: String?) async throws {
        guard let source else { return }
        let file = try await core.openBackup(at: source, passphrase: passphrase)
        let contents = try await file.contents()
        self.file = file
        show(contents)
    }

    private func failed(_ error: FerryError) {
        switch error.detail().code {
        case BackupCode.needed:
            // Not a failure: the next question.
            step = .passphrase
        case BackupCode.wrong:
            problem = Problem(error)
            step = .passphrase
        default:
            problem = Problem(error)
            step = .choose
        }
    }

    func show(_ contents: BackupContents) {
        self.contents = contents
        items = contents.items.filter { $0.key != Self.vaultStorage }
        chosen = Set(items.filter(\.suggested).map(\.key))
        step = .contents
    }

    // MARK: Choosing

    func isChosen(_ item: BackupItem) -> Bool { chosen.contains(item.key) }

    static func canChoose(_ item: BackupItem) -> Bool {
        switch item.standing {
        case .new, .different: true
        case .here, .unusable: false
        }
    }

    /// Chooses an item with everything it cannot do without, or takes it
    /// out with everything that cannot do without it.
    func set(_ item: BackupItem, _ on: Bool) {
        let all = Dictionary(items.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        var open = [item.key]
        var seen: Set<String> = []
        while let key = open.popLast() {
            guard seen.insert(key).inserted, let found = all[key], Self.canChoose(found) else { continue }
            if on {
                chosen.insert(key)
                open += found.needs
            } else {
                chosen.remove(key)
                open += items.filter { $0.needs.contains(key) }.map(\.key)
            }
        }
    }

    /// Settings are shown as one or two lines: those that are not set here,
    /// and those that are set to something else.
    func settings(_ standing: BackupStanding) -> [BackupItem] {
        items.filter { $0.kind == .setting && $0.standing == standing }
    }

    func set(_ group: [BackupItem], _ on: Bool) { group.forEach { set($0, on) } }

    /// Nothing in the file is missing here.
    var hasNothingNew: Bool { !items.contains(where: Self.canChoose) }

    // MARK: Restoring

    func restore() async {
        guard step == .contents, let file, !chosen.isEmpty else { return }
        step = .restoring
        problem = nil
        do {
            let storage = vaultsWithStorage()
            let result = try await file.restore(keys: items.map(\.key).filter(chosen.contains))
            added = result.added.count
            var left = session.services.defaults.restoreLeft ?? RestoreLeft()
            left.add(
                RestoreLeft(
                    asked: result.askedFor.map(BackupLacks.init).filter {
                        $0.kind != .token && $0.kind != .sharePassword
                    }, syncs: result.syncIds))
            session.services.defaults.restoreLeft = left.isEmpty ? nil : left
            await keepPassphrase()
            await session.pickOwnFolders(among: result.toPick)
            await session.settings.load()
            await session.refresh()
            for vault in session.vaults where storage.contains(vault.vault.name) {
                await session.noteMadeForVault(vault.vault.storageLocationId)
            }
            await session.refreshRestoreTasks()
            letGo()
            step = .done
        } catch {
            // All or nothing: the core added none of it.
            problem = Problem(FerryError.from(error))
            step = .contents
        }
    }

    /// The vaults that are coming in and whose encrypted files were in a
    /// location made only for them, by the name they get here.
    private func vaultsWithStorage() -> Set<String> {
        guard let listed = contents?.items.first(where: { $0.key == Self.vaultStorage })?.detail,
            let numbers = try? JSONDecoder().decode([Int64].self, from: Data(listed.utf8))
        else { return [] }
        let places = Set(numbers.map { "location:\($0)" })
        return Set(
            items.filter { $0.kind == .vault && isChosen($0) && !places.isDisjoint(with: $0.needs) }
                .map { $0.newName ?? $0.name })
    }

    /// A new phone goes on with the passphrase its backups had, and the
    /// person types it once. One that is kept here already stays.
    private func keepPassphrase() async {
        guard contents?.encrypted == true, !passphrase.isEmpty,
            (try? await core.hasBackupPassphrase()) == false
        else { return }
        keptPassphrase = (try? await core.keepBackupPassphrase(passphrase)) != nil
    }

    /// Lets go of the file, its secrets and what was typed.
    func letGo() {
        file = nil
        passphrase = ""
        if let source { BackupMaker.discard(source) }
        source = nil
    }
}
