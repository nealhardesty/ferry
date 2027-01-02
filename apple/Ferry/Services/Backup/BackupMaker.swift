import FerryCore
import Foundation
import Synchronization

/// Makes a copy of the configuration and puts it where the person chose
/// (SPEC §13): written here, copied beside, moved into place, and only then
/// the oldest copies of this device removed.
///
/// The same for Back Up Now, for the app being opened, and for a wake in
/// the background. One at a time in the whole process.
struct BackupMaker: Sendable {
    enum Occasion: Sendable, Equatable {
        /// Back Up Now: whatever is due.
        case byHand
        case opened
        case background
    }

    /// How many copies of this device stay.
    static let keep: UInt32 = 5
    /// After a copy that failed, how long before Ferry tries again by
    /// itself: the folder is away, and opening Ferry ten times in an hour
    /// brings it no nearer.
    static let rest: TimeInterval = 3600
    /// The folder for the copies is not there, or cannot be opened.
    static let away = "app.backup.away"

    var core: any CoreClient
    var defaults: SetupDefaults
    var icloud: any ICloudAccount
    var access: PickedAccess = .system
    var now: @Sendable () -> Date = { Date() }

    private static let busy = Mutex(false)

    // MARK: When

    /// Whether a copy is made without being asked for.
    static func isDue(
        _ status: BackupStatus, place: BackupPlace?, locations: [LocationRecord], ready: Bool, occasion: Occasion,
        now: Date
    ) -> Bool {
        guard let place, ready else { return false }
        if occasion == .byHand { return true }
        guard status.due else { return false }
        if occasion == .background, !place.isOpenInBackground(locations) { return false }
        guard let failed = status.failedMs else { return true }
        let since = now.timeIntervalSince1970 - Double(failed) / 1000
        // A clock that was set back is no reason to wait for ever.
        return since >= rest || since < 0
    }

    /// Makes a copy if one is due. Says nothing: how it went is in Settings.
    @discardableResult
    func makeIfDue(_ occasion: Occasion) async -> Bool {
        guard let place = defaults.backupPlace, let status = try? await core.backupStatus(),
            let locations = try? await core.locations()
        else { return false }
        let choices = await choices()
        var ready = true
        if choices.protect { ready = (try? await core.hasBackupPassphrase()) ?? false }
        guard
            Self.isDue(status, place: place, locations: locations, ready: ready, occasion: occasion, now: now())
        else { return false }
        return (try? await make()) != nil
    }

    // MARK: Making one

    struct Choices: Sendable, Equatable {
        var passwords: Bool
        var protect: Bool
    }

    /// The two switches, as the core has them.
    func choices() async -> Choices {
        func isOn(_ key: SettingKey<Bool>) async -> Bool {
            guard let json = try? await core.settingJSON(key: key.name) else { return key.fallback }
            return json == "true" ? true : json == "false" ? false : key.fallback
        }
        return Choices(passwords: await isOn(.backupPasswords), protect: await isOn(.backupProtect))
    }

    /// Makes a copy now, and notes how it went.
    func make() async throws {
        guard let place = defaults.backupPlace else { throw Self.error(.notFound, Self.away) }
        guard Self.begin() else { return }
        defer { Self.end() }
        do {
            let written = try await writeTemporary()
            defer { Self.discard(written.file) }
            try await put(written.file, in: place)
            try await core.noteBackupMade(fingerprint: written.written.fingerprint)
            defaults.backupAsked = written.written.askedFor.map(BackupLacks.init)
        } catch {
            let error = FerryError.from(error)
            try? await core.noteBackupFailed(code: error.detail().code)
            throw error
        }
    }

    /// A copy in a folder of its own under the temporary files, for the
    /// share sheet or on its way to where it belongs. Whoever asked for it
    /// removes it (`discard`).
    func writeTemporary() async throws -> (file: URL, written: BackupWritten) {
        let choices = await choices()
        let folder = try Self.temporaryFolder()
        let file = folder.appending(path: try await core.backupFileName(encrypted: choices.protect))
        do {
            let written = try await core.writeBackup(
                to: file,
                options: BackupOptions(includeSecrets: choices.passwords, passphrase: choices.protect ? .kept : .none))
            return (file, written)
        } catch {
            Self.discard(file)
            throw error
        }
    }

