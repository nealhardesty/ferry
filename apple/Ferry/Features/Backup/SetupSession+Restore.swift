import FerryCore
import Foundation

/// What is left to do after a restore, and choosing the folders again
/// (SPEC §13).
extension SetupSession {
    /// Works the list out again. Cheap while nothing was ever restored.
    func refreshRestoreTasks() async {
        let kept = services.defaults.restoreLeft
        let repositories = (try? await core.restoredRepositories()) ?? []
        guard kept != nil || !repositories.isEmpty || locations.contains(where: \.waitsToBePicked) else {
            return setRestoreTasks([])
        }
        // With the hidden ones: a sync's side can be a folder in a location.
        guard let all = try? await core.locations(), let syncs = try? await core.syncs(),
            let accounts = try? await core.accounts()
        else { return }
        let found = (kept ?? RestoreLeft()).tasks(
            in: RestoreWorld(
                locations: all, connections: connections, accounts: accounts, vaults: vaults,
                repositories: repositories, syncs: syncs))
        // Something new may have been restored while this was read.
        if services.defaults.restoreLeft == kept {
            let left = found.left.isEmpty ? nil : found.left
            if left != kept { services.defaults.restoreLeft = left }
        }
        setRestoreTasks(found.tasks)
    }

    /// Takes something off the list that the person does not want done.
    func leaveOut(_ task: RestoreTask) async {
        switch task {
        case .repository(let repository): try? await core.forgetRestoredRepository(id: repository.id)
        case .sync(let id, _, _): services.defaults.restoreLeft?.syncs.removeAll { $0 == id }
        case .connection(let record, _):
            services.defaults.restoreLeft?.asked.removeAll {
                $0.name == record.name && ($0.kind == .password || $0.kind == .sshKey)
            }
        case .account(let record):
            services.defaults.restoreLeft?.asked.removeAll { $0.name == record.displayName && $0.kind == .signIn }
        case .vault(let status):
            services.defaults.restoreLeft?.asked.removeAll { $0.name == status.vault.name && $0.kind == .vaultPassword }
        case .folder: break
        }
        await refreshRestoreTasks()
    }

    // MARK: Folders

    /// Asks which folder a restored location is on this device. False when
    /// the picker was closed.
    @discardableResult
    func chooseFolder(for location: LocationRecord) async throws -> Bool {
        var start: URL?
        if let was = location.was, WholePlace.iCloudDrive.isTop(was) || ICloudNames.isICloud(path: was) {
            start = URL(fileURLWithPath: was, isDirectory: true)
        }
        guard let url = await services.asking.pick(startingAt: start) else { return false }
        try await pickFolder(for: location.id, url: url)
        return true
    }

    /// Takes the folder that was picked. Ferry's own storage needs no
    /// bookmark, and with one it would sync only while Ferry is open.
    func pickFolder(for id: Int64, url: URL) async throws {
        let folder = try services.folders.adopt(url)
        let isOwn =
            if let documents = try? await core.folders().documentsDir {
                PickedFolderName.below(folder.path, in: documents) != nil
                    || ICloudNames.isOwnContainer(path: folder.path)
            } else { false }
        do {
            _ = try await core.pickLocationFolder(
                id: id, path: folder.path, bookmark: isOwn ? nil : folder.bookmark)
        } catch {
            releaseFolder(at: folder.path)
            throw error
        }
        if isOwn { releaseFolder(at: folder.path) }
        await refresh()
        await refreshRestoreTasks()
    }

    /// Closes a folder just adopted, unless a location has it open.
    private func releaseFolder(at path: String) {
        guard !locations.contains(where: { $0.hasBookmark && $0.path == path }) else { return }
        services.folders.close(path: path)
    }

    /// Picks the folders that are inside Ferry's own storage by itself.
    func pickOwnFolders(among waiting: [LocationRecord]) async {
        guard let documents = try? await core.folders().documentsDir else { return }
        let needsCloud = waiting.contains { ICloudNames.isOwnContainer(path: $0.was ?? "") }
        let cloud = needsCloud ? await services.icloud.ownFolder()?.path(percentEncoded: false) : nil
        for location in waiting {
            guard let path = RestoredFolder.path(was: location.was, documents: documents, iCloud: cloud) else {
                continue
            }
            _ = try? await core.pickLocationFolder(id: location.id, path: path, bookmark: nil)
        }
    }
}
