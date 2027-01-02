import FerryCore
import SwiftUI

/// One sync in the list: its name, the two places it joins, its state in
/// words, live progress while it runs, and the one button that fits the
/// state (Run, Cancel, Review, Unlock).
struct SyncRow: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(\.dynamicTypeSize) private var typeSize
    let sync: SyncOverview

    var body: some View {
        let status = syncs.status(of: sync)
        let stacked = typeSize.isAccessibilitySize
        VStack(alignment: .leading, spacing: 8) {
            // The button shares a line with the name only: the sides and the
            // state below have the row's whole width, and do not wrap in a
            // narrow column beside it.
            HStack(alignment: .center, spacing: 12) {
                Text(verbatim: sync.sync.settings.name)
                    .font(.headline)
                Spacer(minLength: 0)
                if !stacked { SyncRowButton(sync: sync, status: status) }
            }
            VStack(alignment: .leading, spacing: 4) {
                SyncSidesLine(sync: sync)
                SyncStatusLine(sync: sync, status: status)
            }
            if let live = syncs.live[sync.sync.id] {
                LiveProgress(run: live, names: syncs.names(sync), compact: true)
            }
            HStack(spacing: 8) {
                SyncTriggerLabel(sync: sync)
                SyncNextRunLabel(sync: sync)
                if sync.openConflicts > 0 {
                    Chip(text: "^[\(sync.openConflicts) conflict](inflect: true)", symbol: "arrow.triangle.branch")
                }
                if sync.issues > 0 {
                    Chip(text: "^[\(sync.issues) problem](inflect: true)", symbol: "exclamationmark.circle")
                }
            }
            if stacked { SyncRowButton(sync: sync, status: status) }
        }
        .padding(.vertical, 4)
        // One that waits for its folder has something to press: not dimmed.
        .opacity(status == .off && syncs.unpickedFolder(of: sync) == nil ? 0.6 : 1)
    }
}

/// "On My iPhone ⇄ Nextcloud", spoken as what the mode does.
struct SyncSidesLine: View {
    @Environment(SyncsSession.self) private var syncs
    let sync: SyncOverview

    var body: some View {
        let names = syncs.names(sync)
        Text("\(names.hub) \(Image(systemName: sync.sync.settings.mode.symbol)) \(names.target)")
            .font(.subheadline)
            .foregroundStyle(.secondary)
            .accessibilityLabel(Text(Self.spoken(sync.sync.settings.mode, names)))
    }

    static func spoken(_ mode: SyncMode, _ names: SideNames) -> String {
        switch mode {
        case .twoWay: String(localized: "Two-way between \(names.hub) and \(names.target)")
        case .mirror: String(localized: "Mirror of \(names.hub) in \(names.target)")
        case .addOnly: String(localized: "Adds from \(names.hub) to \(names.target)")
        }
    }
}

extension SyncStatusLine {
    /// "Waiting for the server to answer · tries again at 14:05".
    static func retrying(_ title: String, _ standing: SyncStanding?, now: Date = Date()) -> String {
        guard let retry = standing?.retryAtMs else { return title }
        let when = SyncFormat.date(retry)
        guard when > now else { return title }
        return String(localized: "\(title) · tries again at \(when.formatted(date: .omitted, time: .shortened))")
    }
}

