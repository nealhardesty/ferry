import AVKit
import SwiftUI
import Testing
import UIKit

@testable import Ferry

/// The pager of the viewer: what it keeps, and what its pages are told.
@MainActor
@Suite("Files a swipe apart", .serialized)
struct ViewerPagerTests {
    @Observable
    final class Log {
        var index = 0
        var isHeld = false
        /// Something else in the viewer, as its bars.
        var changes = 0
        @ObservationIgnored var here: [Int] = []
        @ObservationIgnored let tokens = NSHashTable<Token>.weakObjects()
    }

    final class Token {}

    struct Page: View {
        let number: Int
        let changes: Int
        let log: Log
        @State private var token = Token()
        @State private var text = ""
        @FocusState private var isTyping: Bool

        var body: some View {
            TextField("", text: $text)
                .focused($isTyping)
                .onAppear {
                    log.here.append(number)
                    log.tokens.add(token)
                    isTyping = true
                }
                .onDisappear { log.here.removeAll { $0 == number } }
        }
    }

    struct Pages: View {
        @Bindable var log: Log
        var animated = false
        var body: some View {
            let changes = log.changes
            ViewerPager(count: 100, index: $log.index, animated: animated, isHeld: log.isHeld) { number in
                Page(number: number, changes: changes, log: log)
            }
        }
    }

