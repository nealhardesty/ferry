import FerryCore
import SwiftUI
import UIKit

/// Diagnostics › Background Runs (SPEC §15.1, §19.4): every time Ferry was
/// woken to sync, by whom, how long it had, what ran, what waited and why,
/// and what it then asked iOS for. This screen is how "a week of nightly
/// syncs with no manual run" is checked: one row a wake, newest first, in
/// a release build as much as a debug one.
struct BackgroundRunsView: View {
    @Environment(AppModel.self) private var model
    @State private var entries: [WakeEntry] = []
    @State private var pending: [TaskAsk] = []
    @State private var refreshStatus = UIApplication.shared.backgroundRefreshStatus
    @State private var isWaking = false
    @State private var asksClear = false

    private var runtime: AppRuntime { .shared }

    var body: some View {
        List {
            Section {
                LabeledContent("Background App Refresh") {
                    Text(BackgroundRunWords.refreshStatus(refreshStatus))
                }
                .accessibilityIdentifier("wakes.refresh-status")
                if refreshStatus != .available {
                    Text(
                        "With Background App Refresh off for Ferry, iOS never starts it in the background: nothing syncs while Ferry is closed except from a Shortcuts automation. Turn it on in Settings › General › Background App Refresh."
                    )
                    .font(.footnote).foregroundStyle(.secondary)
                    OpenSettingsButton(title: "Open Ferry’s Settings")
                }
                if pending.isEmpty {
                    LabeledContent("Asked of iOS") { Text("Nothing") }
                        .accessibilityIdentifier("wakes.pending.none")
                } else {
                    ForEach(pending, id: \.identifier) { ask in
                        LabeledContent {
                            Text(verbatim: BackgroundRunWords.ask(ask))
                        } label: {
                            Text(BackgroundRunWords.task(ask.identifier))
                        }
                        .accessibilityIdentifier("wakes.pending.\(ask.identifier)")
                    }
                }
            } header: {
                Text("Now")
            } footer: {
                Text(
                    "Ferry asks; iOS decides when, from how the phone is used. “Not before” is the earliest it may be, not when it will be."
                )
            }

            Section {
                if entries.isEmpty {
                    Text("No background sync has happened yet.")
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("wakes.empty")
                }
                ForEach(entries) { entry in
                    NavigationLink {
                        WakeDetailView(entry: entry)
                    } label: {
                        WakeRow(entry: entry)
                    }
                    .accessibilityIdentifier("wakes.entry")
                }
            } header: {
                Text("History")
            } footer: {
                if !entries.isEmpty {
                    Text(verbatim: BackgroundRunWords.summary(entries))
                        .accessibilityIdentifier("wakes.summary")
                }
            }

            Section {
                Button {
                    Task { await wake() }
                } label: {
                    if isWaking {
                        HStack {
                            ProgressView()
                            Text("Syncing everything due…")
                        }
                    } else {
                        Label("Test Background Sync", systemImage: "play.circle")
                    }
                }
                .disabled(isWaking)
                .accessibilityIdentifier("wakes.run")
                if !entries.isEmpty {
                    ShareLink(item: BackgroundRunWords.text(entries)) {
                        Label("Share This History as Text", systemImage: "square.and.arrow.up")
                    }
                    .accessibilityIdentifier("wakes.share")
                    Button("Clear History…", role: .destructive) { asksClear = true }
                        .accessibilityIdentifier("wakes.clear")
                }
            } footer: {
                Text(
                    "Test Background Sync does exactly what a background sync does: it runs every sync that is due and can run, then asks iOS for the next. The shared text names your syncs; it holds no path, address or file name."
                )
            }

            Section {
                HandbookLink(.background)
            }
        }
        .navigationTitle("Background Activity")
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .refreshable { await load() }
        .confirmationDialog("Clear the history of background runs?", isPresented: $asksClear, titleVisibility: .visible)
        {
            Button("Clear History", role: .destructive) {
                runtime.wakeLog.clear()
                entries = []
            }
        } message: {
            Text("Only this list is cleared. No sync, file or setting changes.")
        }
        .accessibilityIdentifier("wakes")
    }

    private func load() async {
        entries = runtime.wakeLog.entries().reversed()
        pending = await runtime.scheduler.system.pending()
        refreshStatus = UIApplication.shared.backgroundRefreshStatus
    }

    private func wake() async {
        isWaking = true
        defer { isWaking = false }
        if AppRuntime.isLive(model.core) {
            _ = await runtime.wakeNow(.diagnostics)
        }
        await load()
    }
}

