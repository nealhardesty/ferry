import FerryCore
import SwiftUI
import UIKit

/// The report a person can send when something keeps going wrong
/// (SPEC §16.2, §22.4): what this copy of Ferry is, what it runs on, and
/// the state it is in, as plain text they can read before it goes anywhere.
///
/// **It names nothing of theirs.** No location, connection, vault or sync
/// is in it by name; no path, no address, no user name, no file. Only how
/// many of each there are, of which kind and in which state, and the
/// stable codes of what failed. The core keeps no log yet (ROADMAP §2), so
/// this is what there is to send, and the app says so.
///
/// In English, whatever the app's language: it is read by whoever is
/// asked for help.
struct DiagnosticReport: Sendable, Equatable {
    struct Check: Sendable, Equatable {
        var name: String
        var outcome: String
    }

    var version = ""
    var build: String?
    var commit: String?
    var device = ""
    var system = ""
    var language = ""
    var coreState = ""
    var memory: UInt64?
    var network = ""
    var iCloud = ""
    var database: [String] = []
    var start: [String] = []
    var checks: [Check] = []
    var locations: [String] = []
    /// What the system said about the folders picked last.
    var picked: [String] = []
    var connections: [String] = []
    var vaults: [String] = []
    var syncs: [String] = []
    /// What could not be read while gathering, by code.
    var gaps: [String] = []
    var written = Date.now

    /// The report as it is shown and sent.
    var text: String {
        var lines: [String] = ["Ferry diagnostic report", ""]
        func section(_ title: String, _ rows: [String], none: String = "none") {
            lines.append(title)
            lines += rows.isEmpty ? ["  \(none)"] : rows.map { "  " + $0 }
            lines.append("")
        }
        section(
            "App",
            [
                "version: \(version)" + (build.map { " (\($0))" } ?? ""),
                "commit: \(commit ?? "unknown")",
                "written: \(written.formatted(.iso8601))",
            ])
        section("Device", ["model: \(device)", "system: \(system)", "language: \(language)"])
        section(
            "Now",
            [
                "core: \(coreState)",
                "memory in use: \(memory.map { "\($0 / 1_048_576) MB" } ?? "unknown")",
                "network: \(network)",
                "iCloud: \(iCloud)",
            ])
        section("Database", database, none: "not read")
        section("Last start", start, none: "not read")
        section("Self-test", checks.map { "\($0.name): \($0.outcome)" }, none: "not run in this session")
        section("Locations (\(locations.count))", locations)
        if !picked.isEmpty { section("Folders picked last", picked) }
        section("Connections (\(connections.count))", connections)
        section("Vaults (\(vaults.count))", vaults)
        section("Syncs (\(syncs.count))", syncs)
        if !gaps.isEmpty { section("Could not be read", gaps) }
        lines.append("No names, paths, addresses or file contents are in this report.")
        return lines.joined(separator: "\n") + "\n"
    }

    /// The report as a file to hand to the share sheet.
    func file() throws -> URL {
        let stamp = written.formatted(.iso8601.year().month().day().dateSeparator(.dash))
        let folder = FileManager.default.temporaryDirectory.appending(path: "reports", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appending(path: "Ferry-report-\(stamp).txt")
        try Data(text.utf8).write(to: url, options: .atomic)
        return url
    }
}

extension DiagnosticReport {
    /// Gathers the report from the core. Whatever cannot be read is named
    /// by its code and the rest is still written: the report matters most
    /// when something is broken.
    @MainActor
    static func gather(
        core: any CoreClient, coreState: CoreState, network: String, iCloudSignedIn: Bool,
        checks: [Check] = []
    ) async -> DiagnosticReport {
        var report = DiagnosticReport()
        report.version = core.build.version
        report.build = core.build.build
        report.commit = core.build.commit
        report.device = Self.model()
        report.system = "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion)"
        report.language = Locale.preferredLanguages.first ?? "unknown"
        report.coreState =
            switch coreState {
            case .starting: "starting"
            case .running: "running"
            case .failed(let error): "not running (\(error.detail().code))"
            }
        report.memory = core.memoryFootprint()
        report.network = network
        report.iCloud = iCloudSignedIn ? "signed in" : "not signed in"
        report.checks = checks

        func read<T>(_ what: String, _ ask: () async throws -> T) async -> T? {
            do {
                return try await ask()
            } catch {
                report.gaps.append("\(what): \(FerryError.from(error).detail().code)")
                return nil
            }
        }
        if let database = await read("database", { try await core.databaseReport(fullCheck: false) }) {
            report.database = Self.lines(database)
        }
        if let start = await read("last start", { try await core.startReport() }) {
            report.start = Self.lines(start)
        }
        let vaults = await read("vaults", { try await core.vaults() }) ?? []
        if let locations = await read("locations", { try await core.locations() }) {
            // Where each device folder is, by its shape and never by a
            // name: this is what tells Ferry's own folder from another.
            let folders = await read("folders", { try await core.folders() })
            report.locations = locations.map { location in
                guard location.kind == .device else { return Self.line(location) }
                let place = DiskPlace.describe(
                    path: location.path, documents: folders?.documentsDir, support: folders?.supportDir)
                // What the system answers when asked for a picked folder's
                // name, by kind and without the name (SPEC §8.1).
                let facts = location.hasBookmark ? FolderFacts.opened(at: location.path).map { "; " + $0 } : nil
                return Self.line(location) + ", " + place + ", " + DiskPlace.state(path: location.path) + (facts ?? "")
            }
            if let documents = folders?.documentsDir {
                let count = (try? FileManager.default.contentsOfDirectory(atPath: documents).count) ?? 0
                report.start.append("Ferry's folder on this device holds \(count) at its top")
            }
        }
        if let connections = await read("connections", { try await core.connections() }) {
            report.connections = connections.map { Self.line($0) }
        }
        report.picked = FolderFacts.picked()
        report.vaults = vaults.map { Self.line($0) }
        if let syncs = await read("syncs", { try await core.syncs() }) {
            report.syncs = syncs.map { Self.line($0) }
        }
        return report
    }

