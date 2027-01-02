import FerryCore
import SwiftUI

/// The status strip (SPEC §16.1): what is syncing, in one line that never
/// covers a control or a row.
///
/// | Where | The strip is |
/// |---|---|
/// | iPhone, and an iPad window with a tab bar | The tab bar's accessory: docked above the bar, moved and shrunk by the system with the bar |
/// | iPad, sidebar open | The foot of the sidebar |
/// | iPad, sidebar closed | A pill at the bottom-leading corner, in an inset the content scrolls above |
///
/// It is there only while something runs, and for a moment after: three
/// seconds for an ending that needs nobody, until it is tapped for one
/// that does. Nothing is ever shown over the top of the screen.
struct SyncStatusStrip: View {
    enum Style { case accessory, footer, pill }

    /// The room the strip takes above the tab bar on iPhone.
    static let accessoryHeight: CGFloat = 56

    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    var style: Style = .accessory

    /// Whether there is anything to say.
    static func isShown(_ syncs: SyncsSession) -> Bool {
        !syncs.stripRuns.isEmpty || syncs.stripEnding != nil
    }

    var body: some View {
        let runs = syncs.stripRuns
        Group {
            if let line = SyncStrip.line(runs) {
                running(line, runs)
            } else if let ending = syncs.stripEnding {
                ended(ending)
            }
        }
    }

