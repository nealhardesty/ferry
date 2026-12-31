import SwiftUI
import WebKit

/// Markdown (SPEC §22.1): rendered to HTML and shown in a web view with
/// scripts off; the source and the editor are one tap away.
struct MarkdownViewer: View {
    let context: ViewerContext

    var body: some View {
        EditorHost(context: context) { model in
            EditorView(model: model, hasPreview: true) { text in
                WebPreview(html: MarkdownHTML.page(text, title: context.item.name), scripts: false)
                    .accessibilityIdentifier("viewer.markdown.preview")
            }
        }
    }
}

/// HTML (SPEC §22.1): a web view with scripts off and nothing fetched from
/// the network. Two switches turn each on, for this file, this time; scripts
/// bring the internet with them (`PageMay`).
struct HTMLViewer: View {
    let context: ViewerContext
    @State private var may = PageMay()

    var body: some View {
        EditorHost(context: context) { model in
            EditorView(model: model, hasPreview: true) { text in
                WebPreview(html: text, scripts: may.scripts, remote: may.internet)
                    // Named here, before the switches join it: an identifier
                    // after them would be given to them too.
                    .accessibilityIdentifier("viewer.html.preview")
                    .safeAreaInset(edge: .top, spacing: 0) {
                        VStack(spacing: 6) {
                            Toggle("Allow scripts in this file", isOn: $may.scripts)
                                .accessibilityIdentifier("viewer.html.scripts")
                            Toggle("Load pictures and styles from the internet", isOn: $may.internet)
                                .accessibilityIdentifier("viewer.html.remote")
                        }
                        .font(.subheadline)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                        .background(.bar)
                    }
            }
        }
    }
}

/// What a page may do. No rule WebKit takes keeps a script from sending by
/// WebRTC (SPEC §27, 2026-12-31), so a page never runs one while the
/// internet is said to be off: each switch moves the other.
struct PageMay: Equatable {
    var scripts = false { didSet { if scripts, !internet { internet = true } } }
    var internet = false { didSet { if !internet, scripts { scripts = false } } }
}

/// The fence round a page shown from a file (SPEC §22.1).
///
/// A page is handed over as text with no address of its own, so:
///
/// - **No files.** It has no file address to be relative to, and every
///   `file:` load is blocked besides. A page cannot read the device.
/// - **No network** unless the user allows it: a content rule list blocks
///   every `http`, `https`, `ws` and `wss` load, whether a picture in the
///   markup or a request a script makes. A script could still send by
///   WebRTC, which the list does not see, so none runs without the network.
/// - **Nothing kept.** Cookies and storage live in memory and go with the
///   view.
/// - **Nowhere to go.** A tapped link opens in the browser; any other move
///   away from the page is refused.
enum WebSandbox {
    /// The rules, in WebKit's content-blocker form.
    static func rules(allowRemote: Bool) -> String {
        var blocked = ["^file:"]
        if !allowRemote { blocked += ["^https?:", "^wss?:", "^ftp:"] }
        let rules = blocked.map { #"{"trigger":{"url-filter":"\#($0)"},"action":{"type":"block"}}"# }
        return "[" + rules.joined(separator: ",") + "]"
    }

    /// The compiled rules. WebKit keeps them by name, so each is compiled once.
    @MainActor
    static func ruleList(allowRemote: Bool) async -> WKContentRuleList? {
        let name = allowRemote ? "ferry.sandbox.remote" : "ferry.sandbox.sealed"
        return try? await WKContentRuleListStore.default().compileContentRuleList(
            forIdentifier: name, encodedContentRuleList: rules(allowRemote: allowRemote))
    }

    /// A web view inside the fence. Scripts are set for each navigation.
    @MainActor
    static func webView() -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        configuration.allowsAirPlayForMediaPlayback = false
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.allowsLinkPreview = false
        return view
    }

    /// What to do with a navigation the page asks for.
    enum Verdict: Equatable {
        /// The page itself, as handed over.
        case show
        /// A link the user tapped: hand it to the browser.
        case openOutside(URL)
        case refuse
    }

    static func verdict(for url: URL?, tapped: Bool, mainFrame: Bool) -> Verdict {
        guard let url else { return .refuse }
        let scheme = url.scheme?.lowercased() ?? ""
        if scheme == "about" { return .show }
        if tapped {
            // A place in the page itself.
            if url.fragment != nil, url.absoluteString.hasPrefix("about:blank") { return .show }
            return ["http", "https", "mailto"].contains(scheme) ? .openOutside(url) : .refuse
        }
        // A frame inside the page is a load like any other: the rule list
        // decides. The page itself may not be taken anywhere else.
        return mainFrame ? .refuse : .show
    }
}

/// A web view that shows a page handed to it and goes nowhere else
/// (`WebSandbox`).
struct WebPreview: UIViewRepresentable {
    let html: String
    let scripts: Bool
    /// Whether the page may load from the network. Rendered Markdown never
    /// asks; an HTML file may be allowed to.
    var remote = false

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> WKWebView {
        let view = WebSandbox.webView()
        view.navigationDelegate = context.coordinator
        view.isOpaque = false
        view.backgroundColor = .systemBackground
        context.coordinator.show(html, scripts: scripts, remote: remote, in: view)
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        let coordinator = context.coordinator
        if coordinator.shown != html || coordinator.asked != scripts || coordinator.remote != remote {
            coordinator.show(html, scripts: scripts, remote: remote, in: view)
        }
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate {
        private(set) var shown: String?
        /// Whether the page's scripts run: only with the network (`PageMay`).
        private(set) var scripts = false
        private(set) var asked = false
        private(set) var remote = false
        private var loading: Task<Void, Never>?
        /// Counted up each time a page has finished loading: for tests.
        private(set) var finished = 0

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation?) {
            finished += 1
        }

        /// Shows the page once its rules are in force: never before, so
        /// nothing slips out while they compile. If they cannot be made, the
        /// page is shown with scripts off and no address to load from.
        func show(_ html: String, scripts: Bool, remote: Bool, in view: WKWebView) {
            shown = html
            asked = scripts
            self.scripts = scripts && remote
            self.remote = remote
            loading?.cancel()
            loading = Task { [weak view] in
                let rules = await WebSandbox.ruleList(allowRemote: remote)
                guard !Task.isCancelled, let view else { return }
                let controller = view.configuration.userContentController
                controller.removeAllContentRuleLists()
                if let rules {
                    controller.add(rules)
                } else {
                    self.scripts = false
                }
                view.loadHTMLString(html, baseURL: nil)
            }
        }

        func webView(
            _ webView: WKWebView, decidePolicyFor action: WKNavigationAction, preferences: WKWebpagePreferences
        ) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
            preferences.allowsContentJavaScript = scripts
            let verdict = WebSandbox.verdict(
                for: action.request.url, tapped: action.navigationType == .linkActivated,
                mainFrame: action.targetFrame?.isMainFrame ?? true)
            switch verdict {
            case .show:
                return (.allow, preferences)
            case .openOutside(let url):
                await UIApplication.shared.open(url)
                return (.cancel, preferences)
            case .refuse:
                return (.cancel, preferences)
            }
        }
    }
}
