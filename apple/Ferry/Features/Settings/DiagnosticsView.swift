import FerryCore
import SwiftUI

/// Diagnostics (SPEC §16.2). Today: the self-test, which checks the core's
/// runtime, the app's folders and the services the app provides, and the
/// memory the app is using, the database, and a report to send when
/// something keeps going wrong (DiagnosticReport.swift); the history of
/// background wakes; and the log with its export.
struct DiagnosticsView: View {
    @Environment(AppModel.self) private var model
    @State private var test = SelfTestModel()

    var body: some View {
        Form {
            Section {
                ForEach(SelfTestCheck.all, id: \.self) { check in
                    SelfTestRow(check: check, state: test.state(of: check))
                }
            } header: {
                Text("Self-Test")
            } footer: {
                if let failure = test.failure {
                    VStack(alignment: .leading) {
                        Text(failure.headline)
                        Text(failure.advice)
                        ErrorDetails(error: failure)
                    }
                }
            }

            Section {
                if test.isRunning {
                    Button("Cancel", role: .cancel) { test.cancel() }
                        .accessibilityIdentifier("diagnostics.cancel")
                } else {
                    Button("Run Self-Test") { test.run(on: model.core) }
                        .accessibilityIdentifier("diagnostics.run")
                }
            }

            Section {
                LabeledContent("Core") {
                    switch model.coreState {
                    case .starting: Text("Starting")
                    case .running: Text("Running")
                    case .failed: Text("Not running")
                    }
                }
                LabeledContent("Memory in use") {
                    if let bytes = test.memory {
                        Text(Int64(clamping: bytes), format: .byteCount(style: .memory))
                            .accessibilityIdentifier("diagnostics.memory")
                    } else {
                        Text(verbatim: "–").accessibilityLabel(Text("Unknown"))
                    }
                }
                LabeledContent("Network") {
                    Text(model.environment?.network.title ?? NetworkKind.unknown.title)
                }
            } header: {
                Text("Now")
            }

            Section {
                NavigationLink(value: SettingsRoute.backgroundRuns) {
                    Label("Background Activity", systemImage: "moon.stars")
                }
                .accessibilityIdentifier("diagnostics.wakes")
            } footer: {
                Text("Each time iOS started Ferry to sync while closed: when, for how long, what ran and what waited.")
            }

            DatabaseSections()

            LogSection()

            Section {
                NavigationLink {
                    DiagnosticReportView(checks: test.reportLines)
                } label: {
                    Label("Diagnostic Report", systemImage: "doc.text.magnifyingglass")
                }
                .accessibilityIdentifier("diagnostics.report")
            } header: {
                Text("If something keeps going wrong")
            } footer: {
                Text(
                    "A page of text about this copy of Ferry and the state it is in, to read and then share with whoever is helping. It holds no names, paths, addresses or file contents."
                )
            }
        }
        .navigationTitle("Diagnostics")
        .navigationBarTitleDisplayMode(.inline)
        .task { test.refreshMemory(from: model.core) }
    }
}

/// One check and how it went. The state is told by a symbol and by words,
/// never by colour alone (SPEC §22.7).
private struct SelfTestRow: View {
    let check: SelfTestCheck
    let state: SelfTestModel.CheckState

    var body: some View {
        LabeledContent {
            switch state {
            case .waiting:
                Text("Not run").foregroundStyle(.secondary)
            case .running:
                ProgressView().accessibilityLabel(Text("Running"))
            case .passed(let note):
                VStack(alignment: .trailing) {
                    Verdict(text: "Passed", symbol: "checkmark.circle.fill", colour: .green)
                    if let note {
                        Text(verbatim: SelfTestNote.words(note)).font(.caption).foregroundStyle(.secondary)
                    }
                }
            case .failed:
                Verdict(text: "Failed", symbol: "xmark.octagon.fill", colour: .red)
            }
        } label: {
            Text(check.title)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("diagnostics.check.\(check.identifier)")
    }
}

/// A result as a symbol and a word. Not a `Label`: inside a list row a label
/// takes the row's own style, with a separator inset, and grows the row.
private struct Verdict: View {
    let text: LocalizedStringResource
    let symbol: String
    let colour: Color

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).accessibilityHidden(true)
            Text(text)
        }
        .foregroundStyle(colour)
    }
}

/// Runs a self-test and follows it through the core's events: the same
/// shape every long-running call has (a handle to cancel and wait on,
/// progress as events).
@MainActor
@Observable
final class SelfTestModel {
    enum CheckState: Equatable {
        case waiting
        case running
        case passed(note: String?)
        case failed
    }

