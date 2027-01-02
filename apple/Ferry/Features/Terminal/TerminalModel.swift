import FerryCore
import Observation
import SwiftTerm
import SwiftUI
import UIKit

/// Where a terminal is opened: a connection, and a folder of it.
struct TerminalPlace: Hashable, Sendable {
    var connectionId: Int64
    var locationId: Int64
    /// The location's name: the title until the computer sets one.
    var name: String
    /// A path of the connection. `nil`: where its folders begin.
    var folder: String?
}

/// One terminal: its session with the computer, its screen, and what it
/// asks the person.
///
/// The session goes on while another screen is looked at: `TerminalKeeper`
/// holds the model, and the location's menu leads back to it.
@MainActor
@Observable
final class TerminalModel: Identifiable {
    enum Phase: Equatable {
        case connecting
        case open
        /// Over mosh: nothing heard since then, and the session goes on.
        case waiting(since: Date)
        /// Over tmux: the connection was lost, and Ferry makes a new one.
        /// What runs on the computer goes on.
        case reconnecting(since: Date, trying: Bool)
        case ended(Ending)
    }

    /// How it ended, as far as it is known.
    struct Ending: Equatable {
        var status: UInt32?
        var error: FerryError?
        /// The app had been left, and iOS had stopped it.
        var whileAway = false
        /// The person closed it, or gave up connecting.
        var byPerson = false
        /// The tmux session goes on without this terminal.
        var leftRunning = false
    }

    /// What a program or a tap asks, one at a time.
    enum Question: Identifiable, Equatable {
        /// Several lines: each but the last would be carried out at once.
        case paste(String)
        case link(URL)
        /// A program wants to put this on the clipboard (OSC 52).
        case clipboard(String)

        var id: String {
            switch self {
            case .paste(let text): "paste \(text)"
            case .link(let url): "link \(url)"
            case .clipboard(let text): "clipboard \(text)"
            }
        }
    }

    /// Said once, in a quiet line over the terminal, and taken away by a tap.
    enum Note: Equatable {
        /// Why mosh or tmux does not carry it: codes.
        case without([String])
        /// What the core has to say: a code.
        case said(String)
    }

    nonisolated let id = UUID()
    let place: TerminalPlace
    private(set) var phase: Phase = .connecting
    /// What the computer calls it: a program may set it.
    private(set) var title: String
    var question: Question?
    private(set) var note: Note?
    /// What carries it, and which session it shows.
    private(set) var details = TerminalDetails(
        way: nil, notUsed: [], session: nil, notice: nil, leftRunning: false)
    /// A call about a tmux session failed.
    var problem: Problem?
    var control = ControlKey.off {
        didSet { if control != oldValue { surface.controlModifier = control != .off } }
    }

    @ObservationIgnored private let core: any CoreClient
    /// Which session the next connection begins with.
    @ObservationIgnored private var start: TerminalStart
    @ObservationIgnored private let chosen: SshTerminal
    /// Where it is kept what was said once for a connection.
    @ObservationIgnored private let store: UserDefaults
    @ObservationIgnored private(set) lazy var surface = makeSurface()
    @ObservationIgnored private let size: TerminalTextSize
    @ObservationIgnored private var screen: FerryCore.TerminalSize?
    @ObservationIgnored private var session: (any TerminalSessionProtocol)?
    @ObservationIgnored private var keys: AsyncStream<Data>.Continuation?
    @ObservationIgnored private var work: [Task<Void, Never>] = []
    /// Counts connections, so that what an earlier one still has to say
    /// changes nothing.
    @ObservationIgnored private var attempt = 0
    /// Programs asked for the clipboard and were refused: no more of it.
    @ObservationIgnored private var clipboardRefused = false
    @ObservationIgnored private var resetObserver: (any NSObjectProtocol)?
    @ObservationIgnored private var wasAway = false
    @ObservationIgnored private let speaker = TerminalSpeaker()

    init(
        core: any CoreClient, place: TerminalPlace, start: TerminalStart = .goOn, chosen: SshTerminal = .automatic,
        size: TerminalTextSize = .shared, store: UserDefaults = .standard
    ) {
        self.core = core
        self.place = place
        self.start = start
        self.chosen = chosen
        self.size = size
        self.store = store
        title = place.name
    }

