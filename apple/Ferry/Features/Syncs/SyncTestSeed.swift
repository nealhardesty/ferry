#if DEBUG
    import FerryCore
    import Foundation

    /// Real folders with real files for the interface tests of the sync
    /// screens over the real core. An interface test cannot write into the
    /// app's container, so a debug build does it for the test, at launch:
    ///
    ///     -FerrySyncSeed fresh   removes what an earlier test left, then makes
    ///                            Documents/ferry-ui-sync/{From,To} with fifteen files in
    ///                            From, and a location for each
    ///     -FerrySyncSeed stray   the same, and one file in To that From does not have: a
    ///                            mirror's first run leaves it as a conflict to settle
    ///     -FerrySyncSeed thin    deletes all but one of From's files (more than 25% and
    ///                            more than 10, SPEC §6.9), so the
    ///                            next run trips the mass-change guard
    ///
    ///     -FerrySyncSeed vault   a real vault that Ferry does not know of, in a folder inside
    ///                            a location: Documents/ferry-ui-vault/Holder/Sealed, made by
    ///                            the core, holding one folder, then locked and taken out of
    ///                            Ferry again. "UI Test Holder" is the location above it
    ///     -FerrySyncSeed books   a location "UI Test Books" with two PDFs, and nothing
    ///                            remembered of how or where any was read
    ///     -FerrySyncSeed backup  a sync "UI Test Kept" between a folder inside Ferry's own and
    ///                            the folder `ScriptedPicks` answers with, for a backup
    ///     -FerrySyncSeed wiped   no location and no sync: only the two folders, each with a
    ///                            file the other does not have, as on a new phone
    ///
    /// Nothing here is in a release build, and a person never sets it.
    @MainActor
    enum SyncTestSeed {
        static let from = "UI Test From"
        static let to = "UI Test To"
        static let syncPrefix = "UI Test"
        private static let folder = "ferry-ui-sync"
        private static var applied = false

        static let vaultHolder = "UI Test Holder"
        static let vaultPassword = "made for a test, 27"

        /// A vault on disk that is not in Ferry: made through the core,
        /// which leaves the encrypted files where they are when the vault
        /// is removed from Ferry (SPEC §10).
        private static func seedVault(core: any CoreClient, documents: URL) async throws {
            let root = documents.appendingPathComponent("ferry-ui-vault")
            for vault in try await core.vaults() where vault.vault.name.hasPrefix("Sealed") {
                try? await core.removeVault(id: vault.vault.id)
            }
            for location in try await core.locations()
            where location.path.contains("/ferry-ui-vault/") && location.kind != .vault {
                try? await core.removeLocation(id: location.id)
            }
            try? FileManager.default.removeItem(at: root)
            let sealed = root.appendingPathComponent("Holder/Sealed")
            try FileManager.default.createDirectory(at: sealed, withIntermediateDirectories: true)
            let storage = try await core.addLocation(
                draft: LocationDraft(
                    name: "UI Test Sealed Storage", connectionId: nil, path: sealed.path, bookmark: nil,
                    createFolder: true, probe: true))
            let made = try await core.createVault(
                request: VaultCreateRequest(
                    locationId: storage.id, name: "Sealed", password: vaultPassword, cipher: .aesGcm,
                    keepPassword: false, unattended: false, lockAfterSecs: nil))
            if let inside = made.vault.locationId {
                _ = try await core.createFolder(locationId: inside, path: "Secret plans")
            }
            _ = try await core.lockVault(id: made.vault.id)
            try await core.removeVault(id: made.vault.id)
            try await core.removeLocation(id: storage.id)
            _ = try await core.addLocation(
                draft: LocationDraft(
                    name: vaultHolder, connectionId: nil, path: root.appendingPathComponent("Holder").path,
                    bookmark: nil, createFolder: true, probe: true))
        }

        static let books = "UI Test Books"

        /// Removing the location forgets what was read in it.
        private static func seedBooks(core: any CoreClient, documents: URL) async throws {
            let root = documents.appendingPathComponent("ferry-ui-books")
            for location in try await core.locations() where location.path.contains("/ferry-ui-books") {
                try await core.removeLocation(id: location.id)
            }
            try? await core.resetSetting(key: "reading.layout")
            for key in ReadingOptions.keys { try? await core.resetSetting(key: key) }
            try? FileManager.default.removeItem(at: root)
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            for name in ["One", "Other"] {
                try PreviewPDF.book(pages: 40).write(to: root.appendingPathComponent("\(name).pdf"))
            }
            _ = try await core.addLocation(
                draft: LocationDraft(
                    name: books, connectionId: nil, path: root.path, bookmark: nil, createFolder: true, probe: true))
        }

        static let kept = "UI Test Kept"

        /// What a phone has before it is backed up, and what the next one
        /// finds: two folders whose files differ.
        private static func seedBackup(core: any CoreClient, documents: URL, wiped: Bool) async throws {
            let files = FileManager.default
            let root = documents.appendingPathComponent("ferry-ui-backup")
            let picked = ScriptedPicks.picked
            for folder in [root, picked] + (wiped ? [] : [ScriptedPicks.backups]) { try? files.removeItem(at: folder) }
            for (folder, name) in [(root, "Only in Ferry"), (picked, "Only in Picked")] {
                try files.createDirectory(at: folder, withIntermediateDirectories: true)
                for name in ["Both", name] {
                    try Data("\(name), written for a test.\n".utf8).write(
                        to: folder.appendingPathComponent("\(name).txt"))
                }
            }
            try files.createDirectory(at: ScriptedPicks.backups, withIntermediateDirectories: true)
            guard !wiped else { return }
            let hub = try await core.addLocation(
                draft: LocationDraft(
                    name: from, connectionId: nil, path: root.path, bookmark: nil, createFolder: true, probe: true))
            let target = try await core.addLocation(
                draft: LocationDraft(
                    name: to, connectionId: nil, path: picked.path, bookmark: Data(picked.path.utf8),
                    createFolder: false, probe: true))
            _ = try await core.addSync(
                draft: newSyncDraft(
                    name: kept, hubLocationId: hub.id, targetLocationIds: [target.id], mode: .twoWay))
        }

        static func apply(core: any CoreClient) async {
            guard !applied, let step = UserDefaults.standard.string(forKey: "FerrySyncSeed") else { return }
            applied = true
            do {
                let documents = URL(fileURLWithPath: try await core.folders().documentsDir)
                let root = documents.appendingPathComponent(folder)
                let files = FileManager.default
                switch step {
                case "fresh", "stray":
                    // Everything an earlier test left on these folders,
                    // whatever it was called: a sync made by one tap is
                    // named after its folder, and a location a sync still
                    // uses cannot be removed.
                    let old = try await core.locations().filter {
                        [from, to].contains($0.name) || $0.path.contains("/\(folder)/")
                            || $0.path.hasSuffix("/\(folder)")
                    }
                    let ids = Set(old.map(\.id))
                    for sync in try await core.syncs()
                    where sync.sync.settings.name.hasPrefix(syncPrefix)
                        || ids.contains(sync.sync.settings.hubLocationId)
                        || sync.targets.contains(where: { ids.contains($0.locationId) })
                    {
                        try? await core.removeSync(id: sync.sync.id, emptyTrash: true)
                    }
                    for location in old where !location.hidden {
                        try? await core.removeLocation(id: location.id)
                    }
                    try? files.removeItem(at: root)
                    try files.createDirectory(
                        at: root.appendingPathComponent("From/Letters"), withIntermediateDirectories: true)
                    for index in 1...14 {
                        try Data("Letter \(index), written for a test.\n".utf8)
                            .write(to: root.appendingPathComponent("From/Letters/Letter \(index).txt"))
                    }
                    try Data("What this folder is for.\n".utf8).write(
                        to: root.appendingPathComponent("From/Readme.txt"))
                    for name in ["From", "To"] {
                        _ = try await core.addLocation(
                            draft: LocationDraft(
                                name: name == "From" ? from : to, connectionId: nil,
                                path: root.appendingPathComponent(name).path, bookmark: nil, createFolder: true,
                                probe: true))
                    }
                    if step == "stray" {
                        try Data("Left behind in the second folder.\n".utf8).write(
                            to: root.appendingPathComponent("To/Stray note.txt"))
                    }
                case "vault":
                    try await seedVault(core: core, documents: documents)
                case "backup", "wiped":
                    try await seedBackup(core: core, documents: documents, wiped: step == "wiped")
                case "books":
                    try await seedBooks(core: core, documents: documents)
                case "thin":
                    for index in 1...14 {
                        try? files.removeItem(at: root.appendingPathComponent("From/Letters/Letter \(index).txt"))
                    }
                default:
                    break
                }
                LaunchArguments.leaveSeedReceipt(made: true)
            } catch {
                LaunchArguments.leaveSeedReceipt(made: false)
                print("ferry: the sync test seed failed: \(error)")
            }
        }
    }
#endif
