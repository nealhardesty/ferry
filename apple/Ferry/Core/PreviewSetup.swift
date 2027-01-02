#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// What a preview or a test starts with.
    enum PreviewScenario: String, Sendable {
        /// A few connections, locations and vaults, as a person who has used
        /// Ferry for a month would have.
        case populated
        /// Nothing at all: first launch, before Welcome.
        case fresh
        /// Welcome is done and "On My iPhone" exists; nothing else.
        case firstLocation
        /// As `populated`, with two servers of which the connection is to
        /// all shares (SPEC §8.11): one that lists them, and one that will
        /// not. A scenario of its own, so that no other test's list of
        /// places gains rows.
        case allShares
        /// As `populated`, with three repositories and a GitHub account.
        case git
        /// As `populated`, with a Google Drive, signed in.
        case drive
        /// As `populated`, with a computer over SSH, and one whose key has
        /// changed since it was accepted.
        case ssh
    }

    /// The setup half of `PreviewCore`: connections, locations, vaults and
    /// settings held in memory, behaving as the core's do in the ways the
    /// screens depend on. A wrong vault password is refused, a connection with
    /// locations cannot be removed, a location holding a vault cannot be removed.
    ///
    /// Nothing here is real and nothing is secret: the passwords are the sample
    /// ones named below, for previews and interface tests only.
    final class PreviewSetup: Sendable {
        /// The password of every sample vault.
        static let vaultPassword = "open sesame"
        /// A connection password that the sample servers refuse.
        static let refusedPassword = "wrong"
        /// A host name no sample server answers on.
        static let offlineHost = "offline.example"
        /// A server that does not list its shares for the account.
        static let unlistedHost = "workshop.local"
        static let sharesNotListed = error(
            .permission, ShareLevel.notListedCode, message: "STATUS_ACCESS_DENIED")
        /// A host whose certificate no authority signed (SPEC §8.7).
        static let selfSignedHost = "home.example"
        /// The address the sample Google account signs in with.
        static let googleLogin = "sam@example.com"
        /// What the sample browser comes back with when the user declines.
        static let declinedRedirect = "error=access_denied"
        /// What the address holds when the Drive box was left unticked.
        static let untickedRedirect = "scope=openid"
        static let selfSignedFingerprint =
            "5f2a9c04d1b87e63a0c4f19d27b6e8351c9a40fd6e2b7381d05c4a9fe1b3d726"

        /// A way a sample vault can be broken, to see each message (SPEC §10.3).
        enum VaultFault: Sendable {
            case corrupt
            case unsupported
            case unreachable
        }

        struct Vault: Sendable {
            var record: VaultRecord
            var password: String
            var unlocked: Bool
            var cipher: VaultCipher
            var fault: VaultFault?
        }

        struct State: Sendable {
            var nextId: Int64 = 100
            var connections: [ConnectionRecord] = []
            var secrets: [Int64: String] = [:]
            var locations: [LocationRecord] = []
            var vaults: [Vault] = []
            /// Locations whose root holds a vault that has not been added.
            var unclaimedVaults: [Int64: VaultDetection] = [:]
            var settings: [String: String] = [:]
            var appLocked = false
            var pin: String?
            var accounts: [AccountRecord] = []
            /// Sign-ins begun and not finished, by their ID.
            var signIns: [UInt64: DriveSignInDraft] = [:]
            var bookmarks: [Int64: Data] = [:]
        }

        let state: Mutex<State>
        /// How long a test or an unlock pretends to take.
        let delay: Duration
        let scenario: PreviewScenario
        /// The tmux sessions on `PreviewTerminal.tmuxHost`.
        let tmux = PreviewTmux()
        let documents = "/var/mobile/Containers/Data/Application/PREVIEW/Documents"

        /// The scenario a launch asks for with `-FerryPreviewScenario
        /// fresh|first-location|populated|all-shares|drive|ssh`, for the
        /// interface tests and the screenshots. Without it: populated.
        static var launchScenario: PreviewScenario {
            switch UserDefaults.standard.string(forKey: "FerryPreviewScenario") {
            case "fresh": .fresh
            case "first-location": .firstLocation
            case "all-shares": .allShares
            case "git": .git
            case "drive": .drive
            case "ssh": .ssh
            default: .populated
            }
        }

        init(scenario: PreviewScenario = PreviewSetup.launchScenario, delay: Duration = .milliseconds(350)) {
            self.delay = delay
            self.scenario = scenario
            var state = State()
            switch scenario {
            case .fresh:
                break
            case .firstLocation:
                state.locations = [
                    PreviewData.location(id: 1, name: PreviewData.deviceFolder, kind: .device, path: documents)
                ]
                state.settings["general.device_name"] = "\"My iPhone\""
            case .populated, .git:
                Self.populate(&state, documents: documents)
                // Another place on this device, to keep a repository in.
                if scenario == .git, LaunchArguments.bool("FerryPreviewExtras") {
                    state.locations.append(
                        PreviewData.location(id: 30, name: "Work", kind: .device, path: "/preview/Work"))
                }
            case .allShares:
                Self.populate(&state, documents: documents)
                Self.addServersWithAllShares(&state)
            case .drive:
                Self.populate(&state, documents: documents)
                Self.addDrive(&state)
            case .ssh:
                Self.populate(&state, documents: documents)
                Self.addComputers(&state)
            }
            self.state = Mutex(state)
        }

        func read<T: Sendable>(_ body: (State) throws -> T) rethrows -> T {
            try state.withLock { try body($0) }
        }

        func change<T: Sendable>(_ body: (inout State) throws -> T) rethrows -> T {
            try state.withLock { try body(&$0) }
        }

        func pause() async {
            if delay > .zero { try? await Task.sleep(for: delay) }
        }

        // MARK: Sample data

        private static func populate(_ state: inout State, documents: String) {
            let now = PreviewData.now
            state.connections = [
                connection(
                    id: 1, name: "Home NAS",
                    settings: .smb(
                        smb: SmbSettings(
                            host: "nas.local", awayHost: "nas.tail1a2b3.ts.net", port: 445, share: "home",
                            user: "sam", domain: nil, signIn: .account)),
                    state: .ok, lastSuccess: now - 90_000),
                connection(
                    id: 2, name: "Backblaze",
                    settings: .s3(
                        s3: S3Settings(
                            endpoint: "https://s3.eu-central-003.backblazeb2.com", region: "eu-central-003",
                            bucket: "ferry-archive", prefix: nil, accessKeyId: "0031a2b3c4d5e6f0000000001",
                            virtualHostStyle: false)),
                    state: .ok, lastSuccess: now - 3_600_000),
                connection(
                    id: 3, name: "Nextcloud",
                    settings: .webDav(
                        webdav: WebDavSettings(
                            url: "https://cloud.example/remote.php/dav/files/sam", user: "sam",
                            pinnedCertificate: nil)),
                    state: .unreachable, code: "store.unreachable", lastSuccess: now - 86_400_000),
            ]
            state.secrets = [1: "sample", 2: "sample", 3: "sample"]
            state.locations = [
                PreviewData.location(id: 1, name: PreviewData.deviceFolder, kind: .device, path: documents),
                PreviewData.location(id: 2, name: "NAS", kind: .remote, path: "files", connection: 1),
                PreviewData.location(id: 4, name: "Archive", kind: .remote, path: "", connection: 2),
                PreviewData.location(id: 5, name: "Nextcloud", kind: .remote, path: "", connection: 3),
                PreviewData.location(id: 6, name: "Scans", kind: .remote, path: "scans", connection: 1),
                PreviewData.location(id: 3, name: "Papers", kind: .vault, path: "", vault: 1),
                PreviewData.location(id: 7, name: "Travel", kind: .vault, path: "", vault: 2),
            ]
            state.vaults = [
                Vault(
                    record: VaultRecord(
                        id: 1, name: "Papers", storageLocationId: 2, locationId: 3, lockAfterSecs: nil,
                        keepPassword: false, unattended: false, createdMs: now, updatedMs: now),
                    password: vaultPassword, unlocked: false, cipher: .aesGcm, fault: nil),
                Vault(
                    record: VaultRecord(
                        id: 2, name: "Travel", storageLocationId: 4, locationId: 7, lockAfterSecs: 300,
                        keepPassword: true, unattended: false, createdMs: now, updatedMs: now),
                    password: vaultPassword, unlocked: true, cipher: .aesGcm, fault: nil),
            ]
            // A vault somebody made with Cryptomator on a Mac, waiting to be added.
            state.unclaimedVaults = [6: .cryptomator]
            state.settings["general.device_name"] = "\"My iPhone\""
        }

        private static func addServersWithAllShares(_ state: inout State) {
            func server(_ host: String) -> ConnectionSettings {
                .smb(
                    smb: SmbSettings(
                        host: host, awayHost: nil, port: 445, share: "", user: "sam", domain: nil, signIn: .account))
            }
            state.connections += [
                connection(
                    id: 4, name: "Office server", settings: server("office.local"), state: .ok,
                    lastSuccess: PreviewData.now - 60_000),
                connection(id: 5, name: "Workshop server", settings: server(unlistedHost)),
            ]
            state.secrets[4] = "sample"
            state.secrets[5] = "sample"
            state.locations += [
                PreviewData.location(id: 8, name: "Office", kind: .remote, path: "", connection: 4),
                PreviewData.location(id: 9, name: "Workshop", kind: .remote, path: "", connection: 5),
            ]
        }

        private static func addDrive(_ state: inout State) {
            state.accounts = [
                AccountRecord(
                    id: 20, kind: .google, displayName: googleLogin, login: googleLogin,
                    scopes: ["https://www.googleapis.com/auth/drive"], state: .ok, hasToken: true,
                    createdMs: PreviewData.now, updatedMs: PreviewData.now)
            ]
            state.connections.append(
                connection(
                    id: 6, name: "Google Drive", settings: .googleDrive(drive: DriveSettings(rootFolderId: nil)),
                    state: .ok, lastSuccess: PreviewData.now - 60_000, hasSecret: false, accountId: 20))
            state.locations.append(
                PreviewData.location(id: 10, name: "Google Drive", kind: .remote, path: "", connection: 6))
        }

        private static func addComputers(_ state: inout State) {
            func computer(_ host: String, files: SshFiles? = .sftp) -> ConnectionSettings {
                .ssh(
                    ssh: SshSettings(
                        host: host, user: "sam", signIn: .key, publicKey: PreviewTerminal.key.publicKey,
                        hostKey: PreviewTerminal.hostKey.key, terminal: .automatic, files: files))
            }
            state.connections += [
                connection(
                    id: 7, name: "Mac mini", settings: computer(PreviewTerminal.host), state: .ok,
                    lastSuccess: PreviewData.now - 60_000),
                connection(
                    id: 8, name: "Rebuilt", settings: computer(PreviewTerminal.changedHost), state: .needsSignIn,
                    code: SshCode.hostKeyChanged),
                connection(
                    id: 30, name: "Studio", settings: computer(PreviewTerminal.tmuxHost), state: .ok,
                    lastSuccess: PreviewData.now - 60_000),
                connection(
                    id: 32, name: "Old NAS", settings: computer(PreviewTerminal.otherWayHost), state: .ok,
                    lastSuccess: PreviewData.now - 86_400_000),
            ]
            state.secrets[7] = "sample"
            state.secrets[8] = "sample"
            state.secrets[30] = "sample"
            state.secrets[32] = "sample"
            state.locations += [
                PreviewData.location(id: 11, name: "Mac mini", kind: .remote, path: "", connection: 7),
                PreviewData.location(id: 12, name: "Rebuilt", kind: .remote, path: "", connection: 8),
                PreviewData.location(id: 31, name: "Studio", kind: .remote, path: "", connection: 30),
                PreviewData.location(id: 33, name: "Old NAS", kind: .remote, path: "", connection: 32),
            ]
        }

        static func connection(
            id: Int64, name: String, settings: ConnectionSettings, state: ConnectionState = .unknown,
            code: String? = nil, lastSuccess: Int64? = nil, hasSecret: Bool = true, accountId: Int64? = nil
        ) -> ConnectionRecord {
            ConnectionRecord(
                id: id, name: name, kind: settings.kind, settings: settings, hasSecret: hasSecret,
                accountId: accountId, state: state, stateCode: code, lastSuccessMs: lastSuccess,
                backendBuilt: true, createdMs: PreviewData.now,
                updatedMs: PreviewData.now)
        }

        static func error(_ kind: ErrorKind, _ code: String, path: String? = nil, message: String? = nil)
            -> FerryError
        {
            let detail = ErrorDetail(
                code: code, retryable: kind == .unreachable || kind == .locked, path: path, message: message)
            switch kind {
            case .auth: return .Auth(detail: detail)
            case .unreachable: return .Unreachable(detail: detail)
            case .notFound: return .NotFound(detail: detail)
            case .permission: return .Permission(detail: detail)
            case .conflict: return .Conflict(detail: detail)
            case .unsupported: return .Unsupported(detail: detail)
            case .corrupt: return .Corrupt(detail: detail)
            case .quota: return .Quota(detail: detail)
            case .locked: return .Locked(detail: detail)
            case .cancelled: return .Cancelled(detail: detail)
            case .internal: return .Internal(detail: detail)
            }
        }

        // MARK: Settings, as the core declares them (SPEC §18)

        /// Every declared key with its default, as JSON text.
        static let defaults: [(key: String, json: String)] = [
            ("accounts.google_client_id", "null"),
            ("appearance.accent_colour", "null"),
            ("appearance.default_view", "\"list\""),
            ("appearance.embellishments", "true"),
            ("appearance.folders_first", "true"),
            ("appearance.icon_size", "\"medium\""),
            ("appearance.show_hidden", "true"),
            ("appearance.theme", "\"system\""),
            ("automation.allow_other_apps", "false"),
            ("diagnostics.log_detail", "\"normal\""),
            ("general.device_name", "null"),
            ("git.author_email", "null"),
            ("git.author_name", "null"),
            ("git.commit_message", "\"Update from {device}: {count} files\""),
            ("notify.conflict", "true"),
            ("notify.locked_vault", "true"),
            ("notify.needs_approval", "true"),
            ("notify.run_failed", "true"),
            ("notify.run_finished", "false"),
            ("reading.continue", "true"),
            ("recents.enabled", "true"),
            ("recents.excluded_locations", "[]"),
            ("recents.files", "20"),
            ("recents.folders", "10"),
            ("security.app_lock", "false"),
            ("security.app_lock_after_secs", "0"),
            ("security.app_lock_fallback", "\"passcode\""),
            ("security.vault_lock_after_secs", "600"),
            ("sharing.http", "false"),
            ("sharing.https", "true"),
            ("sharing.idle_minutes", "60"),
            ("sharing.networks", "[\"local\",\"tailscale\"]"),
            ("sharing.port", "8443"),
            ("sharing.upload_max_bytes", "2147483648"),
            ("sync.conditions", "{\"wifi_only\":true}"),
            ("sync.conflict_rule", "\"keep_both\""),
            ("sync.exclude_from_backup", "true"),
            ("sync.guard_percent", "25"),
            ("sync.mobile_max_size", "null"),
            ("sync.mode", "\"two_way\""),
            ("sync.notify_overdue", "true"),
            ("sync.trash_days", "30"),
            ("sync.triggers", "[\"manual\",\"on_open\"]"),
            ("thumbnails.cache_bytes", "524288000"),
            ("thumbnails.remote", "\"wifi\""),
            ("transfers.ask_above_on_mobile", "104857600"),
            ("transfers.at_once_mobile", "2"),
            ("transfers.at_once_wifi", "4"),
            ("updates.check_github", "false"),
        ]
    }

    extension ConnectionSettings {
        /// The kind of connection these settings are for.
        var kind: ConnectionKind {
            switch self {
            case .smb: .smb
            case .s3: .s3
            case .webDav: .webDav
            case .googleDrive: .googleDrive
            case .ssh: .ssh
            }
        }
    }

    /// A connection test that has already made up its mind.
    final class PreviewConnectionTestRun: ConnectionTestRunProtocol {
        private let report: ConnectionReport
        private let delay: Duration
        private let cancelled = Mutex(false)

        init(report: ConnectionReport, delay: Duration) {
            self.report = report
            self.delay = delay
        }

        func cancel() { cancelled.withLock { $0 = true } }
        func id() -> UInt64 { 7 }
        func isCancelled() -> Bool { cancelled.withLock { $0 } }
        func isFinished() -> Bool { true }

        func wait() async throws -> ConnectionReport {
            if delay > .zero { try? await Task.sleep(for: delay) }
            if isCancelled() { throw PreviewSetup.error(.cancelled, "cancelled") }
            return report
        }
    }
#endif
