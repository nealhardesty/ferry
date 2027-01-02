#if DEBUG
    import FerryCore
    import Foundation

    /// The setup calls, answered from `PreviewSetup`. Each change is announced
    /// with the event the core would send, so a screen that follows events
    /// behaves in a preview as it does in the app.
    extension PreviewCore {
        // MARK: Connections

        func backends() async throws -> [BackendInfo] {
            [
                BackendInfo(kind: .smb, built: true),
                BackendInfo(kind: .s3, built: true),
                BackendInfo(kind: .webDav, built: true),
                BackendInfo(kind: .googleDrive, built: true),
                BackendInfo(kind: .ssh, built: true),
            ]
        }

        func connections() async throws -> [ConnectionRecord] {
            setup.read { $0.connections.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending } }
        }

        func addConnection(draft: ConnectionDraft) async throws -> ConnectionRecord {
            try Self.check(draft)
            let record = setup.change { state -> ConnectionRecord in
                state.nextId += 1
                let record = PreviewSetup.connection(
                    id: state.nextId, name: draft.name, settings: draft.settings,
                    state: draft.accountId == nil ? .unknown : .ok,
                    hasSecret: !(draft.secret ?? "").isEmpty, accountId: draft.accountId)
                state.connections.append(record)
                state.secrets[record.id] = draft.secret
                return record
            }
            send(.definitionsChanged(what: .connections))
            return record
        }

        func updateConnection(id: Int64, draft: ConnectionDraft) async throws -> ConnectionRecord {
            try Self.check(draft)
            // Asked first: a use is read with a lock of its own.
            var used = false
            for location in setup.read({ state in state.locations.filter { $0.connectionId == id }.map(\.id) })
            where try await !locationUse(id: location).removable { used = true }
            let record = try setup.change { state -> ConnectionRecord in
                guard let index = state.connections.firstIndex(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "connection.not-found")
                }
                let old = state.connections[index]
                guard old.kind == draft.settings.kind else {
                    throw PreviewSetup.error(.unsupported, "connection.kind.fixed")
                }
                // Refused while something uses a location on it (SPEC §8.11).
                if case .smb(let before) = old.settings, case .smb(let after) = draft.settings,
                    before.share.lowercased() != after.share.lowercased(), used
                {
                    throw PreviewSetup.error(.conflict, "connection.smb.share.in-use")
                }
                if case .ssh(let before) = old.settings, case .ssh(let after) = draft.settings,
                    (before.folder ?? "") != (after.folder ?? ""), used
                {
                    throw PreviewSetup.error(.conflict, SshCode.folderInUse)
                }
                if let secret = draft.secret { state.secrets[id] = secret.isEmpty ? nil : secret }
                let record = PreviewSetup.connection(
                    id: id, name: draft.name, settings: draft.settings,
                    hasSecret: state.secrets[id] != nil)
                state.connections[index] = record
                return record
            }
            showShares(of: record)
            send(.definitionsChanged(what: .connections))
            return record
        }

        /// The tops of a connection's locations show what its shares now are.
        private func showShares(of record: ConnectionRecord) {
            guard case .smb(let smb) = record.settings else { return }
            let tops = setup.read { state in
                state.locations.filter { $0.connectionId == record.id && $0.path.isEmpty && !$0.hidden }.map(\.id)
            }
            for id in tops { world.setTop(of: id, smb: smb) }
        }

        func removeConnection(id: Int64) async throws {
            try setup.change { state in
                guard !state.locations.contains(where: { $0.connectionId == id }) else {
                    throw PreviewSetup.error(
                        .conflict, "connection.in-use", message: "a location is still on this connection")
                }
                state.connections.removeAll { $0.id == id }
                state.secrets[id] = nil
            }
            send(.definitionsChanged(what: .connections))
        }

        func testConnection(id: Int64) async throws -> any ConnectionTestRunProtocol {
            let (record, secret) = try setup.read { state -> (ConnectionRecord, String?) in
                guard let record = state.connections.first(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "connection.not-found")
                }
                return (record, state.secrets[id])
            }
            let report = Self.examine(
                ConnectionDraft(name: record.name, settings: record.settings, secret: secret, accountId: nil))
            setup.change { state in
                guard let index = state.connections.firstIndex(where: { $0.id == id }) else { return }
                state.connections[index] = PreviewSetup.connection(
                    id: id, name: record.name, settings: record.settings, state: report.state,
                    code: report.failure?.detail().code,
                    lastSuccess: report.ok ? PreviewData.now : record.lastSuccessMs, hasSecret: record.hasSecret)
            }
            if report.state != record.state {
                send(.connectionStateChanged(connectionId: id, state: report.state))
            }
            return PreviewConnectionTestRun(report: report, delay: setup.delay)
        }

        func testConnectionDraft(draft: ConnectionDraft) async throws -> any ConnectionTestRunProtocol {
            PreviewConnectionTestRun(report: Self.examine(draft), delay: setup.delay)
        }

        func connectionShares(id: Int64) async throws -> [ShareInfo] {
            let kind = setup.read { state in state.connections.first { $0.id == id }?.kind }
            guard kind == .smb else {
                throw PreviewSetup.error(.unsupported, "connection.shares.unsupported")
            }
            await setup.pause()
            return Self.sampleShares
        }

        func testConnectionEdit(id: Int64, draft: ConnectionDraft) async throws -> any ConnectionTestRunProtocol {
            let stored = try setup.read { state -> String? in
                guard state.connections.contains(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "connection.not-found")
                }
                return state.secrets[id]
            }
            // The stored secret stands in when the draft gives none.
            let whole = ConnectionDraft(
                name: draft.name, settings: draft.settings, secret: draft.secret ?? stored, accountId: draft.accountId)
            return PreviewConnectionTestRun(report: Self.examine(whole), delay: setup.delay)
        }

        func fetchCertificate(url: String) async throws -> ServerCertificate {
            guard let address = URL(string: url), address.scheme?.lowercased() == "https", let host = address.host()
            else { throw PreviewSetup.error(.unsupported, "store.tls.not-https") }
            if host == PreviewSetup.offlineHost { throw PreviewSetup.error(.unreachable, "store.unreachable") }
            let hex = PreviewSetup.selfSignedFingerprint
            let pairs = stride(from: 0, to: hex.count, by: 2).map { offset -> String in
                let start = hex.index(hex.startIndex, offsetBy: offset)
                return hex[start..<hex.index(start, offsetBy: 2)].uppercased()
            }
            return ServerCertificate(fingerprint: hex, fingerprintShown: pairs.joined(separator: ":"), der: Data())
        }

        func accounts() async throws -> [AccountRecord] {
            setup.read { $0.accounts }
        }

        // MARK: Google Drive

        func driveCallbackScheme(clientId: String) async throws -> String {
            let suffix = ".apps.googleusercontent.com"
            let trimmed = clientId.trimmingCharacters(in: .whitespacesAndNewlines)
            guard trimmed.hasSuffix(suffix), trimmed.count > suffix.count else {
                throw PreviewSetup.error(.auth, "drive.client.invalid")
            }
            return "com.googleusercontent.apps." + trimmed.dropLast(suffix.count)
        }

        func beginDriveSignIn(draft: DriveSignInDraft) async throws -> DriveSignIn {
            let scheme: String
            if draft.clientId.isEmpty {
                guard let id = draft.accountId, setup.read({ state in state.accounts.contains { $0.id == id } }) else {
                    throw PreviewSetup.error(.auth, "drive.client.missing")
                }
                scheme = "com.googleusercontent.apps.preview"
            } else {
                scheme = try await driveCallbackScheme(clientId: draft.clientId)
            }
            let id = setup.change { state -> UInt64 in
                state.nextId += 1
                let id = UInt64(state.nextId)
                state.signIns[id] = draft
                return id
            }
            return DriveSignIn(
                id: id, url: "https://accounts.google.com/o/oauth2/v2/auth?preview=1",
                redirectUri: "\(scheme):/oauth2redirect", callbackScheme: scheme)
        }

        func completeDriveSignIn(signInId: UInt64, redirectUrl: String) async throws -> AccountRecord {
            await setup.pause()
            let account = try setup.change { state -> AccountRecord in
                guard let draft = state.signIns.removeValue(forKey: signInId) else {
                    throw PreviewSetup.error(.notFound, "drive.sign-in.unknown")
                }
                if redirectUrl.contains(PreviewSetup.declinedRedirect) {
                    throw PreviewSetup.error(.cancelled, "drive.sign-in.declined")
                }
                if redirectUrl.contains(PreviewSetup.untickedRedirect) {
                    throw PreviewSetup.error(
                        .auth, "store.auth", message: "access to Google Drive was not granted during sign-in")
                }
                guard redirectUrl.contains("code=") else {
                    throw PreviewSetup.error(.auth, "drive.sign-in.refused", message: "the redirect carries no code")
                }
                state.nextId += 1
                let id = draft.accountId ?? state.nextId
                let account = AccountRecord(
                    id: id, kind: .google, displayName: PreviewSetup.googleLogin, login: PreviewSetup.googleLogin,
                    scopes: ["https://www.googleapis.com/auth/drive"], state: .ok, hasToken: true,
                    createdMs: PreviewData.now, updatedMs: PreviewData.now)
                state.accounts.removeAll { $0.id == id }
                state.accounts.append(account)
                state.connections = state.connections.map { $0.accountId == id ? Self.with($0, state: .ok) : $0 }
                return account
            }
            send(.definitionsChanged(what: .connections))
            return account
        }

        func cancelDriveSignIn(signInId: UInt64) async {
            setup.change { $0.signIns[signInId] = nil }
        }

        func driveSignOut(accountId: Int64) async throws -> AccountRecord {
            let account = try setup.change { state -> AccountRecord in
                guard let old = state.accounts.first(where: { $0.id == accountId }) else {
                    throw PreviewSetup.error(.notFound, "account.not-found")
                }
                let account = AccountRecord(
                    id: old.id, kind: old.kind, displayName: old.displayName, login: old.login, scopes: old.scopes,
                    state: .needsSignIn, hasToken: false, createdMs: old.createdMs, updatedMs: PreviewData.now)
                state.accounts = state.accounts.map { $0.id == accountId ? account : $0 }
                state.connections = state.connections.map {
                    $0.accountId == accountId ? Self.with($0, state: .needsSignIn) : $0
                }
                return account
            }
            send(.definitionsChanged(what: .connections))
            return account
        }

        func driveNeedsSignIn(accountId: Int64) async throws -> Bool {
            try setup.read { state in
                guard let account = state.accounts.first(where: { $0.id == accountId }) else {
                    throw PreviewSetup.error(.notFound, "account.not-found")
                }
                return account.state == .needsSignIn
            }
        }

        func driveAccountInfo(accountId: Int64) async throws -> DriveAccountInfo {
            guard try await !driveNeedsSignIn(accountId: accountId) else {
                throw PreviewSetup.error(.auth, "drive.sign-in.needed")
            }
            return DriveAccountInfo(
                email: PreviewSetup.googleLogin, displayName: "Sam Example", used: 41_300_000_000,
                total: 107_374_182_400)
        }

        func removeAccount(id: Int64) async throws {
            try setup.change { state in
                if state.connections.contains(where: { $0.accountId == id }) {
                    throw PreviewSetup.error(.conflict, "account.in-use")
                }
                state.accounts.removeAll { $0.id == id }
            }
        }

        private static func with(_ record: ConnectionRecord, state: ConnectionState) -> ConnectionRecord {
            ConnectionRecord(
                id: record.id, name: record.name, kind: record.kind, settings: record.settings,
                hasSecret: record.hasSecret, accountId: record.accountId, state: state, stateCode: nil,
                lastSuccessMs: record.lastSuccessMs, backendBuilt: record.backendBuilt, createdMs: record.createdMs,
                updatedMs: PreviewData.now)
        }

        // MARK: Folder bookmarks

        func locationBookmark(id: Int64) async throws -> Data? {
            try setup.read { state in
                guard state.locations.contains(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                return state.bookmarks[id]
            }
        }

        func updateLocationBookmark(id: Int64, bookmark: Data?, path: String?) async throws -> LocationRecord {
            let record = try setup.change { state -> LocationRecord in
                guard let old = state.locations.first(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                if let path, path != old.path, old.kind != .device {
                    throw PreviewSetup.error(.unsupported, "location.path.not-device")
                }
                let record = LocationRecord(
                    id: old.id, name: old.name, kind: old.kind, connectionId: old.connectionId, path: path ?? old.path,
                    vaultId: old.vaultId, hasBookmark: bookmark != nil, abilities: old.abilities,
                    probedMs: old.probedMs, createdMs: old.createdMs, updatedMs: PreviewData.now,
                    placeNumber: old.placeNumber + (path ?? old.path == old.path ? 0 : 1))
                state.locations = state.locations.map { $0.id == id ? record : $0 }
                state.bookmarks[id] = bookmark
                return record
            }
            send(.definitionsChanged(what: .locations))
            return record
        }

        // MARK: Locations

        func locations() async throws -> [LocationRecord] {
            setup.read { $0.locations.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending } }
        }

        func addLocation(draft: LocationDraft) async throws -> LocationRecord {
            let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { throw PreviewSetup.error(.unsupported, "location.name.empty") }
            let record = try setup.change { state -> LocationRecord in
                if let connection = draft.connectionId,
                    !state.connections.contains(where: { $0.id == connection })
                {
                    throw PreviewSetup.error(.notFound, "connection.not-found")
                }
                state.nextId += 1
                let record = LocationRecord(
                    id: state.nextId, name: name, kind: draft.connectionId == nil ? .device : .remote,
                    connectionId: draft.connectionId, path: draft.path, vaultId: nil,
                    hasBookmark: draft.bookmark != nil, abilities: nil, probedMs: PreviewData.now,
                    createdMs: PreviewData.now, updatedMs: PreviewData.now)
                state.locations.append(record)
                state.bookmarks[record.id] = draft.bookmark
                return record
            }
            if let connection = setup.read({ state in state.connections.first { $0.id == record.connectionId } }),
                connection.isToAllShares
            {
                showShares(of: connection)
            }
            send(.definitionsChanged(what: .locations))
            return record
        }

        func renameLocation(id: Int64, name: String) async throws -> LocationRecord {
            let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { throw PreviewSetup.error(.unsupported, "location.name.empty") }
            let record = try setup.change { state -> LocationRecord in
                guard let index = state.locations.firstIndex(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                let old = state.locations[index]
                let record = LocationRecord(
                    id: old.id, name: name, kind: old.kind, connectionId: old.connectionId, path: old.path,
                    vaultId: old.vaultId, hasBookmark: old.hasBookmark, abilities: old.abilities,
                    probedMs: old.probedMs, createdMs: old.createdMs, updatedMs: PreviewData.now,
                    placeNumber: old.placeNumber)
                state.locations[index] = record
                return record
            }
            send(.definitionsChanged(what: .locations))
            return record
        }

        func locationUse(id: Int64) async throws -> LocationUse {
            let syncs = try await syncs()
            let asHub = UInt64(syncs.filter { $0.sync.settings.hubLocationId == id }.count)
            let asTarget = UInt64(syncs.flatMap(\.targets).filter { $0.locationId == id }.count)
            return try setup.read { state in
                guard state.locations.contains(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                let vaults = UInt64(state.vaults.filter { $0.record.storageLocationId == id }.count)
                return LocationUse(
                    syncsAsHub: asHub, syncTargets: asTarget, vaults: vaults, shares: 0, repos: 0,
                    favourites: id == 2 ? 2 : 0, removable: vaults + asHub + asTarget == 0)
            }
        }

        func removeLocation(id: Int64) async throws {
            try setup.change { state in
                guard let location = state.locations.first(where: { $0.id == id }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                if location.kind == .vault {
                    throw PreviewSetup.error(.conflict, "location.is-vault")
                }
                if state.vaults.contains(where: { $0.record.storageLocationId == id }) {
                    throw PreviewSetup.error(.conflict, "location.in-use")
                }
                state.locations.removeAll { $0.id == id }
            }
            send(.definitionsChanged(what: .locations))
        }

        func locationUsage(id: Int64) async throws -> StorageUsage {
            let kind = setup.read { state in state.locations.first { $0.id == id }?.kind }
            switch kind {
            case .device:
                return StorageUsage(used: 41_200_000_000, available: 86_800_000_000, total: 128_000_000_000)
            case .remote where id == 2 || id == 6:
                return StorageUsage(used: 2_910_000_000_000, available: 1_090_000_000_000, total: 4_000_000_000_000)
            case nil:
                throw PreviewSetup.error(.notFound, "location.not-found")
            default:
                throw PreviewSetup.error(.unsupported, "store.unsupported.missing_ability")
            }
        }

        func locationUsage(id: Int64, path: String) async throws -> StorageUsage {
            guard world.state.withLock({ $0.shareTops.contains(id) }) else { return try await locationUsage(id: id) }
            // Each share has its own space, and the list of them none.
            switch path.split(separator: "/").first {
            case nil: throw PreviewSetup.error(.unsupported, "store.unsupported.missing_ability")
            case "home"?: return StorageUsage(used: 210_000_000_000, available: 290_000_000_000, total: 500_000_000_000)
            default:
                return StorageUsage(used: 5_200_000_000_000, available: 2_800_000_000_000, total: 8_000_000_000_000)
            }
        }

        func makeFolder(locationId: Int64, path: String) async throws {
            guard setup.read({ state in state.locations.contains { $0.id == locationId } }) else {
                throw PreviewSetup.error(.notFound, "location.not-found")
            }
        }

        func folders() async throws -> CoreConfig {
            let home = (setup.documents as NSString).deletingLastPathComponent
            return CoreConfig(
                documentsDir: setup.documents, supportDir: home + "/Library/Application Support",
                cachesDir: home + "/Library/Caches", tempDir: home + "/tmp")
        }

        // MARK: Settings

        func settings() async throws -> [SettingRecord] {
            setup.read { state in
                PreviewSetup.defaults.map { entry in
                    let value = state.settings[entry.key]
                    return SettingRecord(
                        key: entry.key, valueJson: value ?? entry.json, defaultJson: entry.json,
                        changed: value != nil)
                }
            }
        }

        func settingJSON(key: String) async throws -> String {
            if let value = setup.read({ $0.settings[key] }) { return value }
            if let standard = PreviewSetup.defaults.first(where: { $0.key == key }) { return standard.json }
            throw PreviewSetup.error(.notFound, "settings.key.unknown")
        }

        func setSetting(key: String, json: String) async throws {
            guard key.hasPrefix("app.") || PreviewSetup.defaults.contains(where: { $0.key == key }) else {
                throw PreviewSetup.error(.notFound, "settings.key.unknown")
            }
            guard (try? JSONSerialization.jsonObject(with: Data(json.utf8), options: .fragmentsAllowed)) != nil
            else { throw PreviewSetup.error(.unsupported, "settings.value.json") }
            setup.change { $0.settings[key] = json }
            send(.settingChanged(key: key))
        }

        func resetSetting(key: String) async throws {
            setup.change { $0.settings[key] = nil }
            send(.settingChanged(key: key))
        }

        // MARK: App lock

        func reportAppLock(locked: Bool) async throws {
            let lockedVaults = setup.change { state -> [Int64] in
                state.appLocked = locked
                guard locked else { return [] }
                var ids: [Int64] = []
                for index in state.vaults.indices where state.vaults[index].unlocked {
                    state.vaults[index].unlocked = false
                    ids.append(state.vaults[index].record.id)
                }
                return ids
            }
            send(.appLockChanged(locked: locked))
            for id in lockedVaults { send(.vaultLocked(vaultId: id, reason: .appLock)) }
        }

        // MARK: Diagnostics

        func databaseReport(fullCheck: Bool) async throws -> DatabaseReport {
            await setup.pause()
            return DatabaseReport(
                path: "/var/mobile/…/Application Support/ferry.sqlite", schemaVersion: 7,
                sqliteVersion: "3.50.2", journalMode: "wal", fileBytes: 1_650_688, walBytes: 82_432,
                reclaimableBytes: 12_288,
                tables: [
                    TableRows(name: "connection", rows: 3), TableRows(name: "listing_cache", rows: 4_211),
                    TableRows(name: "location", rows: 7), TableRows(name: "setting", rows: 4),
                    TableRows(name: "transfer", rows: 18), TableRows(name: "vault", rows: 2),
                ],
                problems: [], sound: true, fullCheck: fullCheck)
        }

        func startReport() async throws -> StartReport {
            StartReport(
                databaseCreated: false, schemaBefore: 7, schemaNow: 7, migrationBackups: [],
                interruptedRuns: 0, interruptedTransfers: 1, prunedRows: 36)
        }

        // MARK: Seams. In a preview they work, so the screens can be seen.

        func exportConfiguration(passphrase: String?) async throws -> URL {
            throw NotBuilt.error("configuration.export")
        }

        // MARK: What a test finds

        static let sampleShares = [
            ShareInfo(name: "home", comment: "Home folders"),
            ShareInfo(name: "media", comment: "Films and music"),
            ShareInfo(name: "backups", comment: ""),
            // Offered to everyone, and closed to this account.
            ShareInfo(name: lockedShare, comment: ""),
        ]
        static let lockedShare = "payroll"

        private static func check(_ draft: ConnectionDraft) throws {
            if draft.name.trimmingCharacters(in: .whitespaces).isEmpty {
                throw PreviewSetup.error(.unsupported, "connection.name.empty")
            }
            switch draft.settings {
            case .smb(let smb) where smb.host.isEmpty:
                throw PreviewSetup.error(.unsupported, "connection.smb.host.empty")
            case .s3(let s3) where s3.bucket.isEmpty:
                throw PreviewSetup.error(.unsupported, "connection.s3.bucket.empty")
            case .webDav(let dav) where dav.url.isEmpty:
                throw PreviewSetup.error(.unsupported, "connection.webdav.url.empty")
            case .ssh(let ssh) where ssh.host.isEmpty:
                throw PreviewSetup.error(.unsupported, "connection.ssh.host.empty")
            default:
                break
            }
        }

        /// The report the sample servers give: reachable unless the host is
        /// `PreviewSetup.offlineHost`, signed in unless the password is
        /// `PreviewSetup.refusedPassword`.
        static func examine(_ draft: ConnectionDraft) -> ConnectionReport {
            func line(_ label: String, _ value: String, _ ok: Bool = true) -> ReportLine {
                ReportLine(label: label, value: value, ok: ok)
            }
            func failed(_ target: String, _ lines: [ReportLine], _ error: FerryError, _ words: String)
                -> ConnectionReport
            {
                ConnectionReport(
                    ok: false, state: error.kind() == .auth ? .needsSignIn : .unreachable,
                    summary: "Could not use \(target): \(words).",
                    lines: lines + [line("Result", words, false)], shares: [], failure: error, millis: 412)
            }
            let refused = draft.secret == PreviewSetup.refusedPassword

            switch draft.settings {
            case .smb(let smb):
                let target = smb.host
                var lines = [line("Kind", "SMB")]
                if smb.host == PreviewSetup.offlineHost {
                    return failed(
                        target, lines,
                        PreviewSetup.error(.unreachable, "store.unreachable", message: "connection timed out"),
                        "the server did not answer")
                }
                lines.append(line("Address", "\(smb.host):\(smb.port), the home address"))
                if smb.signIn == .account, refused || (draft.secret ?? "").isEmpty {
                    return failed(
                        target, lines,
                        PreviewSetup.error(.auth, "store.auth", message: "STATUS_LOGON_FAILURE"),
                        "the server refused the name or the password")
                }
                let who = smb.signIn == .account ? (smb.user ?? "") : "guest"
                lines.append(line("Sign-in", "as \(who), signed and encrypted, SMB 3.1.1"))
                let listed = smb.host != PreviewSetup.unlistedHost
                let offered = listed ? sampleShares : []
                lines.append(
                    line(
                        "Shares",
                        listed ? "\(offered.count) offered" : "the server does not let this account list them"))
                func refusedShare(_ error: FerryError, _ words: String) -> ConnectionReport {
                    ConnectionReport(
                        ok: false, state: .unknown, summary: "Could not use \(target): \(words).",
                        lines: lines + [line("Result", words, false)], shares: offered, failure: error, millis: 266)
                }
                if smbMode(settings: smb) == .allShares {
                    guard listed else {
                        return refusedShare(
                            PreviewSetup.sharesNotListed, "the server does not list its shares for this account")
                    }
                    let open = offered.filter { $0.name != lockedShare }.count
                    lines.append(line("Listing", "\(open) shares this account can open"))
                    return ConnectionReport(
                        ok: true, state: .ok, summary: "Connected to \(target): \(open) shares.",
                        lines: lines, shares: offered, failure: nil, millis: 238)
                }
                if smb.share == lockedShare {
                    return refusedShare(
                        PreviewSetup.error(.permission, "store.permission", message: "STATUS_ACCESS_DENIED"),
                        "the server refused this account")
                }
                lines.append(line("Listing", "12 entries at the top"))
                return ConnectionReport(
                    ok: true, state: .ok, summary: "Connected to \(target): 12 entries at the top.",
                    lines: lines, shares: offered, failure: nil, millis: 301)

            case .s3(let s3):
                let target = s3.bucket
                let lines = [line("Kind", "S3"), line("Endpoint", s3.endpoint ?? "Amazon S3")]
                if (s3.endpoint ?? "").contains(PreviewSetup.offlineHost) {
                    return failed(
                        target, lines, PreviewSetup.error(.unreachable, "store.unreachable"),
                        "the server did not answer")
                }
                if refused || (draft.secret ?? "").isEmpty {
                    return failed(
                        target, lines,
                        PreviewSetup.error(.auth, "store.auth", message: "SignatureDoesNotMatch"),
                        "the service refused the key")
                }
                return ConnectionReport(
                    ok: true, state: .ok, summary: "Connected to \(target): 3 entries at the top.",
                    lines: lines + [line("Sign-in", "key accepted"), line("Listing", "3 entries at the top")],
                    shares: [], failure: nil, millis: 520)

            case .webDav(let dav):
                let target = URL(string: dav.url)?.host() ?? dav.url
                let lines = [line("Kind", "WebDAV")]
                if target == PreviewSetup.offlineHost {
                    return failed(
                        target, lines, PreviewSetup.error(.unreachable, "store.unreachable"),
                        "the server did not answer")
                }
                if target == PreviewSetup.selfSignedHost,
                    dav.pinnedCertificate?.lowercased() != PreviewSetup.selfSignedFingerprint
                {
                    return failed(
                        target, lines,
                        PreviewSetup.error(
                            .permission, "store.tls.untrusted",
                            message: "the server's certificate is not trusted (UnknownIssuer)"),
                        "the server's certificate is not trusted")
                }
                if dav.user != nil, refused {
                    return failed(
                        target, lines, PreviewSetup.error(.auth, "store.auth", message: "401 Unauthorized"),
                        "the server refused the name or the password")
                }
                return ConnectionReport(
                    ok: true, state: .ok, summary: "Connected to \(target): 8 entries at the top.",
                    lines: lines + [line("Sign-in", "Digest"), line("Listing", "8 entries at the top")],
                    shares: [], failure: nil, millis: 344)

            case .ssh(let ssh):
                let target = "\(ssh.user)@\(ssh.host)"
                let lines = [line("Kind", "SSH")]
                if ssh.host == PreviewSetup.offlineHost {
                    return failed(
                        target, lines, PreviewSetup.error(.unreachable, "store.unreachable"),
                        "the computer did not answer")
                }
                let key = ssh.host == PreviewTerminal.changedHost ? PreviewTerminal.newHostKey : PreviewTerminal.hostKey
                guard ssh.hostKey == key.key else {
                    let code = ssh.hostKey == nil ? SshCode.hostKeyUnknown : SshCode.hostKeyChanged
                    return failed(
                        target, lines, PreviewSetup.error(.auth, code), "the computer shows another key")
                }
                if refused || (draft.secret ?? "").isEmpty {
                    return failed(
                        target, lines, PreviewSetup.error(.auth, "store.auth", message: "no method was accepted"),
                        "the computer refused the name, the password or the key")
                }
                return ConnectionReport(
                    ok: true, state: .ok, summary: "Connected to \(target): 6 entries at the top.",
                    lines: lines + [
                        line("Host key", key.fingerprint), line("Sign-in", ssh.signIn == .key ? "key" : "password"),
                        line("Listing", "6 entries at the top"),
                    ],
                    shares: [], failure: nil, millis: 187)

            case .googleDrive:
                return ConnectionReport(
                    ok: true, state: .ok, summary: "Connected to Google Drive as \(PreviewSetup.googleLogin).",
                    lines: [line("Kind", "Google Drive"), line("Account", PreviewSetup.googleLogin)],
                    shares: [], failure: nil, millis: 402)
            }
        }
    }
#endif
