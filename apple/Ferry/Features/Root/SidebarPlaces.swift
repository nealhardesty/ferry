import FerryCore
import SwiftUI

/// The iPad's sidebar below Browse's locations and favorites (SPEC
/// §16.1): Recents, then Syncs with each sync beneath it.
///
/// A sync's row says how it stands in a symbol and a word, opens the sync,
/// and carries the one button that fits its state: run it, stop it, or
/// look at what it asks. So the commonest thing done with a sync, running
/// it, takes one tap from anywhere in the app.
struct SidebarPlaces: View {
    @Environment(PaneDeck.self) private var deck
    @Environment(SyncsSession.self) private var syncs
    /// Each window remembers whether its syncs are listed.
    @SceneStorage("sidebar.syncs.listed") private var listed = true

    var body: some View {
        Section {
            recentsRow
            syncsRow
            if listed {
                ForEach(syncs.syncs, id: \.sync.id) { sync in
                    SidebarSyncRow(sync: sync, current: shows(sync.sync.id))
                }
                Button {
                    syncs.newSyncStart = nil
                    syncs.showsNewSync = true
                } label: {
                    Label("New Sync…", systemImage: "plus")
                        .font(.subheadline)
                        .padding(.leading, SidebarSyncRow.indent)
                }
                .accessibilityIdentifier("sidebar.sync.new")
            }
        }
    }

    /// Whether the window shows this sync's own screen.
    private func shows(_ id: Int64) -> Bool {
        guard deck.inUse.place == .syncs else { return false }
        if case .detail(id)? = syncs.launchRoute { return true }
        if case .detail(id)? = syncs.path.first, syncs.launchRoute == nil { return true }
        return false
    }

    private var showsList: Bool {
        deck.inUse.place == .syncs && !syncs.syncs.contains { shows($0.sync.id) }
    }

