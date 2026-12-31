import UIKit

@testable import Ferry

/// A row of pages on a window, moved as the scroll view hears of a finger.
/// The finger itself no test in here can make; the interface tests do.
@MainActor
enum PageSwipe {
    /// A swipe to the next page to the right, or a part of one: from this
    /// share of the way to that; less than nothing goes to the left.
    static func move(_ scroll: PagesScroll, from: CGFloat = 0, to: CGFloat = 1) async throws {
        if from == 0 { scroll.delegate?.scrollViewWillBeginDragging?(scroll) }
        let width = scroll.bounds.width
        let start = ((scroll.contentOffset.x - from * width) / width).rounded() * width
        for step in 1...10 {
            scroll.contentOffset.x = (start + (from + (to - from) * CGFloat(step) / 10) * width).rounded()
            try await Task.sleep(for: .milliseconds(8))
        }
    }

    /// The innermost row in a view.
    static func row(in view: UIView) -> PagesScroll? {
        view.subviews.lazy.compactMap { row(in: $0) }.first ?? (view as? PagesScroll)
    }
}