    private func makeSurface() -> TerminalSurface {
        let surface = TerminalSurface(fontSize: size.points)
        surface.terminalDelegate = self
        surface.wantsPaste = { [weak self] in self?.paste($0) }
        surface.scrolls = { [weak self] in self?.session?.scroll(lines: Int32(clamping: $0)) }
        surface.pinched = { [weak self] scale, ended in self?.size.pinch(scale, ended: ended) }
        // The view takes Control back after one key. Locked, it is given again.
        resetObserver = NotificationCenter.default.addObserver(
            forName: .terminalViewControlModifierReset, object: surface, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.controlWasUsed() }
        }
        return surface
    }

    var isLive: Bool { if case .ended = phase { false } else { true } }
    var isOpen: Bool {
        switch phase {
        case .open, .waiting, .reconnecting: true
        case .connecting, .ended: false
        }
    }

    /// What carries it, for the line under the title.
    var carrier: String? {
        switch details.way {
        case nil: nil
        case .ssh: "SSH"
        case .mosh: "mosh"
        case .tmux: details.session.map { "tmux · \(TerminalTitle.clean($0.name) ?? $0.name)" } ?? "tmux"
        }
    }

    // MARK: The session

    /// The view has been laid out: its size begins the first session, and
    /// tells the computer of each change.
    func laidOut(columns: Int, rows: Int) {
        guard columns > 1, rows > 1 else { return }
        let size = FerryCore.TerminalSize(columns: UInt32(clamping: columns), rows: UInt32(clamping: rows))
        guard size != screen else { return }
        let first = screen == nil
        screen = size
        if first { connect() } else { session?.resize(size: size) }
    }

    /// Connect Again: what was on the screen stays above.
    func connectAgain() {
        guard !isLive else { return }
        // What the last program left switched on is switched off: its second
        // screen, the mouse, its colours, its keys.
        surface.feed(
            text: "\u{1b}[?1049l\u{1b}[?1000l\u{1b}[?1002l\u{1b}[?1003l\u{1b}[?1006l\u{1b}[?2004l\u{1b}[?1l"
                + "\u{1b}[?7h\u{1b}[?25h\u{1b}[<u\u{1b}[r\u{1b}[0m")
        // And it goes on right below what is there.
        let text = surface.visibleText
        let used = text.isEmpty ? 0 : text.count { $0 == "\n" } + 1
        let rows = Int(screen?.rows ?? 24)
        surface.feed(text: used < rows ? "\u{1b}[\(used + 1);1H" : "\u{1b}[\(rows);1H\r\n")
        // mosh begins with an empty screen: what stands here goes up, where
        // it can be scrolled back to.
        if details.way == .mosh { surface.feed(text: "\u{1b}[\(rows);1H" + String(repeating: "\r\n", count: used)) }
        title = place.name
        // Back to the session it had. One that has ended is not looked for.
        if case .ended(let ending) = phase, let session = details.session {
            start = ending.leftRunning || ending.error != nil || ending.byPerson ? .session(key: session.key) : .new
        }
        connect()
    }

    private func connect() {
        guard let screen else { return }
        attempt += 1
        let attempt = attempt
        phase = .connecting
        note = nil
        wasAway = false
        details = TerminalDetails(way: nil, notUsed: [], session: nil, notice: nil, leftRunning: false)
        surface.takesKeyboard = true
        surface.allowMouseReporting = true
        let (stream, keys) = AsyncStream.makeStream(of: Data.self)
        self.keys = keys
        work = [
            Task { [weak self, core, place, start] in
                do {
                    let session = try await core.openTerminal(
                        connectionId: place.connectionId, folder: place.folder, start: start, size: screen)
                    guard let self, self.attempt == attempt, self.isLive else { return session.end() }
                    self.run(session, keys: stream, attempt)
                } catch {
                    self?.ended(Ending(error: FerryError.from(error)), attempt)
                }
            }
        ]
    }

    private func run(_ session: any TerminalSessionProtocol, keys: AsyncStream<Data>, _ attempt: Int) {
        self.session = session
        // It may have been turned or resized while it was being opened.
        if let screen { session.resize(size: screen) }
        let sender = surface.feedSender
        let output = Task.detached(priority: .userInitiated) { [weak self] in
            // The next piece is asked for when this one is drawn into the
            // buffer: a flood waits at the computer and not in memory.
            while let data = await session.nextOutput() {
                sender.feed(byteArray: [UInt8](data)[...])
                await self?.printed()
            }
        }
        work.append(output)
        work.append(
            Task.detached(priority: .userInitiated) {
                for await data in keys {
                    // Ended: the state says so, and why.
                    do { try await session.send(bytes: data) } catch { return }
                }
            })
        // Over mosh a wish for the clipboard comes apart from the text; over
        // SSH it is in the text, and the view reports it.
        work.append(
            Task { [weak self] in
                while let text = await session.nextClipboard() {
                    guard let self, self.attempt == attempt else { return }
                    self.asksForClipboard(text)
                }
            })
        work.append(
            Task { [weak self] in
                var known = session.details()
                while !Task.isCancelled {
                    guard let self, self.attempt == attempt, self.isLive else { return }
                    self.learn(known)
                    known = await session.nextDetails(known: known)
                }
            })
        work.append(
            Task { [weak self] in
                var known = session.state()
                while true {
                    // Everything it still had to say is on the screen first.
                    if case .ended = known { await output.value }
                    self?.take(known, attempt)
                    if case .ended = known { return }
                    known = await session.nextState(known: known)
                }
            })
    }

    private func take(_ state: FerryCore.TerminalState, _ attempt: Int) {
        guard self.attempt == attempt, isLive else { return }
        switch state {
        case .connecting: phase = .connecting
        case .open:
            let begins = phase == .connecting
            phase = .open
            if let details = session?.details() { learn(details) }
            if begins { sayWhatIsMissing() }
        case .waiting(let sinceMs): phase = .waiting(since: Date(timeIntervalSince1970: Double(sinceMs) / 1000))
        case .reconnecting(let sinceMs, let trying):
            phase = .reconnecting(since: Date(timeIntervalSince1970: Double(sinceMs) / 1000), trying: trying)
        case .ended(let status, let error):
            if let details = session?.details() { learn(details) }
            ended(Ending(status: status, error: error, leftRunning: details.leftRunning), attempt)
        }
    }

    private func learn(_ new: TerminalDetails) {
        guard new != details else { return }
        details = new
        surface.scrollsAtComputer = new.session != nil
        // A program may set the title; until one does it is the location's.
        if let notice = new.notice {
            note = .said(notice)
            session?.noticeWasRead()
        }
    }

    /// Why mosh or tmux does not carry it. Where the person chose one it is
    /// said each time; otherwise once for a connection, until the reason is
    /// another.
    private func sayWhatIsMissing() {
        let codes = details.notUsed
        let key = "FerryTerminalWithout.\(place.connectionId)"
        let known = store.string(forKey: key)
        let now = codes.joined(separator: " ")
        store.set(now, forKey: key)
        guard !codes.isEmpty, note == nil, chosen != .automatic || known != now else { return }
        note = .without(codes)
    }

    private func ended(_ ending: Ending, _ attempt: Int) {
        guard self.attempt == attempt, isLive else { return }
        var ending = ending
        // A shell that was told to exit while the app was away said so.
        ending.whileAway = wasAway && ending.error?.kind() == .unreachable
        phase = .ended(ending)
        note = nil
        control = .off
        question = nil
        keys?.finish()
        keys = nil
        session = nil
        // A finger scrolls and selects again, whatever ran there.
        surface.allowMouseReporting = false
        surface.takesKeyboard = false
        _ = surface.resignFirstResponder()
        AccessibilityNotification.Announcement(String(localized: "The terminal has ended")).post()
    }

    /// Ends the session: the computer is hung up on.
    func end() {
        let session = session
        ended(Ending(byPerson: true), attempt)
        session?.end()
    }

    /// The model goes for good: its view stops drawing.
    func discard() {
        end()
        if let resetObserver { NotificationCenter.default.removeObserver(resetObserver) }
        resetObserver = nil
        surface.removeFromSuperview()
        surface.updateUiClosed()
    }

    // MARK: Leaving the app

    /// iOS is about to stop the app, and with it an SSH connection.
    func appStopped() { if isLive { wasAway = true } }

    /// The app was left: while there is a connection, the core asks which
    /// session is shown, to come back to that one.
    func appLeft() {
        guard isLive, details.session != nil, let session else { return }
        Task { await session.appLeft() }
    }

    /// The app is in front again and the session has lived through it.
    func appIsBack() {
        guard isLive else { return }
        // Over mosh: the computer is spoken to at once.
        session?.networkChanged()
        // One that iOS ended says so within moments of the first try to
        // read; after that an ending has another reason.
        let attempt = attempt
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard let self, self.attempt == attempt, self.isLive else { return }
            self.wasAway = false
        }
    }

    func dismissNote() { note = nil }

    // MARK: Sessions, where tmux carries it

    /// Connect Now, after Ferry stopped trying by itself.
    func connectNow() { session?.networkChanged() }

    func sessions() async throws -> [TerminalTmuxSession] { try await session?.tmuxSessions() ?? [] }

    func switchTo(_ key: String) { change("Could not switch the session") { try await $0.switchTo(key: key) } }
    func newSession() { change("Could not start a session") { try await $0.newSession() } }
    func fit(_ fit: Bool) { change("Could not change the size") { try await $0.fit(fit: fit) } }

    func endSession(_ key: String) async throws { try await session?.endSession(key: key) }

    /// Ends the session that is shown, and with it this terminal.
    func endShownSession() {
        guard let key = details.session?.key else { return }
        change("Could not end the session") { try await $0.endSession(key: key) }
    }

    private func change(
        _ failed: LocalizedStringResource,
        _ work: @escaping @Sendable (any TerminalSessionProtocol) async throws -> Void
    ) {
        guard let session else { return }
        Task { [weak self, place] in
            do { try await work(session) } catch {
                self?.problem = Problem(FerryError.from(error), title: failed, in: place.locationId)
            }
        }
    }

    // MARK: Typing

    func send(_ bytes: [UInt8]) {
        guard isLive, !bytes.isEmpty else { return }
        keys?.yield(Data(bytes))
    }

    enum ControlKey: Equatable { case off, once, locked }

    /// One tap: for the next key. Two: until it is tapped again.
    func tapControl(twice: Bool) {
        control = twice ? .locked : control == .off ? .once : .off
    }

    private func controlWasUsed() {
        switch control {
        case .off: break
        case .once: control = .off
        case .locked: surface.controlModifier = true
        }
    }

    enum Arrow: String, CaseIterable { case left = "D", down = "B", up = "A", right = "C" }

    func press(_ arrow: Arrow) {
        if control != .off {
            send([UInt8]("\u{1b}[1;5\(arrow.rawValue)".utf8))
            if control == .once { control = .off }
            return
        }
        switch arrow {
        case .left: surface.sendKeyLeft()
        case .down: surface.sendKeyDown()
        case .up: surface.sendKeyUp()
        case .right: surface.sendKeyRight()
        }
    }

    func pressEscape() {
        surface.send([0x1b])
        if control == .once { control = .off }
    }

    func pressTab() {
        surface.send([0x09])
        if control == .once { control = .off }
    }

    /// A sign of the key row: as if it were typed, so that Control counts.
    func type(_ sign: String) { surface.insertText(sign) }

    // MARK: Pasting

    /// Several lines are shown before they are sent, unless the program said
    /// that it knows typed text from pasted (bracketed paste). One line goes
    /// at once, without the line's end, so that nothing runs by itself.
    func paste(_ text: String) {
        guard isLive else { return }
        if surface.terminalStateSnapshot().bracketedPasteMode { return surface.pasteText(text) }
        let line = text.trimmingCharacters(in: .newlines)
        guard line.contains(where: \.isNewline) else {
            if !line.isEmpty { surface.pasteText(line) }
            return
        }
        question = .paste(text)
    }

    func pasteNow(_ text: String) {
        question = nil
        surface.pasteText(text)
        _ = surface.becomeFirstResponder()
    }

    /// The choice about the clipboard: a refusal holds for this terminal.
    func answerClipboard(_ text: String, allow: Bool) {
        question = nil
        if allow { UIPasteboard.general.string = text } else { clipboardRefused = true }
    }

    // MARK: VoiceOver

    private func printed() {
        guard UIAccessibility.isVoiceOverRunning else { return }
        speaker.printed(surface)
    }
}