    private func put(_ file: URL, in place: BackupPlace) async throws {
        switch place {
        case .iCloud:
            guard let own = await icloud.ownFolder() else { throw Self.error(.unreachable, Self.away) }
            let folder = own.appending(path: BackupPlace.folderName, directoryHint: .isDirectory)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try await put(file, inFolder: folder)
        case .picked(let bookmark, let name):
            guard let opened = access.open(bookmark) else { throw Self.error(.unreachable, Self.away) }
            defer { access.close(opened.url) }
            if let fresh = opened.fresh { defaults.backupPlace = .picked(bookmark: fresh, name: name) }
            try await put(file, inFolder: opened.url)
        case .location(let id, let path):
            func at(_ name: String) -> ItemPlace {
                ItemPlace(locationId: id, path: path.isEmpty ? name : path + "/" + name)
            }
            try await core.putBackup(file, at: at(file.lastPathComponent))
            // Seen there before anything older goes. What cannot be removed
            // now is removed after the next copy.
            guard let names = try? await core.backupNames(in: ItemPlace(locationId: id, path: path)),
                names.contains(file.lastPathComponent)
            else { return }
            for old in (try? await core.oldBackups(names: names, keep: Self.keep)) ?? [] {
                try? await core.removeBackup(at: at(old))
            }
        }
    }

    private func put(_ file: URL, inFolder folder: URL) async throws {
        do {
            try await Task.detached(priority: .utility) { try BackupFolder.put(file, in: folder) }.value
        } catch {
            throw Self.error(.unreachable, Self.hasNoRoom(error) ? "backup.write" : Self.away)
        }
        let names = await Task.detached(priority: .utility) { BackupFolder.names(in: folder) }.value
        guard names.contains(file.lastPathComponent),
            let old = try? await core.oldBackups(names: names, keep: Self.keep)
        else { return }
        await Task.detached(priority: .utility) { old.forEach { BackupFolder.remove($0, in: folder) } }.value
    }

    private static func hasNoRoom(_ error: any Error) -> Bool {
        (error as? CocoaError)?.code == .fileWriteOutOfSpace
    }

    private static func begin() -> Bool {
        busy.withLock { busy in
            defer { busy = true }
            return !busy
        }
    }

    private static func end() { busy.withLock { $0 = false } }

    // MARK: Temporary files

    private static let prefix = "ferry-backup-tmp-"

    static func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory
            .appending(path: prefix + UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        return folder
    }

    /// Removes a temporary copy with the folder it is in.
    static func discard(_ file: URL) {
        let folder = file.deletingLastPathComponent()
        guard folder.lastPathComponent.hasPrefix(prefix) else { return }
        try? FileManager.default.removeItem(at: folder)
    }

    /// At launch: what a Ferry that was ended in the middle left behind.
    static func sweep() {
        let all = FileManager.default.temporaryDirectory
        for name in (try? FileManager.default.contentsOfDirectory(atPath: all.path(percentEncoded: false))) ?? []
        where name.hasPrefix(prefix) {
            try? FileManager.default.removeItem(at: all.appending(path: name))
        }
    }

    private static func error(_ kind: ErrorKind, _ code: String) -> FerryError {
        let detail = ErrorDetail(code: code, retryable: true, path: nil, message: code)
        return kind == .notFound ? .NotFound(detail: detail) : .Unreachable(detail: detail)
    }
}

/// Opening a picked folder for as long as a copy takes. Apart from
/// `DeviceFolders`, which holds the folders of locations open: closing the
/// same folder here must not close it there.
struct PickedAccess: Sendable {
    /// The folder, open, and a fresh bookmark when the old one is stale.
    var open: @Sendable (Data) -> (url: URL, fresh: Data?)?
    var close: @Sendable (URL) -> Void
    /// The bookmark and the name of a folder just picked.
    var adopt: @Sendable (URL) throws -> (bookmark: Data, name: String)

