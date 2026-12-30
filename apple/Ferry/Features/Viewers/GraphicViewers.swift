import ImageIO
import SwiftUI
import UIKit

/// Animated GIFs (SPEC §22.1), played by the system's image decoder one
/// frame at a time, so a long animation never sits decoded in memory. It
/// can be paused; with Reduce Motion on it starts paused (SPEC §22.7).
struct AnimatedImageViewer: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let context: ViewerContext
    @State private var data: Data?
    @State private var unreadable = false
    @State private var playing = true

    var body: some View {
        Group {
            if let data {
                AnimatedImage(data: data, playing: playing)
                    .accessibilityLabel(Text(verbatim: context.item.name))
                    .accessibilityAddTraits(.isImage)
                    .safeAreaInset(edge: .bottom) {
                        Button {
                            playing.toggle()
                        } label: {
                            Label(playing ? "Pause" : "Play", systemImage: playing ? "pause.fill" : "play.fill")
                                .labelStyle(.iconOnly)
                                .font(.title3)
                                .frame(minWidth: 44, minHeight: 44)
                        }
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.circle)
                        // Above the "2 of 9" at the viewer's foot, not under it.
                        .padding(.bottom, 48)
                        .accessibilityIdentifier("viewer.gif.play")
                    }
            } else if unreadable {
                QuickLookViewer(context: context)
            } else {
                ProgressView()
            }
        }
        .background(Color(.systemBackground))
        .task {
            playing = !reduceMotion
            guard let file = context.file else { return }
            let loaded = await Self.load(file)
            data = loaded
            unreadable = loaded == nil
        }
    }

    @concurrent
    private static func load(_ file: OpenedFile) async -> Data? {
        guard let data = try? file.data(), AnimatedFrames.count(in: data) > 0 else { return nil }
        return data
    }
}

/// What a picture file holds, as far as animation goes.
enum AnimatedFrames {
    static func count(in data: Data) -> Int {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return 0 }
        return CGImageSourceGetCount(source)
    }
}

private struct AnimatedImage: UIViewRepresentable {
    let data: Data
    let playing: Bool

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIImageView {
        let view = UIImageView()
        view.contentMode = .scaleAspectFit
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        // The first frame at once, moving or not.
        if let source = CGImageSourceCreateWithData(data as CFData, nil),
            let first = CGImageSourceCreateImageAtIndex(source, 0, nil)
        {
            view.image = UIImage(cgImage: first)
        }
        context.coordinator.view = view
        return view
    }

    func updateUIView(_ view: UIImageView, context: Context) {
        context.coordinator.set(playing: playing, data: data)
    }

    static func dismantleUIView(_ view: UIImageView, coordinator: Coordinator) {
        coordinator.stop()
    }

    @MainActor
    final class Coordinator {
        weak var view: UIImageView?
        /// Each run of the animation has its own number; a frame from a run
        /// that was stopped says "stop" when it arrives.
        private var run = 0
        private var isPlaying = false

        func set(playing: Bool, data: Data) {
            guard playing != isPlaying else { return }
            isPlaying = playing
            run += 1
            guard playing else { return }
            let mine = run
            CGAnimateImageDataWithBlock(data as CFData, nil) { [weak self] _, frame, stop in
                MainActor.assumeIsolated {
                    guard let self, self.run == mine, let view = self.view else {
                        stop.pointee = true
                        return
                    }
                    view.image = UIImage(cgImage: frame)
                }
            }
        }

        func stop() {
            isPlaying = false
            run += 1
        }
    }
}

/// SVG drawings (SPEC §22.1): drawn by the web view inside `WebSandbox`,
/// as a picture, which is the form in which an SVG runs no script and
/// loads nothing from anywhere. The source is one tap away, and editable.
struct SVGViewer: View {
    let context: ViewerContext

    var body: some View {
        EditorHost(context: context) { model in
            EditorView(model: model, hasPreview: true) { text in
                WebPreview(html: SVGPage.html(for: text), scripts: false)
                    .accessibilityLabel(Text(verbatim: context.item.name))
                    .accessibilityIdentifier("viewer.svg.preview")
            }
        }
    }
}

enum SVGPage {
    /// A page that shows the drawing whole, centred, on the system's
    /// background in either appearance.
    static func html(for svg: String) -> String {
        let encoded = Data(svg.utf8).base64EncodedString()
        return """
            <!doctype html><html><head><meta charset="utf-8">
            <meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=8">
            <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
            <style>
            :root { color-scheme: light dark; }
            html, body { height: 100%; margin: 0; }
            body { display: flex; align-items: center; justify-content: center; }
            img { max-width: 100%; max-height: 100%; }
            </style></head>
            <body><img alt="" src="data:image/svg+xml;base64,\(encoded)"></body></html>
            """
    }
}
