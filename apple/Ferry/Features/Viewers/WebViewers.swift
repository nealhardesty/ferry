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

/// HTML (SPEC §22.1): a web view with scripts off. A switch turns them on
/// for this file, this time.
struct HTMLViewer: View {
    let context: ViewerContext
    @State private var scripts = false

    var body: some View {
        EditorHost(context: context) { model in
            EditorView(model: model, hasPreview: true) { text in
                WebPreview(html: text, scripts: scripts)
                    .safeAreaInset(edge: .top, spacing: 0) {
                        Toggle("Allow scripts in this file", isOn: $scripts)
                            .font(.subheadline)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 8)
                            .background(.bar)
                            .accessibilityIdentifier("viewer.html.scripts")
                    }
                    .accessibilityIdentifier("viewer.html.preview")
            }
        }
    }
}

/// A web view that shows a page handed to it and goes nowhere else: links
/// open in the browser, and nothing is loaded from the network on the
/// page's behalf beyond what the page itself asks for with scripts on.
struct WebPreview: UIViewRepresentable {
    let html: String
    let scripts: Bool

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = scripts
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = context.coordinator
        view.isOpaque = false
        view.backgroundColor = .systemBackground
        context.coordinator.scripts = scripts
        context.coordinator.show(html, in: view)
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        if context.coordinator.shown != html || context.coordinator.scripts != scripts {
            context.coordinator.scripts = scripts
            context.coordinator.show(html, in: view)
        }
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate {
        var shown: String?
        var scripts = false

        func show(_ html: String, in view: WKWebView) {
            shown = html
            view.loadHTMLString(html, baseURL: nil)
        }

        func webView(
            _ webView: WKWebView, decidePolicyFor action: WKNavigationAction, preferences: WKWebpagePreferences
        ) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
            preferences.allowsContentJavaScript = scripts
            // The page itself loads; a tapped link goes to the browser.
            if action.navigationType == .linkActivated, let url = action.request.url {
                await UIApplication.shared.open(url)
                return (.cancel, preferences)
            }
            return (.allow, preferences)
        }
    }
}