    static let system = PickedAccess(
        open: { bookmark in
            var stale = false
            guard let url = try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale),
                url.startAccessingSecurityScopedResource()
            else { return nil }
            return (url, stale ? try? url.bookmarkData() : nil)
        },
        close: { $0.stopAccessingSecurityScopedResource() },
        adopt: { url in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            return (try url.bookmarkData(), url.lastPathComponent)
        })

    #if DEBUG
        /// A bookmark is the path in UTF-8, as in `PreviewDeviceFolders`.
        static let preview = PickedAccess(
            open: { (URL(fileURLWithPath: String(decoding: $0, as: UTF8.self), isDirectory: true), nil) },
            close: { _ in },
            adopt: { (Data($0.path(percentEncoded: false).utf8), $0.lastPathComponent) })
    #endif
}

/// The work in a folder of the device's or of another app's: coordinated,
/// as the system asks of anyone who shares a folder.
enum BackupFolder {
    /// Copies a file beside where it goes, under a hidden name, and moves it
    /// into place. Nothing under its real name is ever half a file.
    static func put(_ file: URL, in folder: URL) throws {
        let files = FileManager()
        let part = folder.appending(path: "." + file.lastPathComponent + ".part")
        try? files.removeItem(at: part)
        do {
            try files.copyItem(at: file, to: part)
            try coordinated(folder.appending(path: file.lastPathComponent), .forReplacing) { url in
                try files.moveItem(at: part, to: url)
            }
        } catch {
            try? files.removeItem(at: part)
            throw error
        }
    }

    /// Whether a file's name says it is, or may be, a backup of Ferry.
    static func looksLikeBackup(_ name: String) -> Bool {
        let name = name.lowercased()
        return name.hasSuffix(".age") || (name.hasPrefix("ferry-backup") && name.hasSuffix(".json"))
    }

    /// The names in a folder; one iCloud has not downloaded by its own name.
    static func names(in folder: URL) -> [String] {
        let found = (try? FileManager().contentsOfDirectory(atPath: folder.path(percentEncoded: false))) ?? []
        return found.map { ICloudNames.realName(forStub: $0) ?? $0 }
    }

    static func remove(_ name: String, in folder: URL) {
        let file = folder.appending(path: name)
        try? coordinated(file, .forDeleting) { url in
            let files = FileManager()
            do {
                try files.removeItem(at: url)
            } catch {
                try files.removeItem(at: ICloudNames.stubURL(for: url))
            }
        }
    }

    /// Reads a file the person chose, downloading it first when it is only
    /// in the cloud, into the temporary files.
    static func fetch(_ source: URL) throws -> URL {
        let scoped = source.startAccessingSecurityScopedResource()
        defer { if scoped { source.stopAccessingSecurityScopedResource() } }
        let folder = try BackupMaker.temporaryFolder()
        let file = folder.appending(path: source.lastPathComponent)
        var refused: NSError?
        var failed: (any Error)?
        let coordinator = NSFileCoordinator()
        coordinator.purposeIdentifier = CoordinatedAccesses.purpose
        coordinator.coordinate(readingItemAt: source, options: .withoutChanges, error: &refused) { url in
            do { try FileManager().copyItem(at: url, to: file) } catch { failed = error }
        }
        if let error = refused ?? failed {
            BackupMaker.discard(file)
            throw error
        }
        return file
    }

    private static func coordinated(
        _ url: URL, _ options: NSFileCoordinator.WritingOptions, _ work: (URL) throws -> Void
    ) throws {
        var refused: NSError?
        var failed: (any Error)?
        let coordinator = NSFileCoordinator()
        coordinator.purposeIdentifier = CoordinatedAccesses.purpose
        coordinator.coordinate(writingItemAt: url, options: options, error: &refused) { url in
            do { try work(url) } catch { failed = error }
        }
        if let error = refused ?? failed { throw error }
    }
}
