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
        context.coordinator.listen(to: pager)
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
        /// Whether the system is turning pages: from the first movement of a
        /// finger, or from Ferry's own turn, until all is at rest. It takes no
        /// other page until then, or it ends the app (SPEC §27, 2026-12-30).
        private var isTurning = false
        private let rest = PagerRest()
        /// The file asked for by other means than a swipe, while one goes on.
        private var wanted: Int?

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
            // Only what is new in it was asked for: a swipe moves the pages
            // first and the index when it has ended.
            if new.index != pager.index { wanted = new.index }
            pager = new
            for (index, controller) in controllers { controller.rootView = content(index) }
            guard !isTurning else { return }
            guard scroll(of: view)?.isMoving != true else { return begin(view) }
            let shown = (view.viewControllers?.first as? PageController)?.index
            if wanted == shown { wanted = nil }
            guard wanted != nil || (view.dataSource == nil) != new.isHeld else { return }
            begin(view)
        }

        /// The finger has touched the pages.
        @objc func dragged(_ recognizer: UIPanGestureRecognizer) {
            guard recognizer.state == .began, let view = system else { return }
            begin(view)
        }

        weak var system: UIPageViewController?

        private func scroll(of view: UIPageViewController?) -> UIScrollView? {
            view?.view.subviews.lazy.compactMap { $0 as? UIScrollView }.first
        }

        func listen(to view: UIPageViewController) {
            system = view
            scroll(of: view)?.panGestureRecognizer.addTarget(self, action: #selector(dragged))
        }

        /// What was asked for is done once the pages rest. The rest is seen
        /// and not told of: a swipe let go at once ends without a word.
        private func begin(_ view: UIPageViewController) {
            isTurning = true
            rest.wait(for: { [weak self, weak view] in self?.scroll(of: view) }) { [weak self, weak view] in
                guard let self, let view else { return }
                self.end(view)
            }
        }

        private func end(_ view: UIPageViewController) {
            guard let shown = view.viewControllers?.first as? PageController else { return isTurning = false }
            // Given again, it also forgets the neighbors it had asked for.
            if (view.dataSource == nil) != pager.isHeld { view.dataSource = pager.isHeld ? nil : self }
            forget(but: shown.index)
            let next = wanted
            wanted = nil
            guard let next, next != shown.index, (0..<pager.count).contains(next) else {
                isTurning = false
                if pager.index != shown.index { pager.index = shown.index }
                return
            }
            view.setViewControllers(
                [controller(next)], direction: next > shown.index ? .forward : .reverse,
                animated: pager.animated && view.viewIfLoaded?.window != nil)
            begin(view)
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
            _ view: UIPageViewController, willTransitionTo pendingViewControllers: [UIViewController]
        ) { begin(view) }

        /// Not yet the time for another page: the system goes on with its
        /// own turning after this call.
        func pageViewController(
            _ view: UIPageViewController, didFinishAnimating finished: Bool,
            previousViewControllers: [UIViewController], transitionCompleted completed: Bool
        ) { begin(view) }
    }
}
