import FerryCore
import Foundation
import Testing
import UIKit

@testable import Ferry

/// The terminal's model over the stand-in session (SPEC §8.12): what is sent
/// and when, what is asked first, and what is said when it ends. Nothing
/// here speaks SSH.
@Suite("The terminal", .serialized)
@MainActor
struct TerminalTests {
    private func opened(_ location: Int64 = 11) async throws -> TerminalModel {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        let connection: Int64 = location == 11 ? 7 : 8
        let model = TerminalModel(
            core: core,
            place: TerminalPlace(connectionId: connection, locationId: location, name: "Mac mini", folder: nil))
        model.laidOut(columns: 80, rows: 24)
        return model
    }

    /// Waits for what comes from other tasks; ends the test if it does not.
    private func until(_ what: String, _ holds: () -> Bool) async throws {
        for _ in 0..<400 {
            if holds() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        Issue.record("still not: \(what)")
        throw CancellationError()
    }

    private func type(_ text: String, in model: TerminalModel) { model.send([UInt8](text.utf8)) }

    @Test func opensShowsAndEnds() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        try await until("prompt") { model.surface.visibleText.contains("sam@mac-mini:~$") }
        type("echo hello\r", in: model)
        try await until("echo") { model.surface.visibleText.contains("\nhello") }
        type("exit 3\r", in: model)
        try await until("ended") { !model.isLive }
        #expect(model.phase == .ended(.init(status: 3)))
        // The screen stays, and nothing more is typed into it.
        #expect(model.surface.visibleText.contains("hello"))
        #expect(!model.surface.canBecomeFirstResponder)
    }

