import UIKit

@testable import Ferry

/// A page on its way, brought by the system's own page turner. The app is
/// ended only in the turn of a real finger, which no test in here can make
/// (`testARestlessHand` tries to); what can be seen here every time is whether
/// the turner is left alone until its page has landed.
@MainActor
struct PageTurn {
    let turner: UIPageViewController
    private let page: UIViewController

    /// The page turner anywhere below a view.
    static func turner(in view: UIView) -> UIPageViewController? {
        if let found = view.next as? UIPageViewController { return found }
        return view.subviews.lazy.compactMap { turner(in: $0) }.first
    }

    /// Sends it to the next page, and does not wait. None where there is no
    /// next.
    init?(_ turner: UIPageViewController) {
        guard let here = turner.viewControllers?.first, let source = turner.dataSource,
            let next = source.pageViewController(turner, viewControllerAfter: here)
        else { return nil }
        self.turner = turner
        page = next
        turner.setViewControllers([next], direction: .forward, animated: true)
    }

    private var isLeftAlone: Bool { turner.viewControllers?.first === page && turner.view.window != nil }

    /// Whether nothing else is given to it before the page has landed; `nil`
    /// if that was so already, and nothing was seen.
    func landsUndisturbed() async throws -> Bool? {
        var seen: Bool?
        for _ in 0..<300 {
            guard isLeftAlone else { return false }
            guard let scroll = turner.view.scrollViews.first, !scroll.isOnPage else { return seen }
            seen = true
            try await Task.sleep(for: .milliseconds(4))
        }
        return seen
    }
}
