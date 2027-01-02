#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The backup of the stand-in core: files that only it can read, and one
    /// sample to look into, as a person's old phone would have left it.
    ///
    /// The file on disk holds a number and nothing of what it stands for.
    final class PreviewBackup: Sendable {
        /// The passphrase of the sample file.
        static let samplePassphrase = "a boat for two"
        /// What the sample file says: `write(sample:)`, for previews and tests.
        private static let sampleMark = "ferry preview backup: sample"
        private static let mark = "ferry preview backup: "

        struct State: Sendable {
            /// What was written in this process: the passphrase, by number.
            var written: [Int: String?] = [:]
            var kept: String?
            var changed = true
            var lastMs: Int64?
            var failedMs: Int64?
            var failedCode: String?
            var repositories: [RestoredRepository] = []
            /// What the next write fails with.
            var fault: FerryError?
        }

        let state = Mutex(State())

        func change<T: Sendable>(_ body: (inout State) throws -> T) rethrows -> T {
            try state.withLock { try body(&$0) }
        }

        static func write(sample file: URL) throws { try Data(sampleMark.utf8).write(to: file) }

        /// Whether a file needs a passphrase, and which; throws for any other.
        func passphrase(of file: URL) throws -> String? {
            let text = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
            if text == Self.sampleMark { return Self.samplePassphrase }
            guard text.hasPrefix(Self.mark), let number = Int(text.dropFirst(Self.mark.count)),
                let known = state.withLock({ $0.written[number] })
            else { throw PreviewSetup.error(.unsupported, "backup.not-a-backup") }
            return known
        }

        func write(to file: URL, passphrase: String?) throws {
            let number = state.withLock { state -> Int in
                state.written[state.written.count + 1] = .some(passphrase)
                return state.written.count
            }
            try Data((Self.mark + String(number)).utf8).write(to: file)
        }
    }

    extension PreviewCore {
        func writeBackup(to file: URL, options: BackupOptions) async throws -> BackupWritten {
            if let fault = backup.change({ $0.fault }) { throw fault }
            let passphrase: String?
            switch options.passphrase {
            case .none: passphrase = nil
            case .given(let text): passphrase = text
            case .kept:
                guard let kept = backup.change({ $0.kept }) else {
                    throw PreviewSetup.error(.locked, "backup.passphrase.none-kept")
                }
                passphrase = kept
            }
            if passphrase?.isEmpty == true { throw PreviewSetup.error(.unsupported, "backup.passphrase.empty") }
            await setup.pause()
            try backup.write(to: file, passphrase: passphrase)
            let (connections, vaults) = setup.read { ($0.connections, $0.vaults) }
            var asked = vaults.filter { !$0.record.keepPassword || !options.includeSecrets }.map {
                BackupAsked(kind: .vaultPassword, name: $0.record.name)
            }
            if !options.includeSecrets {
                asked =
                    connections.filter(\.hasSecret).map {
                        BackupAsked(kind: $0.kind == .ssh ? .sshKey : .password, name: $0.name)
                    } + asked
            }
            return BackupWritten(
                path: file.path(percentEncoded: false), bytes: 18_432, encrypted: passphrase != nil,
                withSecrets: options.includeSecrets, items: 24, askedFor: asked, fingerprint: "preview")
        }

        func backupFileName(encrypted: Bool) async throws -> String {
            let stamp = Date().formatted(
                Date.VerbatimFormatStyle(
                    format:
                        "\(year: .defaultDigits)\(month: .twoDigits)\(day: .twoDigits)-\(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased))\(minute: .twoDigits)\(second: .twoDigits)",
                    timeZone: .gmt, calendar: Calendar(identifier: .gregorian)))
            return "ferry-backup-my-iphone-3fa9c1-\(stamp).json" + (encrypted ? ".age" : "")
        }

        /// By the name alone, as the core does it: every copy of this
        /// device has the same six digits before its date.
        func oldBackups(names: [String], keep: UInt32) async throws -> [String] {
            let own = names.filter { $0.hasPrefix("ferry-backup-") && $0.contains("-3fa9c1-") }
            return Array(own.sorted(by: >).dropFirst(max(1, Int(keep))))
        }

        func backupStatus() async throws -> BackupStatus {
            backup.change { state in
                let day: Int64 = 24 * 3_600_000
                let rested = state.lastMs.map { Int64(Date().timeIntervalSince1970 * 1000) - $0 >= day } ?? true
                return BackupStatus(
                    fingerprint: "preview", changed: state.changed, due: state.changed && rested, lastMs: state.lastMs,
                    failedMs: state.failedMs, failedCode: state.failedCode)
            }
        }

        func noteBackupMade(fingerprint: String) async throws {
            backup.change { state in
                state.changed = false
                state.lastMs = Int64(Date().timeIntervalSince1970 * 1000)
                state.failedMs = nil
                state.failedCode = nil
            }
        }

        func noteBackupFailed(code: String) async throws {
            backup.change { state in
                state.failedMs = Int64(Date().timeIntervalSince1970 * 1000)
                state.failedCode = code
            }
        }

        func keepBackupPassphrase(_ passphrase: String?) async throws {
            if passphrase?.isEmpty == true { throw PreviewSetup.error(.unsupported, "backup.passphrase.empty") }
            backup.change { $0.kept = passphrase }
        }

        func hasBackupPassphrase() async throws -> Bool { backup.change { $0.kept != nil } }

        // MARK: A folder of Ferry's

        func backupNames(in folder: ItemPlace) async throws -> [String] {
            try await browse(
                request: BrowseRequest(
                    locationId: folder.locationId, path: folder.path, sort: nil, showHidden: true, mode: .refresh,
                    offset: 0, limit: 1000)
            ).items.map(\.name)
        }

        func putBackup(_ file: URL, at place: ItemPlace) async throws {
            _ = try await createFile(
                locationId: place.locationId, path: place.path, content: try Data(contentsOf: file))
        }

        func removeBackup(at place: ItemPlace) async throws {
            _ = try await queueDelete(locationId: place.locationId, paths: [place.path])
        }

        // MARK: Bringing back

        func openBackup(at file: URL, passphrase: String?) async throws -> any BackupFileProtocol {
            let wanted = try backup.passphrase(of: file)
            await setup.pause()
            if let wanted {
                let given = passphrase.flatMap { $0.isEmpty ? nil : $0 }
                guard let tried = given ?? backup.change({ $0.kept }) else {
                    throw PreviewSetup.error(.locked, "backup.passphrase.needed")
                }
                guard tried == wanted else {
                    throw given == nil
                        ? PreviewSetup.error(.locked, "backup.passphrase.needed")
                        : PreviewSetup.error(.auth, "backup.passphrase.wrong")
                }
            }
            return PreviewBackupFile(core: self, encrypted: wanted != nil)
        }

        func pickLocationFolder(id: Int64, path: String, bookmark: Data?) async throws -> LocationRecord {
            let record = try setup.change { state -> LocationRecord in
                guard let index = state.locations.firstIndex(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                let old = state.locations[index]
                guard old.waitsToBePicked else { throw PreviewSetup.error(.conflict, "location.folder.picked") }
                let record = LocationRecord(
                    id: old.id, name: old.name, kind: old.kind, connectionId: nil, path: path, vaultId: nil,
                    hasBookmark: bookmark != nil, abilities: nil, probedMs: nil, createdMs: old.createdMs,
                    updatedMs: PreviewData.now)
                state.locations[index] = record
                state.bookmarks[id] = bookmark
                return record
            }
            send(.definitionsChanged(what: .locations))
            send(.syncsChanged)
            return record
        }

        func restoredRepositories() async throws -> [RestoredRepository] { backup.change { $0.repositories } }

        func cloneRestoredRepository(id: String) async throws -> any GitCloneRun {
            guard let found = backup.change({ state in state.repositories.first { $0.id == id } }) else {
                throw PreviewSetup.error(.notFound, "backup.repository.unknown")
            }
            let run = try await gitClone(
                GitCloneRequest(
                    address: found.address, name: found.name, parent: nil, shallow: false,
                    credentials: found.accountId == nil ? .none : .gitHub, certificate: nil))
            return PreviewRestoredClone(run: run) { [backup] in
                backup.change { state in state.repositories.removeAll { $0.id == id } }
            }
        }

        func forgetRestoredRepository(id: String) async throws {
            backup.change { state in state.repositories.removeAll { $0.id == id } }
        }
    }

    /// A clone that takes its repository off the list when it is done.
    private final class PreviewRestoredClone: GitCloneRun {
        private let run: any GitCloneRun
        private let done: @Sendable () -> Void

        init(run: any GitCloneRun, done: @escaping @Sendable () -> Void) {
            self.run = run
            self.done = done
        }

        func progress() -> AsyncStream<GitCloneProgress> { run.progress() }
        func cancel() { run.cancel() }
        func wait() async throws -> GitRepository {
            let made = try await run.wait()
            done()
            return made
        }
    }

    /// The sample backup: one of each thing a person would have.
    final class PreviewBackupFile: BackupFileProtocol {
        private let core: PreviewCore
        private let encrypted: Bool

        init(core: PreviewCore, encrypted: Bool) {
            self.core = core
            self.encrypted = encrypted
        }

        static let pictures = "Camera Pictures"
        static let server = "Attic server"
        static let sync = "Pictures to the attic"
        static let repository = "notes"

        private func item(
            _ key: String, _ kind: BackupItemKind, _ name: String, _ detail: String?, here: Bool = false,
            standing: BackupStanding? = nil, needs: [String] = [], asks: BackupAskedKind? = nil, pick: Bool = false
        ) -> BackupItem {
            let standing = standing ?? (here ? .here : .new)
            return BackupItem(
                key: key, kind: kind, name: name, detail: detail, standing: standing, suggested: standing == .new,
                newName: nil, needs: needs, asks: standing == .new ? asks : nil, mustBePicked: pick && !here)
        }

        func contents() async throws -> BackupContents {
            let (connections, locations, theme) = core.setup.read { state in
                (
                    Set(state.connections.map(\.name)), Set(state.locations.map(\.name)),
                    state.settings["appearance.theme"]
                )
            }
            let syncs = Set(try await core.syncs().map(\.sync.settings.name))
            let cloned = try await core.restoredRepositories().map(\.name)
            var items = [
                item(
                    "connection:1", .connection, Self.server, "sam@attic.local", here: connections.contains(Self.server)
                ),
                item(
                    "connection:2", .connection, "Cloud files", "https://files.example/dav",
                    here: connections.contains("Cloud files"), asks: .password),
                item(
                    "location:1", .location, Self.pictures, "/private/var/mobile/Camera Pictures",
                    here: locations.contains(Self.pictures), pick: true),
                item(
                    "location:2", .location, "Attic", "backup", here: locations.contains("Attic"),
                    needs: ["connection:1"]),
                item(
                    "location:3", .location, "Cloud files", nil, here: locations.contains("Cloud files"),
                    needs: ["connection:2"]),
                item(
                    "sync:1", .sync, Self.sync, "\(Self.pictures) and Attic", here: syncs.contains(Self.sync),
                    needs: ["location:1", "location:2"]),
                item(
                    "repository:0", .repository, Self.repository, "https://git.example/sam/notes.git",
                    here: cloned.contains(Self.repository)),
                item(
                    "setting:appearance.theme", .setting, "appearance.theme", "dark",
                    standing: theme == nil ? .new : theme == "\"dark\"" ? .here : .different),
                item("setting:sync.trash_days", .setting, "sync.trash_days", "12"),
            ]
            items.append(
                item(
                    "connection:9", .connection, "Something newer", nil,
                    standing: .unusable(code: "backup.item.unknown-kind")))
            return BackupContents(
                madeMs: PreviewData.now, madeOn: "Sam's old iPhone", madeWith: "0.14.0", encrypted: encrypted,
                withSecrets: true, items: items)
        }

        func restore(keys: [String]) async throws -> BackupRestored {
            let all = try await contents().items
            var coming: [BackupItem] = []
            func take(_ key: String) {
                guard let item = all.first(where: { $0.key == key }), !coming.contains(item) else { return }
                item.needs.forEach(take)
                if item.standing != .here { coming.append(item) }
            }
            keys.forEach(take)
            await core.setup.pause()
            let wanted = Set(coming.map(\.key))
            let pick = core.setup.change { state -> [LocationRecord] in
                func connect(_ id: Int64, _ name: String, _ settings: ConnectionSettings, secret: Bool) {
                    state.connections.append(
                        PreviewSetup.connection(id: id, name: name, settings: settings, hasSecret: secret))
                }
                if wanted.contains("connection:1") {
                    connect(
                        71, Self.server,
                        .smb(
                            smb: SmbSettings(
                                host: "attic.local", awayHost: nil, port: 445, share: "data", user: "sam", domain: nil,
                                signIn: .account)), secret: true)
                }
                if wanted.contains("connection:2") {
                    connect(
                        72, "Cloud files",
                        .webDav(
                            webdav: WebDavSettings(
                                url: "https://files.example/dav", user: "sam", pinnedCertificate: nil)), secret: false)
                }
                var pick: [LocationRecord] = []
                if wanted.contains("location:1") {
                    let folder = LocationRecord(
                        id: 73, name: Self.pictures, kind: .device, connectionId: nil, path: "", vaultId: nil,
                        hasBookmark: false, abilities: nil, probedMs: nil, createdMs: PreviewData.now,
                        updatedMs: PreviewData.now, waitsToBePicked: true, was: "/private/var/mobile/Camera Pictures")
                    state.locations.append(folder)
                    pick.append(folder)
                }
                if wanted.contains("location:2") {
                    state.locations.append(
                        PreviewData.location(id: 74, name: "Attic", kind: .remote, path: "backup", connection: 71))
                }
                if wanted.contains("location:3") {
                    state.locations.append(
                        PreviewData.location(id: 75, name: "Cloud files", kind: .remote, path: "", connection: 72))
                }
                if wanted.contains("setting:appearance.theme") { state.settings["appearance.theme"] = "\"dark\"" }
                return pick
            }
            var syncIds: [Int64] = []
            if wanted.contains("sync:1") {
                let draft = newSyncDraft(
                    name: Self.sync, hubLocationId: 73, targetLocationIds: [74], mode: .twoWay
                ).with(enabled: false)
                syncIds.append(try await core.addSync(draft: draft).sync.sync.id)
            }
            if wanted.contains("repository:0") {
                core.backup.change { state in
                    state.repositories.append(
                        RestoredRepository(
                            id: "notes", name: Self.repository, address: "https://git.example/sam/notes.git",
                            branch: "main", accountId: nil, userName: nil, hasToken: false))
                }
            }
            core.send(.definitionsChanged(what: .connections))
            core.send(.definitionsChanged(what: .locations))
            return BackupRestored(
                added: coming.map(\.key), toPick: pick,
                askedFor: coming.compactMap { item in item.asks.map { BackupAsked(kind: $0, name: item.name) } },
                syncIds: syncIds)
        }
    }
#endif