    static func lines(_ database: DatabaseReport) -> [String] {
        [
            "integrity: \(database.sound ? "sound" : "DAMAGED (\(database.problems.count) problems)")",
            "schema: \(database.schemaVersion)",
            "sqlite: \(database.sqliteVersion), \(database.journalMode)",
            "size: \((database.fileBytes + database.walBytes) / 1024) KB",
            "rows: " + database.tables.map { "\($0.name) \($0.rows)" }.joined(separator: ", "),
        ]
    }

    static func lines(_ start: StartReport) -> [String] {
        var lines = [
            start.databaseCreated
                ? "database: created"
                : start.schemaBefore != start.schemaNow
                    ? "database: upgraded from \(start.schemaBefore) to \(start.schemaNow)" : "database: opened"
        ]
        lines.append("interrupted runs: \(start.interruptedRuns), transfers: \(start.interruptedTransfers)")
        lines.append("migration backups: \(start.migrationBackups.count), rows pruned: \(start.prunedRows)")
        return lines
    }

    /// One location: its kind and what it is used as. Never its name or
    /// where it is.
    static func line(_ location: LocationRecord) -> String {
        var parts = ["#\(location.id)", "\(location.kind)"]
        if location.isInICloud { parts.append("in iCloud Drive") }
        if location.connectionId != nil { parts.append("through a connection") }
        if location.hasBookmark { parts.append("folder from Files") }
        if location.vaultId != nil { parts.append("inside of a vault") }
        if location.hidden { parts.append("kept out of the list") }
        if location.abilities == nil { parts.append("not yet probed") }
        return parts.joined(separator: ", ")
    }

    static func line(_ connection: ConnectionRecord) -> String {
        var parts = ["#\(connection.id)", "\(connection.kind)", "\(connection.state)"]
        if let code = connection.stateCode { parts.append(code) }
        if !connection.backendBuilt { parts.append("kind not in this build") }
        return parts.joined(separator: ", ")
    }

    static func line(_ vault: VaultStatus) -> String {
        var parts = ["#\(vault.vault.id)", vault.unlocked ? "unlocked" : "locked"]
        if vault.skippingUnreadable { parts.append("skipping damaged files") }
        if let cipher = vault.cipher { parts.append("\(cipher)") }
        if vault.vault.keepPassword { parts.append("password kept") }
        return parts.joined(separator: ", ")
    }

    static func line(_ sync: SyncOverview) -> String {
        var parts = [
            "#\(sync.sync.id)", "\(sync.sync.settings.mode)", sync.sync.settings.enabled ? "on" : "off",
            "\(sync.targets.count) other folder(s)",
        ]
        if sync.running { parts.append("running") }
        if let last = sync.lastRun {
            parts.append("last run: " + (last.result.map { "\($0)" } ?? "unfinished"))
            if let code = last.errorCode { parts.append(code) }
        } else {
            parts.append("never run")
        }
        if sync.openConflicts > 0 { parts.append("\(sync.openConflicts) open conflict(s)") }
        if sync.issues > 0 { parts.append("\(sync.issues) issue(s)") }
        if sync.skippingUnreadable { parts.append("a vault is skipping damaged files") }
        return parts.joined(separator: ", ")
    }

    /// The hardware's identifier ("iPhone17,1"): which model, not whose.
    @MainActor
    static func model() -> String {
        var info = utsname()
        uname(&info)
        let machine = withUnsafeBytes(of: &info.machine) { raw in
            String(decoding: raw.prefix { $0 != 0 }, as: UTF8.self)
        }
        return machine.isEmpty ? UIDevice.current.model : machine
    }
}

/// The report, shown in full before it is sent anywhere.
struct DiagnosticReportView: View {
    @Environment(AppModel.self) private var model
    let checks: [DiagnosticReport.Check]

    @State private var report: DiagnosticReport?
    @State private var file: URL?

    var body: some View {
        ScrollView {
            if let report {
                Text(verbatim: report.text)
                    .font(.footnote.monospaced())
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
                    .accessibilityIdentifier("diagnostics.report.text")
            } else {
                ProgressView().padding(40)
            }
        }
        .safeAreaInset(edge: .bottom) {
            Text("This is everything that is sent. It holds no names, paths, addresses or file contents.")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .padding(.horizontal)
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity)
                .background(.bar)
        }
        .navigationTitle("Diagnostic Report")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                if let file {
                    ShareLink(item: file) {
                        Label("Share", systemImage: "square.and.arrow.up")
                    }
                    .accessibilityIdentifier("diagnostics.report.share")
                }
            }
        }
        .task {
            let made = await DiagnosticReport.gather(
                core: model.core, coreState: model.coreState,
                network: "\(model.environment?.network ?? .unknown)", iCloudSignedIn: ICloud.account.isSignedIn(),
                checks: checks)
            report = made
            file = try? made.file()
        }
    }
}
