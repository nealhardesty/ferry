import FerryCore
import SwiftUI

/// When a sync runs by itself, in words (SPEC §5.3, §5.4, §16.3): its
/// triggers, its conditions, whether it can run with Ferry closed and why
/// not when it cannot. On the sync's own screen, under its status.
struct SyncScheduleSection: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    let sync: SyncOverview

    var body: some View {
        let settings = sync.sync.settings
        let standing = syncs.standing(of: sync.sync.id)
        let kind = SyncBackgroundKind.of(sync, standing: standing)
        Section {
            ForEach(SyncScheduleWords.triggers(settings.triggers), id: \.self) { line in
                Label {
                    Text(verbatim: line.words)
                } icon: {
                    Image(systemName: line.symbol)
                }
            }
            if let conditions = SyncScheduleWords.conditions(settings.conditions) {
                Label {
                    Text(verbatim: conditions)
                } icon: {
                    Image(systemName: "checklist")
                }
                .accessibilityIdentifier("syncdetail.conditions")
            }
            if settings.triggers.contains(where: \.isUnattended) {
                HandbookLink(.background, title: "How background sync works")
            }
        } header: {
            Text("When it runs")
        } footer: {
            Text(SyncScheduleWords.footer(kind: kind, reason: standing?.foregroundReason, triggers: settings.triggers))
                .accessibilityIdentifier("syncdetail.when-footer")
        }
    }
}

/// A sync's triggers and conditions as sentences. Plain functions, so the
/// words are tested without a screen.
enum SyncScheduleWords {
    struct Line: Hashable, Sendable {
        var words: String
        var symbol: String
    }

    static func triggers(_ triggers: [SyncTrigger]) -> [Line] {
        var lines: [Line] = []
        for trigger in triggers {
            switch trigger {
            case .manual:
                continue
            case .onOpen:
                lines.append(Line(words: String(localized: "When Ferry opens"), symbol: "sunrise"))
            case .onChange(let delay):
                lines.append(
                    Line(
                        words: String(localized: "\(delay) seconds after a file changes, while Ferry is open"),
                        symbol: "pencil.and.outline"))
            case .every(let minutes):
                lines.append(Line(words: every(minutes), symbol: "clock.arrow.2.circlepath"))
            case .daily(let hour, let minute):
                lines.append(
                    Line(
                        words: String(localized: "Every day at \(time(hour: Int(hour), minute: Int(minute)))"),
                        symbol: "calendar.badge.clock"))
            case .cron(let expression):
                lines.append(
                    Line(
                        words: String(localized: "On a schedule set outside the app (\(expression))"),
                        symbol: "calendar"))
            case .automation:
                lines.append(
                    Line(
                        words: String(localized: "When Shortcuts runs “Sync Everything Due”"),
                        symbol: "square.stack.3d.up"))
            }
        }
        if lines.isEmpty {
            lines.append(Line(words: String(localized: "Only when you start it"), symbol: "hand.tap"))
        }
        return lines
    }

    static func every(_ minutes: UInt32) -> String {
        if minutes % 60 == 0 {
            let hours = minutes / 60
            return hours == 1
                ? String(localized: "Every hour") : SyncFormat.inflected("Every ^[\(hours) hour](inflect: true)")
        }
        return SyncFormat.inflected("Every ^[\(minutes) minute](inflect: true)")
    }

    static func time(hour: Int, minute: Int, calendar: Calendar = .current) -> String {
        let components = DateComponents(calendar: calendar, hour: hour, minute: minute)
        guard let date = calendar.date(from: components) else { return "\(hour):\(minute)" }
        var style = Date.FormatStyle(date: .omitted, time: .shortened)
        style.timeZone = calendar.timeZone
        return date.formatted(style)
    }

    /// "Only on Wi-Fi · only while charging". `nil` conditions are the
    /// default in Settings, and are said to be.
    static func conditions(_ conditions: SyncConditions?) -> String? {
        guard let conditions else { return String(localized: "The default conditions: only on Wi-Fi") }
        var parts: [String] = []
        if !conditions.wifiNames.isEmpty {
            let names = conditions.wifiNames.map { "“\($0)”" }.formatted(.list(type: .or))
            parts.append(String(localized: "Only on the Wi-Fi network \(names)"))
        } else if conditions.wifiOnly {
            parts.append(String(localized: "Only on Wi-Fi"))
        }
        if conditions.charging { parts.append(String(localized: "Only while charging")) }
        if conditions.tailscale { parts.append(String(localized: "Only with Tailscale connected")) }
        if conditions.notLowPower { parts.append(String(localized: "Not in Low Power Mode")) }
        if parts.isEmpty { return String(localized: "No conditions: on any network") }
        return parts.joined(separator: " · ")
    }

    static func footer(kind: SyncBackgroundKind, reason: String?, triggers: [SyncTrigger]) -> String {
        switch kind {
        case .background:
            return String(
                localized:
                    "Syncs in background. iOS decides when Ferry may work while it is closed, so a time is a request, not a promise. If a run is late, this screen says so and why."
            )
        case .whenOpen:
            if reason == "picked_folder" {
                return String(
                    localized:
                        "Syncs when open. One of its folders was chosen from another app or from iCloud Drive, and iOS gives Ferry no access to it while Ferry is closed. Its schedule runs while Ferry is open."
                )
            }
            return String(localized: "Syncs when open: each time Ferry comes to the front.")
        case .byHand:
            return String(localized: "Runs when you start it. Edit the sync to give it a schedule.")
        }
    }
}

/// What to say of a sync that is overdue (SPEC §5.7, §15.1): the truth
/// about whose doing it is.
enum SyncOverdue {
    static func advice(waitingFor: String?, standing: SyncStanding?) -> String {
        let since = standing?.owedSinceMs.map { SyncFormat.stamp($0) }
        let owed =
            since.map { String(localized: "A scheduled run has been overdue since \($0).") }
            ?? String(localized: "A scheduled run is overdue.")
        guard let waitingFor, !waitingFor.isEmpty else {
            return String(
                localized:
                    "\(owed) iOS has not given Ferry time to run it. Sync Now runs it; for a dependable nightly run, set up the Shortcuts automation described in Help."
            )
        }
        return "\(owed) \(String(localized: SyncWaiting.advice(waitingFor)))"
    }
}

/// "Tailscale is off", with the way to turn it on (SPEC §8.8). Ferry
/// declares no query for other apps' schemes, so it cannot know in advance
/// whether Tailscale is installed: it tries, and says so when nothing opened.
struct OpenTailscaleButton: View {
    @Environment(\.openURL) private var openURL
    @State private var notInstalled = false

    var body: some View {
        Button {
            openURL(TailscaleApp.url) { opened in notInstalled = !opened }
        } label: {
            Label("Open Tailscale", systemImage: "network")
        }
        .accessibilityIdentifier("tailscale.open")
        if notInstalled {
            Text("Tailscale did not open. If it is not installed, get it from the App Store, then connect it.")
                .font(.footnote).foregroundStyle(.secondary)
                .accessibilityIdentifier("tailscale.not-installed")
        }
    }
}

enum TailscaleApp {
    /// The Tailscale app's own link scheme.
    static let url = {
        var parts = URLComponents()
        parts.scheme = "tailscale"
        parts.host = ""
        return parts.url ?? URL(fileURLWithPath: "/")
    }()
}
