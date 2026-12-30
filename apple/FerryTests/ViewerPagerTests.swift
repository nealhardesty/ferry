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
        let found = try #require(pager(in: window.rootViewController))
        #expect(found.dataSource != nil)
        log.isHeld = true
        try await until("it is held") { found.dataSource == nil }
        log.isHeld = false
        try await until("it is free") { found.dataSource != nil }
        window.isHidden = true
    }

    // MARK: Something is asked for while a page turns

    private func pager(in controller: UIViewController?) -> UIPageViewController? {
        (controller as? UIPageViewController)
            ?? controller?.children.lazy.compactMap { pager(in: $0) }.first
    }

    /// The system ends the app when its turner is given a page while it
    /// brings another (SPEC §27, 2026-12-30).
    @Test(
        "A file asked for while a page turns comes when that has landed",
        arguments: [30, 60, 90, 120, 150])
    func asked(after wait: Int) async throws {
        let log = Log()
        log.index = 5
        let window = try show(log, animated: true)
        try await until("the first page") { log.here.contains(5) }
        try await Task.sleep(for: .milliseconds(200))
        let system = try #require(pager(in: window.rootViewController))
        for round in 1...3 {
            let turn = try #require(PageTurn(system))
            try await Task.sleep(for: .milliseconds(wait))
            let to = log.index + 10
            log.index = to
            #expect(try await turn.landsUndisturbed() == true)
            try await until("round \(round): \(log.here), \(log.index)") { log.here == [to] && log.index == to }
            try await Task.sleep(for: .milliseconds(150))
        }
        window.isHidden = true
    }

    /// The pages move first and the index follows: what the viewer changes
    /// in between, as its bars, does not bring the old file back.
    @Test("A file that a swipe has brought stays, whatever changes in the viewer")
    func stays() async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here.contains(0) }
        try await Task.sleep(for: .milliseconds(200))
        let system = try #require(pager(in: window.rootViewController))
        _ = try #require(PageTurn(system))
        for _ in 0..<40 {
            log.changes += 1
            try await Task.sleep(for: .milliseconds(16))
        }
        system.delegate?.pageViewController?(
            system, didFinishAnimating: true, previousViewControllers: [], transitionCompleted: true)
        try await until("the next file: \(log.here), \(log.index)") { log.here == [1] && log.index == 1 }
        window.isHidden = true
    }

    @Test("A swipe that ends without a word does not hold the pages")
    func dropped() async throws {
        let log = Log()
        let window = try show(log, animated: true)
        try await until("the first page") { log.here.contains(0) }
        let system = try #require(pager(in: window.rootViewController))
        system.delegate?.pageViewController?(system, willTransitionTo: [])
        log.index = 7
        try await until("it goes on: \(log.here)") { log.here == [7] }
        window.isHidden = true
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
}
