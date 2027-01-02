import FerryCore
import Foundation

/// What a restore leaves for the person (SPEC §13): kept on the device, so
/// that the list can be left and found again. The folders and repositories
/// on it are the core's own lists and are not kept here.
struct RestoreLeft: Codable, Equatable, Sendable {
    /// Passwords and sign-ins that were not in the file.
    var asked: [BackupLacks] = []
    /// The syncs that came in, switched off.
    var syncs: [Int64] = []

    var isEmpty: Bool { asked.isEmpty && syncs.isEmpty }

    mutating func add(_ other: RestoreLeft) {
        asked += other.asked.filter { !asked.contains($0) }
        syncs += other.syncs.filter { !syncs.contains($0) }
    }
}

/// One thing left to do, with what a button for it needs.
enum RestoreTask: Identifiable, Equatable, Sendable {
    /// A folder on this device to choose again.
    case folder(LocationRecord)
    /// A connection without its password or key.
    case connection(ConnectionRecord, key: Bool)
    /// An account to sign in to.
    case account(AccountRecord)
    case vault(VaultStatus)
    case repository(RestoredRepository)
    /// A sync that is off. `waits`: a folder of it is still to be chosen.
    case sync(id: Int64, name: String, waits: Bool)

    var id: String {
        switch self {
        case .folder(let record): "folder.\(record.id)"
        case .connection(let record, _): "connection.\(record.id)"
        case .account(let record): "account.\(record.id)"
        case .vault(let status): "vault.\(status.vault.id)"
        case .repository(let repository): "repository.\(repository.id)"
        case .sync(let id, _, _): "sync.\(id)"
        }
    }
}

/// What is there now, for working out what is left.
struct RestoreWorld: Sendable {
    var locations: [LocationRecord]
    var connections: [ConnectionRecord]
    var accounts: [AccountRecord]
    var vaults: [VaultStatus]
    var repositories: [RestoredRepository]
    var syncs: [SyncOverview]
}

extension RestoreLeft {
    /// The list as it stands, in the order to do it: a folder before the
    /// sync that needs it. What is done is taken off for good, so that a
    /// password that fails next month does not come back here.
    func tasks(in world: RestoreWorld) -> (tasks: [RestoreTask], left: RestoreLeft) {
        var left = RestoreLeft()
        var tasks = world.locations.filter { $0.waitsToBePicked && !$0.hidden }.map(RestoreTask.folder)
        for lack in asked {
            let task: RestoreTask? =
                switch lack.kind {
                case .password, .sshKey:
                    world.connections.first { $0.name == lack.name && !$0.hasSecret }
                        .map { .connection($0, key: lack.kind == .sshKey) }
                case .signIn:
                    world.accounts.first { $0.displayName == lack.name && $0.state == .needsSignIn }
                        .map { .account($0) }
                case .vaultPassword:
                    world.vaults.first { $0.vault.name == lack.name && !$0.unlocked }.map { .vault($0) }
                case .token, .sharePassword:
                    // A repository asks for its token as it is cloned; web
                    // shares are not in this app yet.
                    nil
                }
            guard let task else { continue }
            left.asked.append(lack)
            tasks.append(task)
        }
        tasks += world.repositories.map(RestoreTask.repository)
        for id in syncs {
            guard let sync = world.syncs.first(where: { $0.sync.id == id }), !sync.sync.settings.enabled else {
                continue
            }
            left.syncs.append(id)
            let sides = [sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)
            let waits = sides.contains { side in
                let record = world.locations.first { $0.id == side }
                let above = record?.parentLocationId.flatMap { id in world.locations.first { $0.id == id } }
                return record?.waitsToBePicked == true || above?.waitsToBePicked == true
            }
            tasks.append(.sync(id: id, name: sync.sync.settings.name, waits: waits))
        }
        return (tasks, left)
    }
}

/// Folders from a backup that Ferry can find again without asking: those
/// inside its own storage, which has no picking on any device.
enum RestoredFolder {
    /// What the core calls Ferry's own folder in a backup.
    static let own = "Ferry"

    /// The path on this device of a folder that was `was` on another.
    /// `nil`: the person must say which folder it is.
    static func path(was: String?, documents: String, iCloud: String?) -> String? {
        guard let was else { return nil }
        if was == own { return trimmed(documents) }
        if was.hasPrefix(own + "/") { return inside(documents, was.dropFirst(own.count + 1)) }
        if ICloudNames.isOwnContainer(path: was), let iCloud {
            guard let parts = was.range(of: "iCloud~com~roadwaffle~ferry/Documents") else { return nil }
            return inside(iCloud, was[parts.upperBound...])
        }
        return nil
    }

    /// Whether a folder was inside Ferry's own storage.
    static func isOwn(was: String?) -> Bool {
        path(was: was, documents: "/", iCloud: "/") != nil
    }

    private static func inside(_ folder: String, _ below: Substring) -> String? {
        let parts = below.split(separator: "/")
        // A path that climbs is not a path inside the folder.
        guard !parts.contains("..") else { return nil }
        return ([Substring(trimmed(folder))] + parts).joined(separator: "/")
    }

    private static func trimmed(_ path: String) -> String {
        path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }
}
