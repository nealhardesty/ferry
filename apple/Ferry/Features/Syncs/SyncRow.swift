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
                SyncTriggerLabel(triggers: sync.sync.settings.triggers)
                SyncNextRunLabel(sync: sync)
                if sync.openConflicts > 0 {
                    Chip(text: "^[\(sync.openConflicts) conflict](inflect: true)", symbol: "arrow.triangle.branch")
                }
                if sync.issues > 0 {
                    Chip(text: "^[\(sync.issues) issue](inflect: true)", symbol: "exclamationmark.circle")
                }
            }
            if stacked { SyncRowButton(sync: sync, status: status) }
        }
        .padding(.vertical, 4)
        .opacity(status == .off ? 0.6 : 1)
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
        case .upToDate, .issues, .cancelled, .failed:
            guard let ended = sync.lastRun?.endedMs else { return title }
            return String(localized: "\(title) · \(SyncFormat.ago(ended))")
        case .notRunYet:
            return String(localized: "Not run yet: its first run shows its plan")
        case .waiting:
            if let vault = syncs.lockedVault(of: sync) {
                return String(localized: "Waiting for “\(vault.vault.name)” to be unlocked")
            }
            return title
        default:
            return title
        }
    }
}

/// "Syncs when open" (SPEC §16.3, §19.6). Nothing runs a sync while Ferry
/// is closed, and the label never says otherwise: a schedule, which only
/// the command line can set, runs when it falls due while Ferry is open.
struct SyncTriggerLabel: View {
    let triggers: [SyncTrigger]

    var body: some View {
        Label {
            Text(words)
        } icon: {
            Image(systemName: triggers.contains(.onOpen) ? "sunrise" : scheduled ? "calendar.badge.clock" : "hand.tap")
        }
        .labelStyle(.titleAndIcon)
        .font(.caption)
        .foregroundStyle(.secondary)
    }

    private var scheduled: Bool {
        triggers.contains { trigger in
            switch trigger {
            case .every, .daily, .cron: true
            default: false
            }
        }
    }

    private var words: LocalizedStringResource {
        triggers.contains(.onOpen) ? "Syncs when open" : scheduled ? "Runs on a schedule" : "Runs when you start it"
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
    @Environment(SetupSession.self) private var setup: SetupSession?
    let sync: SyncOverview
    let status: SyncStatus

    var body: some View {
        let id = sync.sync.id
        let name = sync.sync.settings.name
        Group {
            switch status {
            case .off:
                EmptyView()
            case .syncing:
                Button {
                    syncs.cancel(id)
                } label: {
                    Label("Cancel", systemImage: "stop.fill")
                }
                .disabled(!syncs.canCancel(id))
                .accessibilityLabel(Text("Cancel the run of \(name)"))
                .accessibilityIdentifier("syncs.cancel.\(name)")
            case .needsApproval, .notRunYet:
                // A button, not a link: a link inside a row that is itself a
                // link opens the row's destination.
                Button {
                    syncs.launchRoute = .preview(id)
                } label: {
                    Label("Review", systemImage: "list.bullet.rectangle")
                }
                .accessibilityLabel(Text("Review the plan of \(name)"))
                .accessibilityIdentifier("syncs.review.\(name)")
            case .waiting where syncs.lockedVault(of: sync) != nil && setup != nil:
                Button {
                    if let vault = syncs.lockedVault(of: sync) { setup?.present(.unlock(vaultId: vault.vault.id)) }
                } label: {
                    Label("Unlock", systemImage: "lock.open")
                }
                .accessibilityIdentifier("syncs.unlock.\(name)")
            default:
                Button {
                    Task { await syncs.run(id) }
                } label: {
                    Label("Run", systemImage: "play.fill")
                }
                .accessibilityLabel(Text("Run \(name) now"))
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
            } else {
                ProgressView(value: nil as Double?)
                    .progressViewStyle(.linear)
                    .accessibilityLabel(Text("Looking at both sides"))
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
        if run.isScanning { return String(localized: "Looking at both sides…") }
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