// MARK: What the view reports

extension TerminalModel: TerminalViewDelegate {
    func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
        laidOut(columns: newCols, rows: newRows)
    }

    func setTerminalTitle(source: TerminalView, title: String) {
        self.title = TerminalTitle.clean(title) ?? place.name
    }

    func send(source: TerminalView, data: ArraySlice<UInt8>) { send([UInt8](data)) }

    func requestOpenLink(source: TerminalView, request: TerminalLinkRequest) {
        // Only the web and mail: a program must not be able to start another
        // app with an address of its choosing.
        guard question == nil, let url = URL(string: request.link), let scheme = url.scheme?.lowercased(),
            ["http", "https", "mailto"].contains(scheme)
        else { return }
        question = .link(url)
    }

    func clipboardCopy(source: TerminalView, content: Data) {
        guard content.count <= 1_048_576, let text = String(data: content, encoding: .utf8) else { return }
        asksForClipboard(text)
    }

    private func asksForClipboard(_ text: String) {
        guard isLive, question == nil, !clipboardRefused, !text.isEmpty else { return }
        question = .clipboard(text)
    }

    /// What is on the clipboard is no program's business.
    func clipboardRead(source: TerminalView) -> Data? { nil }
    func kittyClipboardCapabilities(source: TerminalView) -> KittyClipboardCapabilities { [] }
    func kittyClipboardRequestPermission(source: TerminalView, request: KittyClipboardPermissionRequest)
        -> KittyClipboardPermissionResult
    { .deny }

    func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
    func scrolled(source: TerminalView, position: Double) {}
    func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
}