    private(set) var steps: [SelfTestCheck: SelfTestStep] = [:]
    private(set) var isRunning = false
    private(set) var failure: FerryError?
    private(set) var memory: UInt64?
    private var run: (any SelfTestRunProtocol)?
    private var task: Task<Void, Never>?

    func state(of check: SelfTestCheck) -> CheckState {
        if let step = steps[check] {
            return step.failure == nil ? .passed(note: step.note) : .failed
        }
        guard isRunning else { return .waiting }
        // The checks run in order: the first one without a result is running.
        let next = SelfTestCheck.all.first { steps[$0] == nil }
        return next == check ? .running : .waiting
    }

    func refreshMemory(from core: any CoreClient) {
        memory = core.memoryFootprint()
    }

    func run(on core: any CoreClient) {
        guard !isRunning else { return }
        steps = [:]
        failure = nil
        isRunning = true
        task = Task {
            // Listen first, so no progress is missed.
            let events = core.events()
            do {
                // A short pause before each check, so the progress can be read.
                let run = try await core.startSelfTest(options: SelfTestOptions(pauseMs: 250))
                self.run = run
                let progress = Task {
                    for await event in events {
                        if case .selfTestProgress(let id, let step, _, _) = event, id == run.id() {
                            steps[step.check] = step
                        }
                    }
                }
                defer { progress.cancel() }
                let report = try await run.wait()
                for step in report.steps { steps[step.check] = step }
                failure = report.steps.compactMap(\.failure).first
            } catch FerryError.Cancelled {
                // The user cancelled: nothing to show (ARCHITECTURE §5.1).
            } catch let error as FerryError {
                failure = error
            } catch {
                failure = .unexpected(error)
            }
            run = nil
            isRunning = false
            refreshMemory(from: core)
        }
    }

    func cancel() {
        run?.cancel()
    }

    /// The checks that have run, as the diagnostic report says them: by
    /// their stable names, with the code of what failed.
    var reportLines: [DiagnosticReport.Check] {
        SelfTestCheck.all.compactMap { check in
            guard let step = steps[check] else { return nil }
            return DiagnosticReport.Check(
                name: check.identifier, outcome: step.failure.map { "FAILED (\($0.detail().code))" } ?? "passed")
        }
    }
}

extension SelfTestCheck {
    static let all: [SelfTestCheck] = [.runtime, .folders, .secrets, .platformStores]

    var title: LocalizedStringResource {
        switch self {
        case .runtime: "Core engine"
        case .folders: "Ferry's folders"
        case .secrets: "Keychain"
        case .platformStores: "iCloud Drive"
        }
    }

    var identifier: String {
        switch self {
        case .runtime: "runtime"
        case .folders: "folders"
        case .secrets: "secrets"
        case .platformStores: "platform-stores"
        }
    }
}

extension NetworkKind {
    var title: LocalizedStringResource {
        switch self {
        case .unknown: "Unknown"
        case .offline: "Offline"
        case .wifi: "Wi-Fi"
        case .cellular: "Mobile data"
        case .wired: "Wired"
        case .other: "Other"
        }
    }
}

#if DEBUG
    #Preview {
        SetupPreview { _ in NavigationStack { DiagnosticsView() }.environment(AppModel(core: PreviewCore())) }
    }
#endif

/// The core's note on a check, in the app's words. The core says
/// "none provided, iCloud: 1 folder(s) listed, 4 item(s)" of the services
/// the app gives it; a person reading Diagnostics is told what that means.
enum SelfTestNote {
    static func words(_ note: String) -> String {
        var parts: [String] = []
        for piece in note.split(separator: ",").map({ $0.trimmingCharacters(in: .whitespaces) }) {
            if piece == "none provided" {
                parts.append(String(localized: "No other service to check"))
            } else if piece.hasPrefix("iCloud:") {
                let rest = piece.dropFirst("iCloud:".count).trimmingCharacters(in: .whitespaces)
                parts.append(String(localized: "iCloud: \(plural(rest))"))
            } else if piece.hasSuffix("item(s)") || piece.hasSuffix("folder(s) listed") {
                parts.append(plural(piece))
            } else {
                parts.append(piece)
            }
        }
        return parts.joined(separator: ", ")
    }

    /// "1 folder(s) listed" → "1 folder listed"; "4 item(s)" → "4 items".
    private static func plural(_ text: String) -> String {
        let one = text.hasPrefix("1 ")
        return text.replacingOccurrences(of: "(s)", with: one ? "" : "s")
    }
}
