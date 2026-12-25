import SwiftUI
import UIKit

/// Covers a whole scene, sheets and all, with a view of its own.
///
/// A SwiftUI overlay sits under any sheet that is up, so a lock screen made
/// that way would leave an open sheet readable. This puts the cover in a
/// window of its own above the scene's others, which is also what the app
/// switcher photographs (SPEC §14.3).
struct Curtain<Cover: View>: ViewModifier {
    let isDrawn: Bool
    @ViewBuilder let cover: () -> Cover

    func body(content: Content) -> some View {
        content.background(CurtainHost(isDrawn: isDrawn, cover: cover).accessibilityHidden(true))
    }
}

extension View {
    /// Draws a cover over the whole scene while `isDrawn` is true.
    func curtain<Cover: View>(isDrawn: Bool, @ViewBuilder cover: @escaping () -> Cover) -> some View {
        modifier(Curtain(isDrawn: isDrawn, cover: cover))
    }
}

private struct CurtainHost<Cover: View>: UIViewRepresentable {
    let isDrawn: Bool
    let cover: () -> Cover

    func makeUIView(context: Context) -> ProbeView {
        let view = ProbeView()
        view.isUserInteractionEnabled = false
        return view
    }

    func updateUIView(_ view: ProbeView, context: Context) {
        let drawn = isDrawn
        let content = AnyView(cover())
        view.apply = { scene in context.coordinator.set(drawn: drawn, content: content, in: scene) }
        if let scene = view.window?.windowScene {
            context.coordinator.set(drawn: drawn, content: content, in: scene)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    static func dismantleUIView(_ view: ProbeView, coordinator: Coordinator) {
        coordinator.remove()
    }

    @MainActor
    final class Coordinator {
        private var window: UIWindow?
        private var host: UIHostingController<AnyView>?

        func set(drawn: Bool, content: AnyView, in scene: UIWindowScene) {
            guard drawn else {
                remove()
                return
            }
            if let host, window?.windowScene === scene {
                host.rootView = content
                return
            }
            remove()
            let host = UIHostingController(rootView: content)
            let window = UIWindow(windowScene: scene)
            // Above alerts and sheets, below the system's own.
            window.windowLevel = .alert + 1
            window.rootViewController = host
            window.isHidden = false
            self.host = host
            self.window = window
        }

        func remove() {
            window?.isHidden = true
            window = nil
            host = nil
        }
    }

    /// A view with no size, there to learn which scene it is in.
    final class ProbeView: UIView {
        var apply: ((UIWindowScene) -> Void)?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if let scene = window?.windowScene { apply?(scene) }
        }
    }
}