private struct WakeRow: View {
    let entry: WakeEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Image(systemName: BackgroundRunWords.symbol(entry)).accessibilityHidden(true)
                Text(verbatim: SyncFormat.stamp(entry.startedMs)).font(.body.weight(.medium))
                Spacer()
                Text(BackgroundRunWords.source(entry.source)).font(.footnote).foregroundStyle(.secondary)
            }
            Text(verbatim: BackgroundRunWords.outcome(entry)).font(.subheadline)
            Text(verbatim: BackgroundRunWords.timing(entry)).font(.footnote).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct WakeDetailView: View {
    let entry: WakeEntry

    var body: some View {
        List {
            Section {
                LabeledContent("Started by") { Text(BackgroundRunWords.source(entry.source)) }
                LabeledContent("At") { Text(verbatim: SyncFormat.stamp(entry.startedMs)) }
                LabeledContent("Time it had") { Text(verbatim: BackgroundRunWords.allowance(entry)) }
                LabeledContent("Time it took") { Text(verbatim: BackgroundRunWords.seconds(entry.took)) }
                if entry.expired {
                    Label("iOS ended the time before the work was done", systemImage: "hourglass.bottomhalf.filled")
                }
                if let failure = entry.failure {
                    LabeledContent("Could not run") { Text(verbatim: failure).font(.footnote.monospaced()) }
                }
            }
            if let device = entry.device {
                Section("The device then") {
                    LabeledContent("Network") { Text(verbatim: BackgroundRunWords.network(device)) }
                    LabeledContent("Power") { Text(device.onPower ? "Charging" : "On battery") }
                    if device.lowPower { LabeledContent("Low Power Mode") { Text("On") } }
                    LabeledContent("Tailscale or a VPN") {
                        Text(device.tailscale == true ? "Connected" : "Not connected")
                    }
                }
            }
            Section("Ran") {
                if entry.ran.isEmpty { Text("Nothing").foregroundStyle(.secondary) }
                ForEach(entry.ran, id: \.syncId) { ran in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: ran.name)
                        Text(verbatim: BackgroundRunWords.ran(ran)).font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            Section("Waited") {
                if entry.waiting.isEmpty { Text("Nothing").foregroundStyle(.secondary) }
                ForEach(entry.waiting, id: \.syncId) { waiting in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: waiting.name)
                        Text(verbatim: BackgroundRunWords.waiting(waiting)).font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            Section {
                if entry.asked.isEmpty {
                    Text("Nothing: no sync has a schedule or an overdue run").foregroundStyle(.secondary)
                }
                ForEach(entry.asked, id: \.identifier) { asked in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(BackgroundRunWords.task(asked.identifier))
                        Text(verbatim: BackgroundRunWords.asked(asked)).font(.footnote).foregroundStyle(.secondary)
                    }
                }
            } header: {
                Text("Then asked iOS for")
            }
            if entry.notices + entry.handedOver + entry.filed > 0 {
                Section("Also") {
                    if entry.notices > 0 {
                        LabeledContent("Notifications posted") { Text(verbatim: "\(entry.notices)") }
                    }
                    if entry.handedOver > 0 {
                        LabeledContent("Background uploads") { Text(verbatim: "\(entry.handedOver)") }
                    }
                    if entry.filed > 0 { LabeledContent("Shared items filed") { Text(verbatim: "\(entry.filed)") } }
                }
            }
        }
        .navigationTitle("One Background Sync")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("wakes.detail")
    }
}

/// The history in words. Plain functions, tested without a screen.
enum BackgroundRunWords {
    static func source(_ source: WakeSource) -> LocalizedStringResource {
        switch source {
        case .refresh: "Background refresh"
        case .processing: "Background processing"
        case .shortcut: "Shortcuts"
        case .notification: "Sync Now on a notification"
        case .diagnostics: "Asked for here"
        }
    }

    static func task(_ identifier: String) -> LocalizedStringResource {
        switch identifier {
        case BackgroundTaskID.refresh: "Background refresh"
        case BackgroundTaskID.processing: "Background processing"
        default: "A task"
        }
    }

    static func refreshStatus(_ status: UIBackgroundRefreshStatus) -> LocalizedStringResource {
        switch status {
        case .available: "On"
        case .denied: "Off for Ferry"
        case .restricted: "Not allowed on this device"
        @unknown default: "Unknown"
        }
    }

    static func symbol(_ entry: WakeEntry) -> String {
        if entry.failure != nil { return "xmark.octagon" }
        if entry.ran.contains(where: { $0.result == "failed" }) { return "exclamationmark.triangle" }
        if entry.cutOff || entry.expired { return "hourglass.bottomhalf.filled" }
        if !entry.ran.isEmpty { return "checkmark.circle" }
        if !entry.waiting.isEmpty { return "hourglass" }
        return "moon.zzz"
    }

    /// "Ran 2 · 1 waited" in a line.
    static func outcome(_ entry: WakeEntry) -> String {
        if let failure = entry.failure { return String(localized: "Could not run: \(failure)") }
        if entry.wasIdle { return String(localized: "Nothing was due") }
        var parts: [String] = []
        if !entry.ran.isEmpty {
            let names = entry.ran.map(\.name).formatted(.list(type: .and))
            parts.append(String(localized: "Ran \(names)"))
        }
        if !entry.waiting.isEmpty {
            let first = entry.waiting[0]
            let reason = String(localized: SyncWaiting.words(first.reason))
            parts.append(
                entry.waiting.count == 1
                    ? String(localized: "“\(first.name)” waited: \(reason)")
                    : SyncFormat.inflected("^[\(entry.waiting.count) sync](inflect: true) waited"))
        }
        if entry.cutOff { parts.append(String(localized: "cut off for time")) }
        return parts.joined(separator: " · ")
    }

    static func timing(_ entry: WakeEntry) -> String {
        String(localized: "Took \(seconds(entry.took)) of \(allowance(entry))")
    }

    static func allowance(_ entry: WakeEntry) -> String {
        if let allowed = entry.allowedSecs { return seconds(allowed) }
        return entry.expired
            ? String(localized: "what iOS gave, which ran out") : String(localized: "what iOS gave, not all used")
    }

    static func seconds(_ seconds: Double) -> String {
        if seconds < 60 {
            return String(localized: "\(seconds.formatted(.number.precision(.fractionLength(0...1)))) s")
        }
        return SyncFormat.duration(.seconds(seconds))
    }

    static func network(_ device: WakeEntry.Device) -> String {
        switch device.network {
        case "wifi":
            device.wifiNamed
                ? String(localized: "Wi-Fi, name readable") : String(localized: "Wi-Fi, name not readable")
        case "cellular": String(localized: "Mobile data")
        case "wired": String(localized: "Wired")
        case "offline", "none": String(localized: "None")
        default: String(localized: "Unknown")
        }
    }

    static func ran(_ ran: WakeEntry.Ran) -> String {
        var parts: [String] = []
        switch ran.result {
        case "done": parts.append(String(localized: "Done"))
        case "done_with_issues": parts.append(String(localized: "Done, with problems"))
        case "waiting": parts.append(String(localized: SyncWaiting.words(ran.detail)))
        case "stopped_by_guard": parts.append(String(localized: "Needs approval"))
        case "failed": parts.append(String(localized: "Failed: \(ran.errorCode ?? "unknown")"))
        default: parts.append(String(localized: "Did not finish"))
        }
        if ran.files > 0 {
            parts.append(SyncFormat.inflected("^[\(ran.files) file](inflect: true), \(SyncFormat.bytes(ran.bytes))"))
        }
        if ran.conflicts > 0 { parts.append(SyncFormat.inflected("^[\(ran.conflicts) conflict](inflect: true)")) }
        if ran.cutOff { parts.append(String(localized: "cut off for time")) }
        return parts.joined(separator: " · ")
    }

    static func waiting(_ waiting: WakeEntry.Waiting) -> String {
        let words = String(localized: SyncWaiting.words(waiting.reason))
        guard let retry = waiting.retryAtMs else { return words }
        return String(localized: "\(words) · tries again \(SyncFormat.stamp(retry))")
    }

    static func ask(_ ask: TaskAsk) -> String {
        requirements(
            earliest: ask.earliest.map { Int64($0.timeIntervalSince1970 * 1000) }, power: ask.requiresPower,
            network: ask.requiresNetwork)
    }

    static func asked(_ asked: WakeEntry.Asked) -> String {
        if let error = asked.error { return String(localized: "iOS refused: \(error)") }
        return requirements(earliest: asked.earliestMs, power: asked.power, network: asked.network)
    }

    private static func requirements(earliest: Int64?, power: Bool, network: Bool) -> String {
        var parts = [
            earliest.map { String(localized: "Not before \(SyncFormat.stamp($0))") }
                ?? String(localized: "As soon as iOS allows")
        ]
        if power { parts.append(String(localized: "on power")) }
        if network { parts.append(String(localized: "with a network")) }
        return parts.joined(separator: ", ")
    }

    /// "12 wakes in the last 7 days: 9 ran a sync, 2 found nothing due, 1 waited."
    static func summary(_ entries: [WakeEntry], now: Date = Date()) -> String {
        let weekAgo = Int64((now.timeIntervalSince1970 - 7 * 86_400) * 1000)
        let week = entries.filter { $0.startedMs >= weekAgo && $0.source != .diagnostics }
        let ran = week.filter { !$0.ran.isEmpty }.count
        let idle = week.filter(\.wasIdle).count
        let rest = week.count - ran - idle
        return SyncFormat.inflected(
            "In the last 7 days iOS or Shortcuts started Ferry in the background ^[\(week.count) time](inflect: true): \(ran) ran a sync, \(idle) found nothing due, \(rest) could only wait."
        )
    }

    /// The whole history as text, newest first: for sending to whoever is
    /// helping, or for keeping. Names of syncs; no path, address or file.
    static func text(_ entries: [WakeEntry]) -> String {
        var lines = ["Ferry: background runs", summary(entries), ""]
        for entry in entries {
            lines.append(
                "\(SyncFormat.stamp(entry.startedMs))  \(String(localized: source(entry.source)))  \(timing(entry))")
            lines.append("  \(outcome(entry))")
            for ran in entry.ran { lines.append("  ran: \(ran.name): \(Self.ran(ran))") }
            for waiting in entry.waiting { lines.append("  waited: \(waiting.name): \(Self.waiting(waiting))") }
            for asked in entry.asked {
                lines.append("  asked: \(String(localized: task(asked.identifier))): \(Self.asked(asked))")
            }
        }
        return lines.joined(separator: "\n")
    }
}