/// A title as a program sets it: any text at all, so it is cut to one line
/// that fits a title.
enum TerminalTitle {
    static func clean(_ text: String) -> String? {
        let plain = String(
            String.UnicodeScalarView(
                text.unicodeScalars.filter {
                    !CharacterSet.controlCharacters.contains($0) && !CharacterSet.newlines.contains($0)
                        // Marks that turn the direction of writing around.
                        && $0.properties.generalCategory != .format
                }))
        let trimmed = plain.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty ? nil : String(trimmed.prefix(80))
    }
}

/// How large the letters are: as the system's text size says until the
/// person pinches, then as they left it. One for all terminals.
@MainActor
@Observable
final class TerminalTextSize {
    static let shared = TerminalTextSize(store: .standard)
    static let range: ClosedRange<CGFloat> = 7...32
    private static let key = "FerryTerminalTextSize"

    private let store: UserDefaults
    private var chosen: CGFloat?
    /// What it was when two fingers were put down.
    @ObservationIgnored private var before: CGFloat?

    init(store: UserDefaults) {
        self.store = store
        let kept = store.double(forKey: Self.key)
        chosen = kept > 0 ? Self.clamp(kept) : nil
    }

    private static func clamp(_ size: CGFloat) -> CGFloat {
        min(max((size * 2).rounded() / 2, range.lowerBound), range.upperBound)
    }

