import SwiftUI

/// The files side by side, a swipe apart: the one on screen, and the one a
/// finger is bringing.
///
/// Not SwiftUI's paged `TabView`: that one changes its pages in the midst
/// of an update of SwiftUI's, and when that moves the keyboard's focus, as
/// from a PDF or a text, the update never ends (SPEC §27, 2026-12-30).
///
/// A page is given its environment by whoever makes it: a controller stands
/// between, and handing the whole environment on would tell the page that no
/// screen reader is there.
struct ViewerPager<Page: View>: UIViewControllerRepresentable {
    let count: Int
    @Binding var index: Int
    /// Whether another index slides in.
    let animated: Bool
    /// The file on screen has text that is not saved: no swipe leaves it.
    let isHeld: Bool
    @ViewBuilder let page: (Int) -> Page

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIViewController(context: Context) -> UIPageViewController {
        let pager = UIPageViewController(transitionStyle: .scroll, navigationOrientation: .horizontal)
        pager.dataSource = isHeld ? nil : context.coordinator
        pager.delegate = context.coordinator
        pager.view.backgroundColor = .clear
        pager.setViewControllers([context.coordinator.controller(index)], direction: .forward, animated: false)
        return pager
    }

    func updateUIViewController(_ pager: UIPageViewController, context: Context) {
        context.coordinator.update(self, in: pager)
    }

    @MainActor
    final class Coordinator: NSObject, UIPageViewControllerDataSource, UIPageViewControllerDelegate {
        private var pager: ViewerPager
        /// The page on screen and its neighbours: the rest is made again.
        private var controllers: [Int: PageController] = [:]
        private var isTurning = false

        init(_ pager: ViewerPager) { self.pager = pager }

        final class PageController: UIHostingController<Page> {
            var index = 0
        }

        private func content(_ index: Int) -> Page {
            pager.page(index)
        }

        func controller(_ index: Int) -> PageController {
            if let made = controllers[index] { return made }
            let made = PageController(rootView: content(index))
            made.index = index
            made.view.backgroundColor = .clear
            controllers[index] = made
            return made
        }

        func update(_ new: ViewerPager, in view: UIPageViewController) {
            pager = new
            for (index, controller) in controllers { controller.rootView = content(index) }
            // Given again, it also forgets the neighbors it had asked for.
            if (view.dataSource == nil) != new.isHeld { view.dataSource = new.isHeld ? nil : self }
            guard !isTurning, !isSwiped(view), let shown = view.viewControllers?.first as? PageController,
                shown.index != new.index
            else { return }
            isTurning = true
            // After the update that asked for it, for the reason above.
            Task { [weak self, weak view] in
                guard let self, let view else { return }
                self.turn(view, from: shown.index)
            }
        }

        private func turn(_ view: UIPageViewController, from old: Int) {
            view.setViewControllers(
                [controller(pager.index)], direction: pager.index > old ? .forward : .reverse,
                animated: pager.animated && view.viewIfLoaded?.window != nil
            ) { [weak self, weak view] _ in
                // The system goes on with its own turning after this call.
                Task { @MainActor in
                    guard let self, let view else { return }
                    self.isTurning = false
                    self.forget(but: self.pager.index)
                    self.update(self.pager, in: view)
                }
            }
        }

        private func isSwiped(_ view: UIPageViewController) -> Bool {
            view.view.subviews.compactMap { $0 as? UIScrollView }
                .contains { $0.isTracking || $0.isDragging || $0.isDecelerating }
        }

        private func forget(but index: Int) {
            controllers = controllers.filter { abs($0.key - index) <= 1 }
        }

        func pageViewController(
            _ view: UIPageViewController, viewControllerBefore controller: UIViewController
        ) -> UIViewController? { neighbour(of: controller, by: -1) }

        func pageViewController(
            _ view: UIPageViewController, viewControllerAfter controller: UIViewController
        ) -> UIViewController? { neighbour(of: controller, by: 1) }

        private func neighbour(of controller: UIViewController, by step: Int) -> UIViewController? {
            guard let index = (controller as? PageController)?.index, (0..<pager.count).contains(index + step) else {
                return nil
            }
            // Many swipes in a row end only once.
            controllers = controllers.filter { abs($0.key - index) <= 2 }
            return self.controller(index + step)
        }

        func pageViewController(
            _ view: UIPageViewController, didFinishAnimating finished: Bool,
            previousViewControllers: [UIViewController], transitionCompleted completed: Bool
        ) {
            guard !isTurning, let shown = view.viewControllers?.first as? PageController else { return }
            forget(but: shown.index)
            if pager.index != shown.index { pager.index = shown.index }
        }
    }
}