    private func running(_ line: SyncStrip.Line, _ runs: [SyncStrip.Running]) -> some View {
        HStack(spacing: 10) {
            Button {
                // Shown by the app's root (`SyncsHost`), not by this strip:
                // the strip goes when the last run ends, and a sheet it
                // presented went with it, from under the person's hand.
                syncs.showsRunning = true
            } label: {
                HStack(spacing: 10) {
                    FerryCrossing(fraction: line.fraction)
                    Text(verbatim: line.text)
                        .font(.subheadline)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                    Spacer(minLength: 0)
                }
                // As high as the stop beside it, which sets the strip's height.
                .frame(minHeight: 30)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("strip.running")
            .accessibilityHint("Shows what is syncing")
            .accessibilityValue(Text(verbatim: SyncProgress(line.fraction).spoken))
            // One run has its stop here; several have theirs in the sheet.
            if runs.count == 1, let only = runs.first, syncs.canCancel(only.syncId) {
                Button {
                    syncs.cancel(only.syncId)
                } label: {
                    Image(systemName: "stop.fill")
                        .font(.footnote)
                        .frame(width: 30, height: 30)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .accessibilityLabel("Stop \(only.name)")
                .accessibilityIdentifier("strip.stop")
            }
        }
        .modifier(StripShape(style: style, fraction: line.fraction, running: true))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("strip")
    }

    private func ended(_ ending: SyncStrip.Ending) -> some View {
        Button {
            syncs.stripEnding = nil
            guard ending.stays else { return }
            syncs.show([.detail(ending.syncId)])
        } label: {
            HStack(spacing: 10) {
                Image(systemName: ending.symbol)
                    .foregroundStyle(ending.stays ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                    .accessibilityHidden(true)
                Text(verbatim: ending.text)
                    .font(.subheadline)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                Spacer(minLength: 0)
                if ending.stays {
                    Image(systemName: "chevron.forward").font(.footnote).foregroundStyle(.tertiary)
                        .accessibilityHidden(true)
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .modifier(StripShape(style: style, fraction: nil, running: false))
        .accessibilityIdentifier("strip.ended")
        .accessibilityHint(ending.stays ? Text("Opens the sync") : Text("Dismisses this"))
    }
}

/// The strip's outline in each of its three places, with the thin line
/// of progress along its bottom edge.
private struct StripShape: ViewModifier {
    let style: SyncStatusStrip.Style
    let fraction: Double?
    let running: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        switch style {
        case .accessory:
            content
                .padding(.horizontal, 16)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .bottom) { line.padding(.horizontal, 18) }
        case .footer:
            content
                .padding(.horizontal, 14)
                .padding(.vertical, 9)
                .overlay(alignment: .top) { Divider() }
                .overlay(alignment: .bottom) { line }
                .background(.bar)
        case .pill:
            content
                .padding(.leading, 14)
                .padding(.trailing, 8)
                .padding(.vertical, 7)
                .overlay(alignment: .bottom) { line.padding(.horizontal, 16) }
                .background(.regularMaterial, in: .capsule)
                .overlay(Capsule().strokeBorder(.separator))
                .frame(maxWidth: 360)
        }
    }

    /// Reduce Motion gets this line and no moving mark; everyone gets it
    /// once the count is known.
    @ViewBuilder private var line: some View {
        if running, fraction != nil || reduceMotion {
            ProgressView(value: fraction)
                .progressViewStyle(.linear)
                .frame(height: 2)
                .accessibilityHidden(true)
        }
    }
}

/// The mark: a small ferry crossing a waterline, from one side to the
/// other as the run advances, and back and forth while how far there is
/// to go is not known. With Reduce Motion it stays where it is.
struct FerryCrossing: View {
    var fraction: Double?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private let width: CGFloat = 34
    private let boat: CGFloat = 15

    var body: some View {
        Group {
            if fraction == nil, !reduceMotion {
                // Drawn from the clock, a few times a second, and not as a
                // repeating animation: one that never ends keeps the app
                // from ever being idle, which the interface tests wait for
                // (SPEC §27, 2026-12-27).
                TimelineView(.periodic(from: .now, by: 1.0 / 12)) { moment in
                    mark(at: Self.sway(moment.date.timeIntervalSinceReferenceDate))
                }
            } else {
                mark(at: fraction.map { min(1, max(0, $0)) } ?? 0.5)
                    .animation(.easeInOut(duration: 0.4), value: fraction)
            }
        }
        .accessibilityHidden(true)
    }

    /// There and back every 3.2 seconds, easing at each shore.
    static func sway(_ time: TimeInterval) -> Double {
        (1 - cos(time * 2 * .pi / 3.2)) / 2
    }

    private func mark(at part: Double) -> some View {
        ZStack(alignment: .bottomLeading) {
            Capsule()
                .fill(.tint.opacity(0.35))
                .frame(width: width, height: 2)
            Image(systemName: "ferry.fill")
                .font(.system(size: boat * 0.8))
                .foregroundStyle(.tint)
                .frame(width: boat)
                .offset(x: (width - boat) * part, y: -2)
        }
        .frame(width: width, height: 18, alignment: .bottomLeading)
    }
}

/// What is syncing now, each with how far it has got and its Stop.
struct RunningSyncsSheet: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                let runs = syncs.stripRuns
                if runs.isEmpty {
                    // One line, not a screen-high placeholder: the row
                    // below it must stay above the sheet's fold.
                    Label("Nothing is syncing now", systemImage: "checkmark.circle")
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("strip.sheet.idle")
                }
                ForEach(runs, id: \.syncId) { run in
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(verbatim: run.name).font(.headline)
                            if let known = run.known {
                                ProgressView(value: known)
                                Text("\(run.done) of \(run.total)")
                                    .font(.footnote).foregroundStyle(.secondary).monospacedDigit()
                            } else {
                                ProgressView().progressViewStyle(.linear)
                                Text("Comparing the two folders").font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                        .accessibilityElement(children: .combine)
                        Button("Stop") { syncs.cancel(run.syncId) }
                            .buttonStyle(.bordered)
                            .disabled(!syncs.canCancel(run.syncId))
                            .accessibilityLabel("Stop \(run.name)")
                            .accessibilityIdentifier("strip.sheet.stop.\(run.name)")
                    }
                }
                Section {
                    Button {
                        dismiss()
                        syncs.show([])
                    } label: {
                        Label("Show All Syncs", systemImage: "arrow.triangle.2.circlepath")
                    }
                    .accessibilityIdentifier("strip.sheet.syncs")
                }
            }
            .navigationTitle("Syncing Now")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.accessibilityIdentifier("strip.sheet.done")
                }
            }
        }
        .presentationDetents([.medium, .large])
        .accessibilityIdentifier("strip.sheet")
    }
}

/// Says a run's start and its end to VoiceOver, politely: after what is
/// being spoken, and without moving the focus.
struct SyncStripAnnouncer: ViewModifier {
    @Environment(SyncsSession.self) private var syncs

    func body(content: Content) -> some View {
        content
            .onChange(of: syncs.stripRuns.map(\.syncId)) { old, new in
                let started = syncs.stripRuns.filter { !old.contains($0.syncId) && new.contains($0.syncId) }
                for run in started { say(String(localized: "Syncing \(run.name)")) }
            }
            .onChange(of: syncs.stripEnding) { _, ending in
                if let ending { say(ending.text) }
            }
    }

