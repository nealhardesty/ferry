import FerryCore
import SwiftUI

/// The log, in Diagnostics (SPEC §14.6, §18): how much is kept, how much
/// detail, what it can contain at each level, said plainly, and its export.
struct LogSection: View {
    @Environment(AppModel.self) private var model
    @Environment(SetupSession.self) private var setup
    @State private var info: LogInfo?
    @State private var exported: ExportedLog?
    @State private var isExporting = false
    @State private var asksClear = false
    @State private var problem: Problem?

    struct ExportedLog: Identifiable, Equatable {
        let url: URL
        var id: URL { url }
    }

    var body: some View {
        let settings = setup.settings
        Section {
            Picker("Log Detail", selection: binding(settings, .logDetail)) {
                Text("Normal").tag("normal")
                Text("Detailed").tag("detailed")
            }
            .accessibilityIdentifier("diagnostics.log.detail")
            LabeledContent("Kept on this device") {
                if let info {
                    Text(verbatim: LogWords.size(files: info.files, bytes: info.bytes))
                        .accessibilityIdentifier("diagnostics.log.size")
                } else {
                    Text(verbatim: "–").accessibilityLabel(Text("Unknown"))
                }
            }
            Button {
                Task { await export() }
            } label: {
                if isExporting {
                    HStack {
                        ProgressView()
                        Text("Writing the log…")
                    }
                } else {
                    Label("Export Log…", systemImage: "square.and.arrow.up")
                }
            }
            .disabled(isExporting)
            .accessibilityIdentifier("diagnostics.log.export")
            if let exported {
                ShareLink(item: exported.url) {
                    Label("Share “\(exported.url.lastPathComponent)”", systemImage: "doc.text")
                }
                .accessibilityIdentifier("diagnostics.log.share")
            }
            Button("Clear the Log…", role: .destructive) { asksClear = true }
                .accessibilityIdentifier("diagnostics.log.clear")
            if let problem {
                ProblemRow(problem: problem).accessibilityIdentifier("diagnostics.log.problem")
            }
        } header: {
            Text("Log")
        } footer: {
            Text(LogWords.contains(detail: settings.value(.logDetail)))
                .accessibilityIdentifier("diagnostics.log.contains")
        }
        .task(id: settings.value(.logDetail)) { await load() }
        .confirmationDialog("Clear the log?", isPresented: $asksClear, titleVisibility: .visible) {
            Button("Clear the Log", role: .destructive) {
                Task {
                    try? await model.core.clearLog()
                    exported = nil
                    await load()
                }
            }
        } message: {
            Text("What Ferry has written about its own work is removed. No sync, file or setting changes.")
        }
    }

    private func load() async {
        info = try? await model.core.logInfo()
    }

    private func export() async {
        isExporting = true
        defer { isExporting = false }
        do {
            let folder = FileManager.default.temporaryDirectory.appending(
                path: "LogExport", directoryHint: .isDirectory)
            try? FileManager.default.removeItem(at: folder)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let file = folder.appending(path: LogWords.fileName(now: Date()))
            _ = try await model.core.exportLog(to: file.path(percentEncoded: false))
            exported = ExportedLog(url: file)
            problem = nil
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

enum LogWords {
    static func size(files: UInt32, bytes: UInt64) -> String {
        files == 0
            ? String(localized: "Nothing yet")
            : SyncFormat.inflected("^[\(files) file](inflect: true), \(SyncFormat.bytes(bytes))")
    }

    static func fileName(now: Date, calendar: Calendar = .current) -> String {
        let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: now)
        return String(
            format: "ferry-log-%04d%02d%02d-%02d%02d.txt", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0,
            parts.hour ?? 0, parts.minute ?? 0)
    }

    /// What the log can hold at each level (SPEC §14.6), said before it is
    /// shared and not after.
    static func contains(detail: String) -> LocalizedStringResource {
        detail == "detailed"
            ? "Detailed: what Ferry did and when, and also the names and paths of the files and folders it worked on, so that one file's story can be followed. It never holds a password, a key, a token, or what is inside a file. Read it before you share it, and set it back to Normal afterwards. The log is kept to 20 MB at most."
            : "Normal: what Ferry did and when, by number: which sync, which run, how many files, which error. No file name, path, server address, account name, password or key, and nothing from inside a file. The log is kept to 20 MB at most."
    }
}