/// The state in a symbol and words, with when it last ran.
struct SyncStatusLine: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let sync: SyncOverview
    let status: SyncStatus

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Image(systemName: status.symbol)
                .foregroundStyle(status.tint)
                .symbolEffect(.rotate, options: .repeat(.continuous), isActive: status == .syncing && !reduceMotion)
                .accessibilityHidden(true)
            Text(verbatim: words)
                .foregroundStyle(.primary)
        }
        .font(.subheadline)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("syncs.status.\(sync.sync.settings.name)")
    }

    private var words: String {
        let title = String(localized: status.title)
        switch status {
        case .off:
            guard let folder = syncs.unpickedFolder(of: sync) else { return title }
            return String(localized: "Off · “\(folder.name)” was not chosen on this device yet")
        case .upToDate, .issues, .cancelled, .failed:
            guard let ended = sync.lastRun?.endedMs else { return title }
            return String(localized: "\(title) · \(SyncFormat.ago(ended))")
        case .notRunYet:
            return String(localized: "Not run yet")
        case .waiting(let detail):
            if SyncWaiting.code(in: detail) == "locked" || detail == nil, let vault = syncs.lockedVault(of: sync) {
                return String(localized: "Waiting for “\(vault.vault.name)” to be unlocked")
            }
            return Self.retrying(title, syncs.standing(of: sync.sync.id))
        case .overdue(let detail):
            // Overdue is a fact about the schedule; the reason, when one is
            // known, is said beside it (SPEC §5.7).
            guard let detail else { return String(localized: "Overdue: iOS has not given Ferry time") }
            return String(localized: "Overdue · \(String(localized: SyncWaiting.words(detail)))")
        case .due:
            return String(localized: "Due: runs at the next chance")
        case .needsApproval:
            // Said plainly: a run that waits has changed nothing, and a
            // first run that waits has copied nothing at all.
            return sync.targets.contains(where: \.firstRun)
                ? String(localized: "Needs approval: nothing has been copied yet")
                : String(localized: "Needs approval: nothing was changed")
        default:
            return title
        }
    }
}

/// "Syncs in background" or "Syncs when open" (SPEC §16.3, §19.6), so the
/// difference is never a surprise. Which it is comes from the core's one
/// rule (`SyncStanding.runsInBackground`): a sync runs with Ferry closed
/// only when it has a schedule, an on-change or an automation trigger and
/// neither side is a picked folder. A sync with no trigger but the Run
/// button says that instead.
struct SyncTriggerLabel: View {
    @Environment(SyncsSession.self) private var syncs
    let sync: SyncOverview

    var body: some View {
        let kind = SyncBackgroundKind.of(sync, standing: syncs.standing(of: sync.sync.id))
        Label {
            Text(kind.words)
        } icon: {
            Image(systemName: kind.symbol)
        }
        .labelStyle(.titleAndIcon)
        .font(.caption)
        .foregroundStyle(.secondary)
        .accessibilityIdentifier("syncs.when.\(sync.sync.settings.name)")
    }
}

/// When a sync runs by itself, as its label says it.
enum SyncBackgroundKind: Equatable, Sendable {
    case background
    case whenOpen
    case byHand

    static func of(_ sync: SyncOverview, standing: SyncStanding?) -> SyncBackgroundKind {
        let triggers = sync.sync.settings.triggers
        let unattended = triggers.contains { $0.isUnattended }
        // Until the core has said, a picked folder is not known of: the
        // triggers alone decide, and the core's word replaces it at once.
        if standing?.runsInBackground ?? unattended { return .background }
        if unattended || triggers.contains(.onOpen) { return .whenOpen }
        return .byHand
    }

    var words: LocalizedStringResource {
        switch self {
        case .background: "Syncs in background"
        case .whenOpen: "Syncs when open"
        case .byHand: "Runs when you start it"
        }
    }

    var symbol: String {
        switch self {
        case .background: "moon.stars"
        case .whenOpen: "sunrise"
        case .byHand: "hand.tap"
        }
    }
}

extension SyncTrigger {
    /// A trigger that can fire with nobody there: a schedule, a change, an
    /// automation (SPEC §5.8).
    var isUnattended: Bool {
        switch self {
        case .every, .daily, .cron, .onChange, .automation: true
        case .manual, .onOpen: false
        }
    }

    var isSchedule: Bool {
        switch self {
        case .every, .daily, .cron: true
        case .manual, .onOpen, .onChange, .automation: false
        }
    }
}

/// "Next run at 02:00", for a sync with a schedule; "Next run is due" for
/// one that is owed a run. Nothing for a sync nobody can say it of, and
/// nothing while it runs.
struct SyncNextRunLabel: View {
    @Environment(SyncsSession.self) private var syncs
    let sync: SyncOverview

    var body: some View {
        if syncs.live[sync.sync.id] == nil, !sync.running, let words = SyncFormat.nextRun(syncs.nextRun(of: sync)) {
            Label {
                Text(verbatim: words)
            } icon: {
                Image(systemName: "clock")
            }
            .labelStyle(.titleAndIcon)
            .font(.caption)
            .foregroundStyle(.secondary)
            .monospacedDigit()
            .accessibilityIdentifier("syncs.nextrun.\(sync.sync.settings.name)")
        }
    }
}