    private func say(_ text: String) {
        var words = AttributedString(text)
        words.accessibilitySpeechAnnouncementPriority = .low
        AccessibilityNotification.Announcement(words).post()
    }
}

/// Whether a folder is being synced, said where the folder is: in its
/// bar and on its row (SPEC §16.1). Nothing for a folder no sync carries.
struct FolderSyncMark: View {
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let locationId: Int64
    let path: String
    /// On a row there is room for the mark alone.
    var compact = false
    /// Where a line costs a row: only when the sync waits for the person.
    var onlyIfNeeded = false

    /// Goes to the sync the line is about. Only where there is a line.
    var open: ((Int64) -> Void)?

    var body: some View {
        if let syncs, let state = state(in: syncs) {
            if let open, !compact {
                Button {
                    open(state.syncId)
                } label: {
                    HStack(spacing: 5) {
                        content(state)
                        Image(systemName: "chevron.forward")
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(.tertiary)
                    }
                    .tapArea()
                }
                .buttonStyle(.plain)
                // The finger's area reaches into the space around the line,
                // which stays as low as it was.
                .padding(.vertical, -6)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: state.words))
                .accessibilityHint(Text("Opens the sync"))
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { open(state.syncId) }
                .accessibilityIdentifier("folder.syncmark")
            } else {
                content(state)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(verbatim: state.words))
                    // Words to read, not something to tap: without the
                    // trait the accessibility audit measures it as a
                    // control too small to hit.
                    .accessibilityAddTraits(.isStaticText)
                    .accessibilityIdentifier(compact ? "folder.syncmark.row" : "folder.syncmark")
            }
        }
    }

    private func content(_ state: Mark) -> some View {
        HStack(spacing: 5) {
            Image(systemName: state.symbol)
                .symbolEffect(.rotate, options: .repeat(.continuous), isActive: state.running && !reduceMotion)
                .foregroundStyle(state.running ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
            if !compact { Text(verbatim: state.words) }
        }
        .font(compact ? .caption : .footnote)
        .foregroundStyle(.secondary)
    }

    private struct Mark {
        /// The sync the words are about, of those that carry the folder.
        var syncId: Int64
        var running: Bool
        var symbol: String
        var words: String
    }

    private func state(in syncs: SyncsSession) -> Mark? {
        var carrying = SyncEntry.syncs(carrying: locationId, path: path, in: syncs)
        if compact {
            // On a row: only a folder that is itself a side of the sync,
            // not everything inside one.
            carrying = carrying.filter { sync in
                ([sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)).contains { side in
                    syncs.location(side).flatMap { SyncPlaces.path(path, in: locationId, insideSide: $0) } == ""
                }
            }
        }
        guard !carrying.isEmpty else { return nil }
        if let sync = carrying.first(where: { syncs.live[$0.sync.id] != nil || $0.running }) {
            guard !onlyIfNeeded else { return nil }
            return Mark(
                syncId: sync.sync.id, running: true, symbol: "arrow.triangle.2.circlepath",
                words: String(localized: "Syncing…"))
        }
        // On a row, only while it runs: a mark on every synced folder's
        // row for ever would be noise.
        guard !compact else { return nil }
        if let sync = carrying.first(where: { syncs.status(of: $0) == .needsApproval }) {
            return Mark(
                syncId: sync.sync.id, running: false, symbol: "hand.raised",
                words: String(localized: "Sync needs approval"))
        }
        guard !onlyIfNeeded else { return nil }
        let latest = carrying.max { ($0.lastRun?.endedMs ?? 0) < ($1.lastRun?.endedMs ?? 0) } ?? carrying[0]
        guard let ended = latest.lastRun?.endedMs else {
            return Mark(
                syncId: latest.sync.id, running: false, symbol: "arrow.triangle.2.circlepath",
                words: String(localized: "Not synced yet"))
        }
        // A run that failed has synced nothing, whenever it was.
        if latest.lastRun?.result == .failed {
            return Mark(
                syncId: latest.sync.id, running: false, symbol: "exclamationmark.circle",
                words: String(localized: "Its last sync did not finish"))
        }
        return Mark(
            syncId: latest.sync.id, running: false, symbol: "checkmark.circle",
            words: String(localized: "Synced \(SyncFormat.ago(ended))"))
    }
}
