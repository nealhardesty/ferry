import FerryCore
import Observation
import SwiftUI
import UIKit

/// The terminals of a window. Going back to the folder leaves one running,
/// and the location's menu leads back to it: a swipe never ends what runs
/// on the computer (SPEC §8.12).
///
/// Nothing here is written anywhere: terminals are not part of what a
/// window remembers (`WindowMemory`).
@MainActor
@Observable
final class TerminalKeeper {
    private(set) var terminals: [TerminalModel] = []
    /// The locations on a computer over SSH, each with its connection.
    private(set) var computers: [Int64: ConnectionRecord] = [:]

    @ObservationIgnored private let core: any CoreClient
    @ObservationIgnored private let deck: PaneDeck
    @ObservationIgnored private let background: BackgroundTime
    @ObservationIgnored private var observers: [any NSObjectProtocol] = []

    init(core: any CoreClient, deck: PaneDeck, background: BackgroundTime = BackgroundTime()) {
        self.core = core
        self.deck = deck
        self.background = background
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) {
                [weak self] _ in MainActor.assumeIsolated { self?.left() }
            },
            center.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) {
                [weak self] _ in MainActor.assumeIsolated { self?.cameBack() }
            },
        ]
    }

    isolated deinit {
        observers.forEach(NotificationCenter.default.removeObserver)
    }

    // MARK: Which locations have one

    func learn(_ locations: [LocationRecord], _ connections: [ConnectionRecord]) {
        let over = Dictionary(
            connections.filter { $0.kind == .ssh }.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        computers = Dictionary(
            locations.compactMap { location in
                location.connectionId.flatMap { over[$0] }.map { (location.id, $0) }
            }, uniquingKeysWith: { first, _ in first })
        // A connection that was removed takes its terminals with it.
        for terminal in terminals where over[terminal.place.connectionId] == nil { close(terminal) }
    }

    func hasTerminal(_ locationId: Int64) -> Bool { computers[locationId] != nil }

    subscript(id: UUID) -> TerminalModel? { terminals.first { $0.id == id } }

    // MARK: Opening

    /// Open Terminal on a location: the one that is running there and not
    /// on the screen, or a new one.
    func open(_ location: LocationRecord, in pane: BrowsePane) {
        if let running = terminals.last(where: { $0.place.locationId == location.id && $0.isLive && !isShown($0) }) {
            return show(running, in: pane)
        }
        start(location, folder: nil, in: pane)
    }

    /// Open Terminal Here, or a new one: in this folder of the location.
    func start(_ location: LocationRecord, folder: String?, in pane: BrowsePane) {
        guard let connection = computers[location.id] else { return }
        var mosh = false
        if case .ssh(let ssh) = connection.settings { mosh = ssh.mosh }
        // The location may itself begin further down than its connection.
        let path = FileNames.join(location.path, folder ?? "")
        let made = TerminalModel(
            core: core,
            place: TerminalPlace(
                connectionId: connection.id, locationId: location.id, name: location.name,
                folder: path.isEmpty ? nil : path),
            prefersMosh: mosh)
        terminals.append(made)
        show(made, in: pane)
    }

    /// Has the terminals of a connection go over mosh, from the next one on.
    /// The one that runs is left alone.
    func useMosh(for terminal: TerminalModel) async throws {
        let id = terminal.place.connectionId
        guard let record = computers.values.first(where: { $0.id == id }), case .ssh(var ssh) = record.settings
        else { return }
        ssh = SshSettings(
            host: ssh.host, awayHost: ssh.awayHost, port: ssh.port, user: ssh.user, signIn: ssh.signIn,
            publicKey: ssh.publicKey, hostKey: ssh.hostKey, folder: ssh.folder, mosh: true)
        let new = try await core.updateConnection(
            id: id, draft: ConnectionDraft(name: record.name, settings: .ssh(ssh: ssh), secret: nil, accountId: nil))
        for (location, old) in computers where old.id == id { computers[location] = new }
        terminal.moshIsOn()
    }

    func show(_ terminal: TerminalModel, in pane: BrowsePane) {
        pane.leave { [self] in
            pane.place = .browse
            // One that stands on another is beside it and not above it:
            // Back leads to the folder from either.
            if case .terminal? = pane.path.last { pane.path.removeLast() }
            if pane.root == nil {
                let place = terminal.place
                pane.root = FolderRef(locationId: place.locationId, path: "", locationName: place.name)
            }
            pane.push(.terminal(terminal.id))
            sweep()
        }
    }

    func isShown(_ terminal: TerminalModel) -> Bool {
        [deck.main, deck.second].contains { $0.path.contains(.terminal(terminal.id)) }
    }

    /// Those that can be gone to from `terminal`: running, and on no screen.
    func others(than terminal: TerminalModel) -> [TerminalModel] {
        terminals.filter { $0.id != terminal.id && $0.isLive && !isShown($0) }
    }

    // MARK: Ending

    func close(_ terminal: TerminalModel) {
        for pane in [deck.main, deck.second] { pane.path.removeAll { $0 == .terminal(terminal.id) } }
        terminals.removeAll { $0.id == terminal.id }
        terminal.discard()
    }

    /// Lets go of those that have ended and that nobody looks at.
    func sweep() {
        for terminal in terminals where !terminal.isLive && !isShown(terminal) { close(terminal) }
    }

    // MARK: Leaving the app

    /// iOS ends an SSH connection soon after the app is left. The short
    /// time it gives for the asking is asked for, so that a look at a
    /// message costs nothing (SPEC §8.12).
    private func left() {
        guard terminals.contains(where: \.isLive) else { return }
        background.begin { [weak self] in self?.terminals.forEach { $0.appStopped() } }
    }

    private func cameBack() {
        background.end()
        terminals.forEach { $0.appIsBack() }
    }
}

/// The time iOS gives an app that was left to finish something.
@MainActor
class BackgroundTime {
    private var task = UIBackgroundTaskIdentifier.invalid

    /// - Parameter over: it is used up, and the app is about to be stopped.
    func begin(over: @escaping @MainActor () -> Void) {
        guard task == .invalid else { return }
        task = UIApplication.shared.beginBackgroundTask(withName: "terminal") { [weak self] in
            MainActor.assumeIsolated {
                over()
                self?.end()
            }
        }
        // Refused: stopped at once.
        if task == .invalid { over() }
    }

    func end() {
        guard task != .invalid else { return }
        UIApplication.shared.endBackgroundTask(task)
        task = .invalid
    }
}
