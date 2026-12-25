import FerryCore
import Foundation
import Network
import Synchronization
import Testing
import WebKit

@testable import Ferry

/// A server on this device that counts who calls: the proof that a page
/// did, or did not, reach the network.
private final class Listener: Sendable {
    private let listener: NWListener
    private let count = Mutex(0)

    var connections: Int { count.withLock { $0 } }
    var port: UInt16 { listener.port?.rawValue ?? 0 }

    init() async throws {
        listener = try NWListener(using: .tcp, on: .any)
        let ready = AsyncStream<Void>.makeStream()
        listener.stateUpdateHandler = { state in
            if case .ready = state { ready.continuation.yield() }
            if case .failed = state { ready.continuation.finish() }
        }
        listener.newConnectionHandler = { [weak self] connection in
            self?.count.withLock { $0 += 1 }
            connection.start(queue: .global())
            // An empty picture's worth of answer, then goodbye.
            let reply = Data("HTTP/1.1 204 No Content\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".utf8)
            connection.receive(minimumIncompleteLength: 1, maximumLength: 4_096) { _, _, _, _ in
                connection.send(content: reply, completion: .contentProcessed { _ in connection.cancel() })
            }
        }
        listener.start(queue: .global())
        for await _ in ready.stream { break }
    }

    func stop() { listener.cancel() }
}

@Suite("The HTML viewer's sandbox (SPEC §22.1)", .serialized)
@MainActor
struct WebSandboxTests {
    @Test("The rules are valid, always block files, and block the network unless it is allowed")
    func rules() throws {
        func filters(_ allowRemote: Bool) throws -> [String] {
            let data = Data(WebSandbox.rules(allowRemote: allowRemote).utf8)
            let rules = try #require(try JSONSerialization.jsonObject(with: data) as? [[String: [String: String]]])
            #expect(rules.allSatisfy { $0["action"]?["type"] == "block" })
            return rules.compactMap { $0["trigger"]?["url-filter"] }
        }
        let sealed = try filters(false)
        #expect(sealed.contains("^file:"))
        #expect(sealed.contains("^https?:") && sealed.contains("^wss?:"))
        let open = try filters(true)
        #expect(open == ["^file:"], "allowing the internet never allows the device's files")
    }

    @Test("Both rule lists compile")
    func compiles() async {
        #expect(await WebSandbox.ruleList(allowRemote: false) != nil)
        #expect(await WebSandbox.ruleList(allowRemote: true) != nil)
    }

    @Test("The web view keeps nothing and runs no script until told to")
    func configuration() {
        let view = WebSandbox.webView()
        #expect(!view.configuration.websiteDataStore.isPersistent)
        #expect(!view.configuration.defaultWebpagePreferences.allowsContentJavaScript)
        #expect(!view.configuration.preferences.javaScriptCanOpenWindowsAutomatically)
    }

    @Test("The page is shown; a tapped link goes to the browser; the page may not take itself anywhere")
    func verdicts() throws {
        let site = try #require(URL(string: "https://example.com/a"))
        #expect(WebSandbox.verdict(for: URL(string: "about:blank"), tapped: false, mainFrame: true) == .show)
        #expect(WebSandbox.verdict(for: site, tapped: true, mainFrame: true) == .openOutside(site))
        #expect(WebSandbox.verdict(for: site, tapped: false, mainFrame: true) == .refuse, "a redirect or a script")
        #expect(WebSandbox.verdict(for: URL(string: "file:///etc/passwd"), tapped: true, mainFrame: true) == .refuse)
        #expect(WebSandbox.verdict(for: URL(string: "ferry://x"), tapped: true, mainFrame: true) == .refuse)
        #expect(WebSandbox.verdict(for: URL(string: "about:blank#part"), tapped: true, mainFrame: true) == .show)
        #expect(WebSandbox.verdict(for: nil, tapped: false, mainFrame: true) == .refuse)
    }

    /// Loads a page in the sandbox and waits until it has finished.
    private func load(_ html: String, scripts: Bool, remote: Bool) async -> (WKWebView, WebPreview.Coordinator) {
        let view = WebSandbox.webView()
        let coordinator = WebPreview.Coordinator()
        view.navigationDelegate = coordinator
        coordinator.show(html, scripts: scripts, remote: remote, in: view)
        await BrowseFixture.eventually("the page loads", within: .seconds(20)) { coordinator.finished > 0 }
        // Time for anything the page asked for to have been asked.
        try? await Task.sleep(for: .milliseconds(700))
        return (view, coordinator)
    }

    @Test("A page that asks the network for a picture, a style, a frame and a script's fetch reaches nothing")
    func sealed() async throws {
        let server = try await Listener()
        defer { server.stop() }
        let base = "http://127.0.0.1:\(server.port)"
        let html = """
            <html><head><link rel="stylesheet" href="\(base)/style.css"></head><body>
            <img src="\(base)/pixel.png"><iframe src="\(base)/frame.html"></iframe>
            <script src="\(base)/code.js"></script>
            <script>fetch("\(base)/fetch"); new Image().src = "\(base)/beacon"; document.title = "ran";</script>
            <p>Timetable</p></body></html>
            """
        // Scripts on: the hardest case. They run, and still reach nothing.
        let (view, coordinator) = await load(html, scripts: true, remote: false)
        #expect(coordinator.finished > 0)
        #expect(server.connections == 0, "the page reached the network")
        let title = try await view.evaluateJavaScript("document.title") as? String
        #expect(title == "ran", "the page's own script did run")
        let text = try await view.evaluateJavaScript("document.body.innerText") as? String
        #expect(text?.contains("Timetable") == true, "and the page itself is shown")
    }