    @Test func connectAgainKeepsWhatWasThere() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        type("echo before\r", in: model)
        try await until("before") { model.surface.visibleText.contains("\nbefore") }
        type("drop\r", in: model)
        try await until("ended") { !model.isLive }
        model.connectAgain()
        try await until("open again") { model.phase == .open }
        try await until("second prompt") {
            model.surface.visibleText.components(separatedBy: "Welcome").count == 3
        }
        #expect(model.surface.visibleText.contains("before"))
        type("echo after\r", in: model)
        try await until("after") { model.surface.visibleText.contains("\nafter") }
    }

    @Test func aFloodIsShownToItsEnd() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        type("flood\rexit\r", in: model)
        try await until("ended") { !model.isLive }
        #expect(model.surface.visibleText.contains("line 2000"))
    }

    @Test func aTitleIsCutToOnePlainLine() async throws {
        #expect(TerminalTitle.clean("  make \u{1b}[31m\n all\u{202E} ") == "make [31m all")
        #expect(TerminalTitle.clean(" \u{7} ") == nil)
        #expect(TerminalTitle.clean(String(repeating: "x", count: 500))?.count == 80)
        let model = try await opened()
        try await until("open") { model.phase == .open }
        type("title Building\r", in: model)
        try await until("title") { model.title == "Building" }
        type("title\r", in: model)
        try await until("its own name") { model.title == "Mac mini" }
    }

    // MARK: Pasting

    @Test func severalLinesAreShownFirst() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        model.paste("echo one\necho two\n")
        #expect(model.question == .paste("echo one\necho two\n"))
        try await Task.sleep(for: .milliseconds(100))
        #expect(!model.surface.visibleText.contains("one"))
        model.pasteNow("echo one\necho two\n")
        try await until("pasted") { model.surface.visibleText.contains("\ntwo") }
    }

    /// One line is not carried out by a line end that came along unseen.
    @Test func oneLineGoesWithoutItsEnd() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        model.paste("echo one\n")
        #expect(model.question == nil)
        try await until("typed") { model.surface.visibleText.contains("$ echo one") }
        try await Task.sleep(for: .milliseconds(100))
        #expect(!model.surface.visibleText.contains("\none"))
    }

    @Test func aProgramThatKnowsPastedTextIsGivenIt() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        type("brackets\r", in: model)
        try await until("brackets") { model.surface.terminalStateSnapshot().bracketedPasteMode }
        model.paste("a\nb")
        #expect(model.question == nil)
    }

    // MARK: What a program asks

    @Test func theClipboardIsChangedOnlyWithAYes() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        UIPasteboard.general.string = "mine"
        type("copy theirs\r", in: model)
        try await until("asked") { model.question == .clipboard("theirs") }
        #expect(UIPasteboard.general.string == "mine")
        model.answerClipboard("theirs", allow: false)
        #expect(UIPasteboard.general.string == "mine")
        // Refused once, it is not asked again and again.
        type("copy more\recho done\r", in: model)
        try await until("done") { model.surface.visibleText.contains("\ndone") }
        #expect(model.question == nil)
        #expect(UIPasteboard.general.string == "mine")
    }

    @Test func theClipboardCannotBeRead() async throws {
        let model = try await opened()
        #expect(model.clipboardRead(source: model.surface) == nil)
        #expect(model.kittyClipboardCapabilities(source: model.surface).isEmpty)
    }

    @Test(arguments: [
        ("https://example.com/a", true), ("mailto:sam@example.com", true), ("tel:112", false),
        ("file:///etc/passwd", false), ("ferry://open", false), ("shortcuts://run-shortcut?name=x", false),
    ])
    func onlyTheWebAndMailAreOpened(link: String, asked: Bool) async throws {
        let model = try await opened()
        model.requestOpenLink(
            source: model.surface, request: .init(link: link, params: [:], isExplicit: true))
        #expect((model.question != nil) == asked)
    }

    // MARK: Keys

    @Test func controlIsForOneKeyUnlessItIsLocked() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        model.tapControl(twice: false)
        #expect(model.control == .once)
        model.type("a")
        try await until("^A") { model.surface.visibleText.contains("^A") }
        try await until("off") { model.control == .off }
        model.tapControl(twice: false)
        model.tapControl(twice: true)
        #expect(model.control == .locked)
        model.type("b")
        model.type("e")
        try await until("^B^E") { model.surface.visibleText.contains("^B^E") }
        #expect(model.control == .locked)
        model.tapControl(twice: false)
        #expect(model.control == .off)
    }

    // MARK: mosh, tmux, a plain shell

    private func store(_ name: String) throws -> UserDefaults {
        let store = try #require(UserDefaults(suiteName: "ferry.tests.\(name)"))
        store.removePersistentDomain(forName: "ferry.tests.\(name)")
        return store
    }

    /// Why the computer's terminal is a plain shell: said once for a
    /// connection, and each time where the person chose mosh or tmux.
    @Test func whatIsMissingIsSaidOnceWhereNothingWasChosen() async throws {
        let store = try store("without")
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        func open(_ chosen: SshTerminal = .automatic) async throws -> TerminalModel {
            let model = TerminalModel(
                core: core, place: TerminalPlace(connectionId: 7, locationId: 11, name: "Mac mini", folder: nil),
                chosen: chosen, store: store)
            model.laidOut(columns: 80, rows: 24)
            try await until("open") { model.phase == .open && model.carrier != nil }
            return model
        }
        let codes = ["terminal.mosh.missing", SshCode.noTmux]
        let first = try await open()
        #expect(first.note == .without(codes) && first.carrier == "SSH")
        for code in codes { #expect(errorWords(code: code) != nil) }
        #expect(try await open().note == nil, "said a second time")
        #expect(try await open(.tmux).note == .without(codes))
    }

    private func studio(_ core: PreviewCore, _ start: TerminalStart = .goOn, folder: String? = nil) throws
        -> TerminalModel
    {
        let model = TerminalModel(
            core: core, place: TerminalPlace(connectionId: 30, locationId: 31, name: "Studio", folder: folder),
            start: start, store: try store("studio"))
        model.laidOut(columns: 80, rows: 24)
        return model
    }

    @Test func aTerminalGoesOnWithTheSessionThatWasLeft() async throws {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        let model = try studio(core)
        try await until("the session") { model.surface.visibleText.contains("step 41 of 96") }
        #expect(model.carrier == "tmux · build")
        #expect(model.surface.scrollsAtComputer)
        #expect(model.surface.terminalInputStateSnapshot()?.isAlternateBuffer == true)
        model.surface.scrolls?(12)
        try await until("scrolled") { model.surface.visibleText.contains("12 lines back") }

        type("drop\r", in: model)
        try await until("trying") { if case .reconnecting(_, true) = model.phase { true } else { false } }
        #expect(model.isLive && model.isOpen)
        try await until("back") { model.phase == .open }
        type("away\r", in: model)
        try await until("waits") { if case .reconnecting(_, false) = model.phase { true } else { false } }
        model.connectNow()
        try await until("back") { model.phase == .open }

        // Closed here it goes on, and is gone back to.
        type("echo kept\r", in: model)
        try await until("kept") { model.surface.visibleText.contains("\nkept") }
        model.end()
        let again = try studio(core)
        try await until("what was there") { again.surface.visibleText.contains("\nkept") }
        again.end()
    }

    @Test func sessionsAreSwitchedMadeLeftAndEnded() async throws {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        let model = try studio(core)
        try await until("open") { model.carrier == "tmux · build" && model.phase == .open }
        let listed = try await model.sessions()
        #expect(Set(listed.map(\.name)) == ["build", "logs"])
        let logs = try #require(listed.first { $0.name == "logs" })
        #expect(logs.openElsewhere && !logs.shownHere)
        model.switchTo(logs.key)
        try await until("switched") { model.carrier == "tmux · logs" }
        #expect(model.details.session?.fits == false, "it keeps the size it has elsewhere")
        model.fit(true)
        try await until("fits") { model.details.session?.fits == true }
        model.newSession()
        try await until("new") { model.carrier == "tmux · ferry" }
        type("detach\r", in: model)
        try await until("left") { !model.isLive }
        guard case .ended(let left) = model.phase else { return }
        #expect(left.leftRunning && TerminalEndWords(left).headline.key == "You left the session.")
        model.connectAgain()
        try await until("back in it") { model.carrier == "tmux · ferry" && model.phase == .open }
        model.endShownSession()
        try await until("ended") { !model.isLive }
        // It has ended, so Connect Again does not look for it.
        model.connectAgain()
        try await until("a new one") { model.carrier == "tmux · ferry" && model.phase == .open }
        #expect(model.note != .said("terminal.tmux.was-gone"))
        model.switchTo("no-such")
        try await until("said") { model.problem?.error?.code == "terminal.tmux.gone" }
        model.end()
    }

    @Test func aSessionThatIsGoneIsReplacedAndSaidSo() async throws {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        let model = try studio(core, .session(key: "77.1"))
        try await until("said") { model.note == .said("terminal.tmux.was-gone") }
        #expect(model.carrier == "tmux · ferry")
        #expect(model.details.notice == nil, "it would be said again")
        let here = try studio(core, .inFolder, folder: "Projects/site")
        try await until("the folder's") { here.carrier == "tmux · ferry-site" }
        model.end()
        here.end()
    }

    // MARK: How it ends

    @Test func eachEndingHasWordsOfItsOwn() {
        func words(_ ending: TerminalModel.Ending) -> String { TerminalEndWords(ending).headline.key }
        let lost = PreviewSetup.error(.unreachable, "store.unreachable")
        #expect(words(.init(status: 0)) == "The shell ended.")
        #expect(words(.init(error: lost)) == "The connection to the computer was lost.")
        #expect(words(.init(error: lost, whileAway: true)) == "The connection ended while Ferry was in the background.")
        #expect(words(.init(byPerson: true)) == "You closed the connection.")
        #expect(
            words(.init(error: PreviewSetup.error(.auth, SshCode.hostKeyChanged)))
                == "This computer shows another fingerprint than before.")
    }

    @Test func aComputerWithAnotherKeyOpensNothing() async throws {
        let model = try await opened(12)
        try await until("ended") { !model.isLive }
        guard case .ended(let ending) = model.phase else { return }
        #expect(ending.error?.code == SshCode.hostKeyChanged)
    }

    @Test func iOSEndingItWhileAwayIsSaidSo() async throws {
        let model = try await opened()
        try await until("open") { model.phase == .open }
        model.appStopped()
        type("drop\r", in: model)
        try await until("ended") { !model.isLive }
        guard case .ended(let ending) = model.phase else { return }
        #expect(ending.whileAway)
    }

    @Test func silenceIsToldInSeconds() {
        let since = Date(timeIntervalSince1970: 1000)
        #expect(
            TerminalQuietLine.silence(since: since, now: since.addingTimeInterval(12))
                == "No word from the computer for 12 seconds")
    }

    // MARK: The window's terminals

    private func keeper() async throws -> (TerminalKeeper, PaneDeck, LocationRecord, LocationRecord) {
        let core = PreviewCore(setup: PreviewSetup(scenario: .ssh, delay: .zero))
        let deck = PaneDeck()
        let keeper = TerminalKeeper(core: core, deck: deck)
        let locations = try await core.locations()
        keeper.learn(locations, try await core.connections())
        return (
            keeper, deck, try #require(locations.first { $0.id == 11 }), try #require(locations.first { $0.id == 2 })
        )
    }

    @Test func onlyAComputerOverSSHHasATerminal() async throws {
        let (keeper, _, mac, nas) = try await keeper()
        #expect(keeper.hasTerminal(mac.id) && !keeper.hasTerminal(nas.id))
        #expect(!keeper.hasTerminal(3), "the inside of a vault")
    }

    @Test func goingBackLeavesItRunningAndOpenLeadsBack() async throws {
        let (keeper, deck, mac, _) = try await keeper()
        keeper.open(mac, in: deck.main)
        let first = try #require(keeper.terminals.first)
        #expect(deck.main.path == [.terminal(first.id)])
        // Shown in one pane, the other gets one of its own.
        keeper.open(mac, in: deck.second)
        #expect(keeper.terminals.count == 2)
        deck.main.path = []
        keeper.sweep()
        #expect(keeper[first.id] === first)
        keeper.open(mac, in: deck.main)
        #expect(deck.main.path == [.terminal(first.id)])
        #expect(keeper.terminals.count == 2)
        keeper.close(first)
        #expect(deck.main.path.isEmpty && keeper[first.id] == nil && !first.isLive)
    }

    @Test func openTerminalHereStartsInTheFolder() async throws {
        let (keeper, deck, mac, _) = try await keeper()
        deck.main.show(FolderRef(locationId: mac.id, path: "Drawings", locationName: mac.name))
        keeper.start(mac, .inFolder, folder: "Drawings", in: deck.main)
        #expect(keeper.terminals.first?.place.folder == "Drawings")
        // Above the folder it was opened from, and no part of what a window
        // remembers.
        #expect(deck.main.current?.path == "Drawings")
    }

    @Test func aRemovedConnectionTakesItsTerminalsWithIt() async throws {
        let (keeper, deck, mac, _) = try await keeper()
        keeper.open(mac, in: deck.main)
        keeper.learn([], [])
        #expect(keeper.terminals.isEmpty && deck.main.path.isEmpty)
    }

    // MARK: Text size and VoiceOver

    @Test func theTextSizeIsTheSystemsUntilItIsChosen() throws {
        let store = try #require(UserDefaults(suiteName: "ferry.tests.terminal"))
        store.removePersistentDomain(forName: "ferry.tests.terminal")
        let size = TerminalTextSize(store: store)
        #expect(size.isStandard && size.points == TerminalTextSize.standard)
        size.pinch(2, ended: false)
        size.pinch(2, ended: true)
        #expect(size.points == min(TerminalTextSize.standard * 2, TerminalTextSize.range.upperBound))
        #expect(TerminalTextSize(store: store).points == size.points)
        size.pinch(100, ended: true)
        #expect(size.points == TerminalTextSize.range.upperBound)
        size.reset()
        #expect(TerminalTextSize(store: store).isStandard)
    }

    @Test func voiceOverHearsWhatIsNew() {
        #expect(TerminalSpeaker.news(from: "a\n$ ", to: "a\n$ ls\nb\nc\n$ ") == "$ ls\nb\nc\n$ ")
        #expect(TerminalSpeaker.news(from: "a\nb", to: "a\nb\nc") == "c")
        #expect(TerminalSpeaker.news(from: "a", to: "a").isEmpty)
    }

    /// Each colour can be read on its own background: 3 to 1 at least, as
    /// large text and pictures need, but for the two that are background.
    @Test func thePaletteCanBeRead() {
        func luminance(_ hex: UInt32) -> Double {
            func part(_ shift: UInt32) -> Double {
                let value = Double((hex >> shift) & 0xFF) / 255
                return value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        }
        func contrast(_ one: UInt32, _ other: UInt32) -> Double {
            let (a, b) = (luminance(one), luminance(other))
            return (max(a, b) + 0.05) / (min(a, b) + 0.05)
        }
        for (index, hex) in TerminalPalette.light.enumerated() {
            #expect(contrast(hex, 0xFFFFFF) >= 3, "light \(index)")
        }
        for (index, hex) in TerminalPalette.dark.enumerated() where index != 0 {
            #expect(contrast(hex, 0x000000) >= 3, "dark \(index)")
        }
    }
}