    /// The system's: what a footnote has.
    static var standard: CGFloat { clamp(UIFont.preferredFont(forTextStyle: .footnote).pointSize) }

    var points: CGFloat { chosen ?? Self.standard }
    var isStandard: Bool { chosen == nil }

    func change(by step: CGFloat) { set(points + step) }

    func reset() {
        chosen = nil
        store.removeObject(forKey: Self.key)
    }

    func pinch(_ scale: CGFloat, ended: Bool) {
        let from = before ?? points
        before = ended ? nil : from
        let size = Self.clamp(from * scale)
        if size != points { chosen = size }
        if ended { set(points) }
    }

    private func set(_ size: CGFloat) {
        let size = Self.clamp(size)
        chosen = size
        store.set(Double(size), forKey: Self.key)
    }
}

/// Speaks what a command printed, once it is quiet: VoiceOver says nothing
/// of text that appears by itself.
@MainActor
final class TerminalSpeaker {
    private var last = ""
    private var waiting: Task<Void, Never>?

    func printed(_ surface: TerminalSurface) {
        waiting?.cancel()
        waiting = Task { [weak self, weak surface] in
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled, let self, let surface, surface.window != nil else { return }
            let now = surface.visibleText
            let new = Self.news(from: self.last, to: now)
            self.last = now
            guard !new.isEmpty else { return }
            AccessibilityNotification.Announcement(new).post()
        }
    }

    /// The lines at the end that were not there before. Of very many, the
    /// last few: the rest is on the screen to be read.
    static func news(from old: String, to new: String) -> String {
        let old = old.components(separatedBy: "\n")
        let new = new.components(separatedBy: "\n")
        // The last line is the one that is typed in. What stood above it may
        // since have moved up, and out of sight.
        let body = old.dropLast()
        var rest = new[...]
        for gone in 0...body.count where new.starts(with: body.dropFirst(gone)) {
            rest = new.dropFirst(body.count - gone)
            break
        }
        if rest.first == old.last { rest = rest.dropFirst() }
        return rest.filter { !$0.allSatisfy(\.isWhitespace) }.suffix(8).joined(separator: "\n")
    }
}