    @Test("Allowed, the same page does reach the network: the test above measures something")
    func allowed() async throws {
        let server = try await Listener()
        defer { server.stop() }
        let html = "<html><body><img src=\"http://127.0.0.1:\(server.port)/pixel.png\"><p>x</p></body></html>"
        _ = await load(html, scripts: false, remote: true)
        await BrowseFixture.eventually("the picture is asked for", within: .seconds(5)) { server.connections > 0 }
        #expect(server.connections > 0)
    }

    @Test("A page cannot read a file of the device, even with the internet allowed")
    func noFiles() async throws {
        let secret = FileManager.default.temporaryDirectory.appending(path: "secret-\(UUID().uuidString).txt")
        try Data("SECRET".utf8).write(to: secret)
        defer { try? FileManager.default.removeItem(at: secret) }
        let html = """
            <html><body><iframe id="f" src="\(secret.absoluteString)"></iframe>
            <script>
            fetch("\(secret.absoluteString)").then(r => r.text()).then(t => document.title = t).catch(e => document.title = "refused");
            </script></body></html>
            """
        let (view, _) = await load(html, scripts: true, remote: true)
        let title = try await view.evaluateJavaScript("document.title") as? String
        #expect(title != "SECRET")
        let frame =
            try await view.evaluateJavaScript(
                "(function(){try{return document.getElementById('f').contentDocument.body.innerText}catch(e){return 'blocked'}})()"
            )
            as? String
        #expect(frame?.contains("SECRET") != true)
    }

    @Test("An SVG is shown as a picture: wrapped in a page that may load nothing but itself")
    func svgPage() {
        let page = SVGPage.html(for: "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>")
        #expect(page.contains("default-src 'none'"))
        #expect(page.contains("<img alt=\"\" src=\"data:image/svg+xml;base64,"))
        #expect(!page.contains("<script"), "the drawing's own markup is never part of the page")
    }

    @Test("A picture file says how many frames it has")
    func frames() {
        #expect(AnimatedFrames.count(in: PreviewContent.picture(named: "Fog.png", side: 16)) == 1)
        #expect(AnimatedFrames.count(in: Data("not a picture".utf8)) == 0)
    }
}

/// A browser that finds what the test tells it to.
private final class StubDiscovery: ServerDiscovering {
    private let continuation = Mutex<AsyncStream<[DiscoveredServer]>.Continuation?>(nil)
    private let asked = Mutex(0)

    var timesAsked: Int { asked.withLock { $0 } }

    func servers() -> AsyncStream<[DiscoveredServer]> {
        asked.withLock { $0 += 1 }
        let made = AsyncStream<[DiscoveredServer]>.makeStream()
        continuation.withLock { $0 = made.continuation }
        return made.stream
    }

    func find(_ servers: [DiscoveredServer]) {
        _ = continuation.withLock { $0?.yield(servers) }
    }
}

@Suite("Servers on the network are offered first (SPEC §8.3, §22.3)")
@MainActor
struct ServerFinderTests {
    private let attic = DiscoveredServer(name: "Attic NAS", host: "attic.local")
    private let office = DiscoveredServer(name: "Office", host: "office.local")

    @Test("Nothing is looked for until the user asks; once asked, it is remembered")
    func asksFirst() async {
        let discovery = StubDiscovery()
        let defaults = SetupDefaults.volatile()
        let model = ServerFinderModel(discovery: discovery, defaults: defaults)
        model.appear()
        #expect(model.phase == .idle)
        #expect(discovery.timesAsked == 0, "no permission question on a first visit")

        model.ask()
        #expect(model.phase == .looking)
        #expect(defaults.looksForServers)
        #expect(discovery.timesAsked == 1)
        model.ask()
        #expect(discovery.timesAsked == 1, "one browser, however often it is asked")
        model.stop()

        // The next Add Location looks by itself.
        let next = ServerFinderModel(discovery: discovery, defaults: defaults)
        next.appear()
        #expect(next.phase == .looking)
        #expect(discovery.timesAsked == 2)
        next.stop()
    }

    @Test("What is found is listed as it is found, and a server that leaves, leaves")
    func finds() async {
        let discovery = StubDiscovery()
        let model = ServerFinderModel(discovery: discovery, defaults: .volatile())
        model.ask()
        discovery.find([attic])
        await BrowseFixture.eventually("the first server shows") { model.servers == [attic] }
        discovery.find([attic, office])
        await BrowseFixture.eventually("the second server shows") { model.servers.count == 2 }
        #expect(model.phase == .found([attic, office]))
        #expect(!model.quiet)
        discovery.find([])
        await BrowseFixture.eventually("the list empties") { model.phase == .looking }
        model.stop()
    }

    @Test("Looking a while with nothing found says what may be why")
    func quiet() async {
        let model = ServerFinderModel(discovery: StubDiscovery(), defaults: .volatile())
        model.patience = .milliseconds(20)
        model.ask()
        #expect(!model.quiet)
        await BrowseFixture.eventually("the hint shows") { model.quiet }
        #expect(model.phase == .looking)
        model.stop()
    }

    @Test("A server that was found fills in the SMB form")
    func prefills() async {
        let core = PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
        let session = SetupSession(core: core, services: .preview())
        await session.start()
        let form = ConnectionFormModel(session: session, kind: .smb)
        form.use(attic)
        #expect(form.host == "attic.local")
        #expect(form.name == "Attic NAS")
    }
}
