import FerryCore
import SwiftUI

/// Diagnostics' sections about the core's database and its last start
/// (SPEC §16.2, §24.3), the log's detail, and the two exports.
struct DatabaseSections: View {
    @Environment(SetupSession.self) private var setup
    @State private var report: DatabaseReport?
    @State private var start: StartReport?
    @State private var isChecking = false
    @State private var problem: Problem?
    @State private var exportProblem: Problem?

    var body: some View {
        Section {
            if let report {
                LabeledContent("Integrity") {
                    HStack(spacing: 6) {
                        Image(systemName: report.problems.isEmpty ? "checkmark.circle.fill" : "xmark.octagon.fill")
                            .accessibilityHidden(true)
                        Text(report.problems.isEmpty ? "Sound" : "Damaged")
                    }
                    .foregroundStyle(report.problems.isEmpty ? .green : .red)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("diagnostics.database.integrity")
                ForEach(report.problems, id: \.self) { line in
                    Text(verbatim: line)
                        .font(.footnote.monospaced())
                        .foregroundStyle(.secondary)
                }
                LabeledContent("Size") {
                    Text(Int64(clamping: report.fileBytes + report.walBytes), format: .byteCount(style: .file))
                }
                LabeledContent("Schema") { Text(verbatim: "\(report.schemaVersion)") }
                LabeledContent("SQLite") { Text(verbatim: "\(report.sqliteVersion), \(report.journalMode)") }
            }
            Button {
                Task { await check(full: true) }
            } label: {
                HStack {
                    Text("Check the Database")
                    if isChecking {
                        Spacer()
                        ProgressView()
                    }
                }
            }
            .disabled(isChecking)
            .accessibilityIdentifier("diagnostics.database.check")
            if let problem { ProblemRow(problem: problem) }
        } header: {
            Text("Database")
        } footer: {
            Text("Ferry's record of locations, settings and what has been transferred. Your files are not in it.")
        }

        if let start {
            Section("Last start") {
                LabeledContent("Database") {
                    if start.databaseCreated {
                        Text("Created")
                    } else if start.schemaBefore != start.schemaNow {
                        Text("Upgraded from \(start.schemaBefore) to \(start.schemaNow)")
                    } else {
                        Text("Opened")
                    }
                }
                if start.interruptedRuns + start.interruptedTransfers > 0 {
                    LabeledContent("Interrupted work found") {
                        Text(verbatim: "\(start.interruptedRuns + start.interruptedTransfers)")
                    }
                }
            }
        }

        Section {
            Picker("Log detail", selection: binding(setup.settings, .logDetail)) {
                Text("Normal").tag("normal")
                Text("Detailed").tag("detailed")
            }
            .accessibilityIdentifier("diagnostics.log-detail")
            Button("Export the Log…") {
                Task { await export { try await setup.core.exportLog() } }
            }
            .accessibilityIdentifier("diagnostics.export-log")
            Button("Export the Configuration…") {
                Task { await export { try await setup.core.exportConfiguration(passphrase: nil) } }
            }
            .accessibilityIdentifier("diagnostics.export-config")
            if let exportProblem {
                ProblemRow(problem: exportProblem, symbol: "clock.badge")
                    .accessibilityIdentifier("diagnostics.export.problem")
            }
        } header: {
            Text("Log and configuration")
        } footer: {
            Text("The log never holds a password, a key or what is in a file.")
        }
        .task { await check(full: false) }
    }

    private func check(full: Bool) async {
        isChecking = full
        defer { isChecking = false }
        do {
            report = try await setup.core.databaseReport(fullCheck: full)
            if start == nil { start = try? await setup.core.startReport() }
            problem = nil
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    private func export(_ make: () async throws -> URL) async {
        do {
            _ = try await make()
            exportProblem = nil
        } catch {
            let error = FerryError.from(error)
            exportProblem =
                error.isNotBuilt
                ? Problem("Exports arrive in a later build.", advice: "Nothing was written.", error: error)
                : Problem(error)
        }
    }
}