/// A small count beside a row: a symbol and words, never colour alone.
struct Chip: View {
    let text: LocalizedStringResource
    let symbol: String

    var body: some View {
        Label {
            Text(text)
        } icon: {
            Image(systemName: symbol)
        }
        .labelStyle(.titleAndIcon)
        .font(.caption.weight(.medium))
        .foregroundStyle(.orange)
    }
}

/// The one button a row carries, by state.
struct SyncRowButton: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(BrowsePane.self) private var pane
    @Environment(SetupSession.self) private var setup: SetupSession?
    let sync: SyncOverview
    let status: SyncStatus

    var body: some View {
        let id = sync.sync.id
        let name = sync.sync.settings.name
        Group {
            switch status {
            case _ where syncs.unpickedFolder(of: sync) != nil && setup != nil && status != .syncing:
                // Also for one that is off: nothing else can be done first.
                if let folder = syncs.unpickedFolder(of: sync) {
                    ChooseFolderButton(locationId: folder.id, identifier: "syncs.choose-folder.\(name)") {
                        Task { await syncs.refresh() }
                    }
                }
            case .off:
                EmptyView()
            case .syncing:
                Button {
                    syncs.cancel(id)
                } label: {
                    Label("Stop", systemImage: "stop.fill")
                }
                .disabled(!syncs.canCancel(id))
                .accessibilityLabel(Text("Stop \(name)"))
                .accessibilityIdentifier("syncs.cancel.\(name)")
            case .needsApproval:
                // A sync that has not run is simply run (D-19): only a run
                // that stopped to ask has a plan waiting to be reviewed.
                // A button, not a link: a link inside a row that is itself a
                // link opens the row's destination.
                Button {
                    pane.syncRoute = .preview(id)
                } label: {
                    Label("Review", systemImage: "list.bullet.rectangle")
                }
                .accessibilityLabel(Text("Review the changes of \(name)"))
                .accessibilityIdentifier("syncs.review.\(name)")
            case .waiting where syncs.lockedVault(of: sync) != nil && setup != nil:
                // Unlocks, and then syncs: what the person came to do.
                Button {
                    syncs.perform(syncs.start(of: sync), on: id, setup: setup, app: nil)
                } label: {
                    Label("Unlock and Sync", systemImage: "lock.open")
                }
                .accessibilityIdentifier("syncs.unlock.\(name)")
            default:
                Button {
                    Task { await syncs.run(id) }
                } label: {
                    Label("Sync Now", systemImage: "play.fill")
                }
                .accessibilityLabel(Text("Sync \(name) now"))
                .accessibilityIdentifier("syncs.run.\(name)")
            }
        }
        .labelStyle(.titleAndIcon)
        .font(.subheadline.weight(.medium))
        .buttonStyle(.bordered)
        .buttonBorderShape(.capsule)
        .controlSize(.small)
    }
}

/// A run under way: what it is doing, how far it has got.
struct LiveProgress: View {
    let run: LiveRun
    let names: SideNames
    var compact = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let fraction = run.fraction {
                ProgressView(value: fraction)
                    .accessibilityLabel(Text("Progress"))
                    .accessibilityValue(Text(verbatim: SyncProgress(fraction).spoken))
            } else {
                ProgressView(value: nil as Double?)
                    .progressViewStyle(.linear)
                    .accessibilityLabel(Text("Progress"))
                    .accessibilityValue(Text(verbatim: SyncProgress.unknown.spoken))
            }
            Text(verbatim: line)
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(compact ? 2 : nil)
                .monospacedDigit()
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("syncs.progress")
    }

    private var line: String {
        if run.isScanning { return String(localized: "Reading both folders…") }
        var parts: [String] = []
        if let item = run.latest, run.items[item.id] != nil {
            parts.append(FileNames.name(of: item.path))
        }
        if run.itemsTotal > 0 { parts.append(String(localized: "\(run.itemsDone) of \(run.itemsTotal)")) }
        if run.bytesTotal > 0 {
            parts.append(
                String(localized: "\(SyncFormat.bytes(run.bytesDone)) of \(SyncFormat.bytes(run.bytesTotal))"))
        }
        if parts.isEmpty { return String(localized: "Nothing to change") }
        return parts.joined(separator: " · ")
    }
}