    private var syncsRow: some View {
        let summary = SidebarSyncSummary(syncs.syncs.map { syncs.status(of: $0) }, conflicts: syncs.openConflicts)
        return HStack(spacing: 4) {
            Button {
                // Like a tab pressed again: back to the list.
                let pane = deck.inUse
                pane.leave { pane.showSyncs() }
            } label: {
                PlaceRow(
                    title: String(localized: Place.syncs.title), subtitle: summary.words,
                    symbol: summary.running > 0 ? "arrow.triangle.2.circlepath.circle.fill" : Place.syncs.symbol,
                    current: showsList, chevron: false)
            }
            .buttonStyle(.row)
            .accessibilityIdentifier("sidebar.syncs")
            .accessibilityAddTraits(showsList ? .isSelected : [])
            if summary.needsALook > 0 {
                Text(verbatim: "\(summary.needsALook)")
                    .font(.footnote.weight(.semibold).monospacedDigit())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(.orange, in: .capsule)
                    // The row's words already say it.
                    .accessibilityHidden(true)
            }
            if !syncs.syncs.isEmpty {
                Button {
                    withAnimation { listed.toggle() }
                } label: {
                    Image(systemName: "chevron.forward")
                        .font(.footnote.weight(.semibold))
                        .rotationEffect(.degrees(listed ? 90 : 0))
                        .frame(width: 32, height: 44)
                        .contentShape(.rect)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(listed ? Text("Hide the List of Syncs") : Text("List Each Sync"))
                .accessibilityIdentifier("sidebar.syncs.toggle")
            }
        }
        .sidebarSelection(showsList, in: .everything)
        .contextMenu {
            Button {
                syncs.newSyncStart = nil
                syncs.showsNewSync = true
            } label: {
                Label("New Sync…", systemImage: "plus")
            }
        }
    }

    private var recentsRow: some View {
        let current = deck.inUse.place == .recents
        return Button {
            // Beside two panes the sidebar is there while a form or a file
            // covers one: that is left the way the tab bar leaves it.
            let pane = deck.inUse
            pane.leave { pane.place = .recents }
        } label: {
            PlaceRow(
                title: String(localized: Place.recents.title), symbol: Place.recents.symbol, current: current,
                chevron: false)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("sidebar.recents")
        .sidebarSelection(current, in: .everything)
    }
}

/// One sync in the sidebar.
struct SidebarSyncRow: View {
    static let indent: CGFloat = 18

    @Environment(AppModel.self) private var app
    @Environment(PaneDeck.self) private var deck
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    let sync: SyncOverview
    let current: Bool

    var body: some View {
        let status = syncs.status(of: sync)
        let name = sync.sync.settings.name
        HStack(spacing: 4) {
            Button {
                let pane = deck.inUse
                pane.leave { pane.showSyncs([.detail(sync.sync.id)]) }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: status.symbol)
                        .foregroundStyle(status.tint)
                        .symbolEffect(
                            .rotate, options: .repeat(.continuous), isActive: status == .syncing && !reduceMotion
                        )
                        .frame(width: 24)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(verbatim: name)
                            .font(.subheadline)
                            .fontWeight(current ? .semibold : .regular)
                            .foregroundStyle(.primary)
                            .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                        Text(words(status))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                    }
                    Spacer(minLength: 4)
                }
                .padding(.leading, Self.indent)
                .contentShape(.rect)
                .accessibilityElement(children: .combine)
            }
            .buttonStyle(.row)
            .accessibilityIdentifier("sidebar.sync.\(name)")
            .accessibilityAddTraits(current ? .isSelected : [])
            action(status, name)
        }
        .opacity(status == .off ? 0.6 : 1)
        .sidebarSelection(current, in: .everything)
        .contextMenu { SyncRowMenu(sync: sync) }
    }

    /// How it stands, short enough for a sidebar: with how far a run has
    /// got while there is one.
    private func words(_ status: SyncStatus) -> String {
        if status == .syncing, let live = syncs.live[sync.sync.id], live.itemsTotal > 0 {
            return String(localized: "Syncing · \(live.itemsDone) of \(live.itemsTotal)")
        }
        return String(localized: status.title)
    }

    /// The one button that fits the state.
    @ViewBuilder
    private func action(_ status: SyncStatus, _ name: String) -> some View {
        let id = sync.sync.id
        switch status {
        case .off:
            EmptyView()
        case .waiting where syncs.lockedVault(of: sync) != nil && setup != nil:
            Button {
                syncs.perform(syncs.start(of: sync), on: id, setup: setup, app: app)
            } label: {
                mark("lock.open")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(Text("Unlock and sync \(name)"))
            .accessibilityIdentifier("sidebar.sync.unlock.\(name)")
        case .syncing:
            Button {
                syncs.cancel(id)
            } label: {
                // How far it has got, round the square that stops it.
                SyncProgressRing(progress: SyncProgress(syncs.live[id]?.fraction))
                    .frame(width: 32, height: 44)
                    .contentShape(.rect)
            }
            .buttonStyle(.borderless)
            .disabled(!syncs.canCancel(id))
            .accessibilityLabel(Text("Stop \(name)"))
            .accessibilityValue(Text(verbatim: SyncProgress(syncs.live[id]?.fraction).spoken))
            .accessibilityIdentifier("sidebar.sync.stop.\(name)")
        case .needsApproval:
            Button {
                deck.inUse.showSyncs([.detail(id), .preview(id)])
            } label: {
                mark("hand.raised.circle")
            }
            .buttonStyle(.borderless)
            .tint(.orange)
            .accessibilityLabel(Text("Review \(name)"))
            .accessibilityIdentifier("sidebar.sync.review.\(name)")
        default:
            Button {
                Task { await syncs.run(id) }
            } label: {
                mark("play.circle")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(Text("Sync \(name) now"))
            .accessibilityIdentifier("sidebar.sync.run.\(name)")
        }
    }

    private func mark(_ symbol: String) -> some View {
        Image(systemName: symbol)
            .font(.title3)
            .frame(width: 32, height: 44)
            .contentShape(.rect)
    }
}

/// What the Syncs row says of every sync at once: how many want the user,
/// or that one is running, or simply how many there are.
struct SidebarSyncSummary: Equatable, Sendable {
    /// Syncs that will not get further by themselves: stopped at a
    /// question, failed, overdue, or done with files left behind.
    let needsALook: Int
    let running: Int
    let total: Int
    let conflicts: UInt64

    init(_ statuses: [SyncStatus], conflicts: UInt64 = 0) {
        total = statuses.count
        running = statuses.filter { $0 == .syncing }.count
        needsALook =
            statuses.filter { status in
                switch status {
                case .needsApproval, .failed, .overdue, .issues: true
                default: false
                }
            }.count
        self.conflicts = conflicts
    }

    var words: String {
        if total == 0 { return String(localized: "None yet") }
        if needsALook == 1 { return String(localized: "1 needs attention") }
        if needsALook > 1 { return String(localized: "\(needsALook) need attention") }
        if conflicts > 0 { return SyncFormat.inflected("^[\(conflicts) conflict](inflect: true) to resolve") }
        if running > 0 { return String(localized: "Syncing now") }
        return SyncFormat.inflected("^[\(total) sync](inflect: true)")
    }
}