    private func show(_ log: Log, animated: Bool = false) throws -> UIWindow {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 700)
        window.rootViewController = UIHostingController(rootView: Pages(log: log, animated: animated))
        window.isHidden = false
        window.layoutIfNeeded()
        return window
    }

    private func until(_ what: String, _ holds: () -> Bool) async throws {
        for _ in 0..<150 where !holds() { try await Task.sleep(for: .milliseconds(20)) }
        #expect(holds(), "\(what)")
    }

    /// Each page takes the keyboard's focus as it comes, which hung the
    /// system's own pager (SPEC §27, 2026-12-30).
    @Test("Through a hundred files, a few are held, and the ones left are told")
    func hundred() async throws {
        let log = Log()
        let window = try show(log)
        try await until("the first page") { log.here == [0] }
        for index in 1..<100 {
            log.index = index
            try await until("page \(index): \(log.here)") { log.here == [index] }
        }
        #expect(log.tokens.allObjects.count <= 5, "\(log.tokens.allObjects.count) pages are held")
        window.isHidden = true
    }

    @Test("Asked for many files at once, it ends at the last")
    func hurried() async throws {
        let log = Log()
        let window = try show(log)
        for index in 1..<40 {
            log.index = index
            if index % 7 == 0 { try await Task.sleep(for: .milliseconds(5)) }
        }
        try await until("at the last: \(log.here)") { log.here == [39] && log.index == 39 }
        window.isHidden = true
    }

    @Test("No swipe leaves unsaved text, and every swipe does again when it is saved")
    func held() async throws {
        let log = Log()
        let window = try show(log)
        try await until("the first page") { log.here == [0] }
        let scroll = try pages(in: window)
        #expect(scroll.isScrollEnabled)
        log.isHeld = true
        try await until("it is held") { !scroll.isScrollEnabled }
        log.isHeld = false
        try await until("it is free") { scroll.isScrollEnabled }
        window.isHidden = true
    }

    // MARK: Something is asked for while a page turns

    private func pages(in window: UIWindow) throws -> PagesScroll { try #require(PageSwipe.row(in: window)) }

    @Test(
        "A file asked for while a page turns comes when that has landed", arguments: [0.1, 0.4, 0.6, 0.9], [1, 10])
    func asked(at part: CGFloat, further: Int) async throws {
        let log = Log()
        log.index = 5
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [5] }
        try await Task.sleep(for: .milliseconds(200))
        let scroll = try pages(in: window)
        for round in 1...3 {
            let next = log.index + 1
            try await PageSwipe.move(scroll, to: part)
            let to = next + further
            log.index = to
            #expect(!scroll.isOnPage)
            try await PageSwipe.move(scroll, from: part)
            #expect(scroll.isOnPage && log.here.contains(next), "round \(round): \(log.here)")
            try await until("round \(round): \(log.here), \(log.index)") { log.here == [to] && log.index == to }
            try await Task.sleep(for: .milliseconds(150))
        }
        window.isHidden = true
    }

    /// The system's own pager lost count here and ended the app later
    /// (SPEC §27, 2026-12-30).
    @Test("Another size within a swipe leaves one page, whole, at once", arguments: [0.1, 0.3, 0.45, 0.55, 0.7, 0.9])
    func turned(at part: CGFloat) async throws {
        let log = Log()
        log.index = 20
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [20] }
        try await Task.sleep(for: .milliseconds(200))
        let scroll = try pages(in: window)
        for round in 0..<6 {
            let start = log.index
            try await PageSwipe.move(scroll, to: part)
            window.frame.size =
                round.isMultiple(of: 2) ? CGSize(width: 700, height: 390) : CGSize(width: 390, height: 700)
            window.layoutIfNeeded()
            #expect(scroll.bounds.width == window.bounds.width && scroll.isOnPage, "round \(round)")
            try await until(
                "round \(round) from \(start): \(log.here), \(log.index), \(scroll.contentOffset.x) of \(scroll.bounds.width), \(scroll.subviews.map(\.frame.minX))"
            ) {
                log.here == [log.index] && log.index == (part < 0.5 ? start : start + 1)
            }
            try await Task.sleep(for: .milliseconds(120))
        }
        // It still turns.
        let start = log.index
        try await PageSwipe.move(scroll)
        try await until(
            "the next after \(start): \(log.here), \(log.index), \(scroll.contentOffset.x) of \(scroll.bounds.width), \(scroll.subviews.map(\.frame.minX))"
        ) { log.here == [start + 1] && log.index == start + 1 }
        window.isHidden = true
    }

    /// The pages move first and the index follows: what the viewer changes
    /// in between, as its bars, does not bring the old file back.
    @Test("A file that a swipe has brought stays, whatever changes in the viewer")
    func stays() async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [0] }
        try await Task.sleep(for: .milliseconds(200))
        let scroll = try pages(in: window)
        for part in 0..<8 {
            try await PageSwipe.move(scroll, from: CGFloat(part) / 8, to: CGFloat(part + 1) / 8)
            log.changes += 1
        }
        for _ in 0..<20 {
            log.changes += 1
            try await Task.sleep(for: .milliseconds(16))
        }
        try await until("the next file: \(log.here), \(log.index)") { log.here == [1] && log.index == 1 }
        window.isHidden = true
    }

    @Test("A file asked for slides in, and comes also when the size changes meanwhile", arguments: [1, 30])
    func slides(to index: Int) async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [0] }
        try await Task.sleep(for: .milliseconds(200))
        let scroll = try pages(in: window)
        log.index = index
        try await until("it slides") { !scroll.isOnPage }
        window.frame.size = CGSize(width: 700, height: 390)
        window.layoutIfNeeded()
        #expect(scroll.isOnPage)
        try await until("it is there: \(log.here), \(log.index)") { log.here == [index] && log.index == index }
        log.index = 0
        try await until("and back: \(log.here), \(log.index)") { log.here == [0] && log.index == 0 }
        window.isHidden = true
    }

    @Test("A swipe that comes to nothing does not hold the pages")
    func dropped() async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [0] }
        let scroll = try pages(in: window)
        scroll.delegate?.scrollViewWillBeginDragging?(scroll)
        log.index = 7
        try await until("it goes on: \(log.here)") { log.here == [7] && log.index == 7 }
        window.isHidden = true
    }

    /// Swipes faster than the pages come to rest.
    @Test("Every page is there for a swipe right after another")
    func quick() async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [0] }
        try await Task.sleep(for: .milliseconds(200))
        let scroll = try pages(in: window)
        for place in 1...70 {
            scroll.delegate?.scrollViewWillBeginDragging?(scroll)
            scroll.contentOffset.x += scroll.bounds.width
            #expect(scroll.subviews.contains { $0.frame.minX == scroll.bounds.minX }, "nothing at \(place)")
            #expect(scroll.subviews.count <= 6)
            if place.isMultiple(of: 7) { try await Task.sleep(for: .milliseconds(200)) }
        }
        try await until("at the last: \(log.here), \(log.index)") { log.here == [70] && log.index == 70 }
        window.isHidden = true
    }

    @Test("The three-finger swipe of VoiceOver turns, and finds only the page on screen")
    func spoken() async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here == [0] }
        try await Task.sleep(for: .milliseconds(200))
        let scroll = try pages(in: window)
        #expect(!scroll.accessibilityScroll(.right))
        #expect(scroll.accessibilityScroll(.left))
        try await until("the next file: \(log.here), \(log.index)") { log.here == [1] && log.index == 1 }
        #expect(scroll.subviews.filter { !$0.accessibilityElementsHidden }.count == 1)
        log.isHeld = true
        try await until("it is held") { !scroll.isScrollEnabled }
        #expect(!scroll.accessibilityScroll(.left))
        window.isHidden = true
    }

    private final class Sheets: PageRowSource {
        var restedAt: [Int] = []
        func page(at index: Int) -> UIView { UIView() }
        func dropped(at index: Int) {}
        func move(at index: Int, in isIn: Bool, by act: () -> Void) { act() }
        func rested(at index: Int) { restedAt.append(index) }
        func words(at index: Int) -> String { "\(index)" }
    }

    @Test("Of a row within a row the inner one has the finger, and keeps it at its ends")
    func nested() async throws {
        let (outer, inner) = (Sheets(), Sheets())
        let (files, pages) = (
            PageRow(count: 3, at: 0, keepsNeighbors: true), PageRow(count: 2, at: 0, keepsNeighbors: true)
        )
        files.source = outer
        pages.source = inner
        files.frame = CGRect(x: 0, y: 0, width: 300, height: 500)
        files.layoutIfNeeded()
        let first = try #require(files.page(at: 0))
        pages.frame = CGRect(x: 0, y: 100, width: 300, height: 400)
        first.addSubview(pages)
        pages.layoutIfNeeded()
        #expect(files.scroll.inner(at: CGPoint(x: 150, y: 300)) === pages.scroll)
        #expect(files.scroll.inner(at: CGPoint(x: 150, y: 50)) == nil)
        #expect(pages.scroll.inner(at: CGPoint(x: 150, y: 100)) == nil)
        // A screen reader is not handed on to the next file either.
        #expect(pages.scroll.accessibilityScroll(.left))
        try await until("the inner row's second page") { pages.shown == 1 && inner.restedAt.last == 1 }
        #expect(pages.scroll.accessibilityScroll(.left) && pages.shown == 1)
        #expect(files.scroll.accessibilityScroll(.right) == false)
        #expect(files.shown == 0 && outer.restedAt.allSatisfy { $0 == 0 })
    }

    @Observable
    final class Place {
        var index = 0
    }

    /// A sound, then a page with nothing on it.
    struct Sounds: View {
        @Bindable var place: Place
        let context: ViewerContext
        let services: BrowseServices

        var body: some View {
            ViewerPager(count: 2, index: $place.index, animated: true, isHeld: false) { number in
                Group {
                    if number == 0 { MediaViewer(context: context) } else { Color.clear }
                }
                .environment(services)
                .environment(ViewerChrome())
            }
        }
    }

    @Test("What plays stops when its page is left")
    func playing() async throws {
        let core = BrowseFixture.core()
        let services = BrowseServices(core: core, lastPlace: nil)
        let item = try await BrowseFixture.item(core, 1, "Music/Harbour bell.wav")
        let place = Place()
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(
            rootView: Sounds(
                place: place, context: ViewerContext(item: item, file: nil, editing: false), services: services))
        window.isHidden = false
        func found(in controller: UIViewController?) -> AVPlayer? {
            (controller as? AVPlayerViewController)?.player
                ?? controller?.children.lazy.compactMap { found(in: $0) }.first
        }
        try await until("the player") { found(in: window.rootViewController)?.currentItem != nil }
        let player = try #require(found(in: window.rootViewController))
        player.isMuted = true
        player.play()
        #expect(player.rate > 0)
        place.index = 1
        try await until("it is still") { player.rate == 0 && player.currentItem == nil }
        window.isHidden = true
    }

    /// Sound in the background is declared for Read Aloud and nothing else.
    @Test("What plays stops when Ferry is left")
    func leaving() async throws {
        let core = BrowseFixture.core()
        let session = PlaybackSession(
            item: try await BrowseFixture.item(core, 1, "Music/Harbour bell.wav"), core: core)
        await session.open()
        session.player.isMuted = true
        session.player.play()
        #expect(session.player.rate > 0)
        NotificationCenter.default.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        try await until("it is still") { session.player.rate == 0 }
        #expect(!PlaybackSession.isAnyPlaying)
        await session.close()
    }
}
