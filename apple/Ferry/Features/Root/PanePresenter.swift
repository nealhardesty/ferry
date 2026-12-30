import SwiftUI
import UIKit

/// Presents a screen over one pane and no more of the window (SPEC §16.1).
///
/// UIKit's own way of doing it: a view controller that "defines the
/// presentation context" is covered alone. What is presented is really
/// presented, so its `dismiss` closes it as it closes a sheet, and it
/// moves, turns and changes size with its pane without being made anew.
struct PanePresenter: UIViewControllerRepresentable {
    /// What to show, and `nil` for nothing. A new `id` is a new screen.
    let id: AnyHashable?
    /// What the window's bar lies over at the pane's foot.
    let foot: CGFloat
    let content: AnyView
    let closed: () -> Void

    func makeUIViewController(context: Context) -> Frame { Frame() }

    func updateUIViewController(_ frame: Frame, context: Context) {
        frame.stage.closed = closed
        frame.stage.foot = foot
        frame.stage.show(id, content)
    }

    /// Around the stage. UIKit puts what it presents beside the stage's
    /// view: without a view of ours around both, that is among SwiftUI's
    /// own views, which VoiceOver is then never told of (SPEC §27).
    final class Frame: UIViewController {
        let stage = Stage()

        override func viewDidLoad() {
            super.viewDidLoad()
            view.backgroundColor = .clear
            stage.definesPresentationContext = true
            stage.view.backgroundColor = .clear
            addChild(stage)
            stage.view.frame = view.bounds
            stage.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            view.addSubview(stage.view)
            stage.didMove(toParent: self)
        }
    }

    final class Stage: UIViewController {
        var closed: () -> Void = {}
        var foot: CGFloat = 0 { didSet { host?.additionalSafeAreaInsets.bottom = foot } }
        private var wanted: AnyHashable?
        private var content = AnyView(EmptyView())
        private var host: Host?

        func show(_ id: AnyHashable?, _ content: AnyView) {
            wanted = id
            self.content = content
            if let host, host.id == id { host.rootView = content }
            settle()
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            settle()
        }

        override func viewDidLayoutSubviews() {
            super.viewDidLayoutSubviews()
            fit()
        }

        /// UIKit gives what it presents the size of this moment and leaves
        /// it at that when the pane changes: seen on iOS 27.3.
        private func fit() {
            guard let host, !host.isBeingPresented, !host.isBeingDismissed,
                let container = host.presentationController?.containerView, let around = container.superview
            else { return }
            let frame = view.convert(view.bounds, to: around)
            guard container.frame != frame else { return }
            container.frame = frame
            host.view.frame = container.bounds
        }

        /// Brings what is presented in line with what is wanted, one
        /// change at a time: UIKit drops one that comes during another.
        private func settle() {
            guard view.window != nil else { return }
            if let host {
                guard host.id != wanted, !host.isBeingDismissed, !host.isBeingPresented else { return }
                host.dismiss(animated: UIView.areAnimationsEnabled)
            } else if let id = wanted {
                let host = Host(id: id, rootView: content)
                host.additionalSafeAreaInsets.bottom = foot
                host.modalPresentationStyle = .overCurrentContext
                host.modalTransitionStyle = .coverVertical
                host.appeared = { [weak self] in
                    self?.settle()
                    self?.fit()
                }
                host.gone = { [weak self] in
                    guard let self else { return }
                    self.host = nil
                    // Closed from inside, by its own `dismiss`.
                    if wanted == id {
                        wanted = nil
                        closed()
                    }
                    settle()
                }
                self.host = host
                present(host, animated: UIView.areAnimationsEnabled)
            }
        }
    }

    final class Host: UIHostingController<AnyView> {
        let id: AnyHashable
        var appeared: () -> Void = {}
        var gone: () -> Void = {}

        init(id: AnyHashable, rootView: AnyView) {
            self.id = id
            super.init(rootView: rootView)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            appeared()
        }

        override func viewDidDisappear(_ animated: Bool) {
            super.viewDidDisappear(animated)
            if isBeingDismissed || presentingViewController == nil { gone() }
        }
    }
}
