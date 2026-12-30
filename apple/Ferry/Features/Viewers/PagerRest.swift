import UIKit

/// Waits until pages that are turned by a swipe have come to rest.
///
/// The system ends the app when its page turner is given other pages while
/// it still brings one (SPEC §27, 2026-12-30). That a finger is off it and
/// nothing is slowing down does not mean that it is done: it is only once a
/// page has stood exactly in the middle for some frames.
@MainActor
final class PagerRest {
    private var waiting: Task<Void, Never>?

    var isWaiting: Bool { waiting != nil }

    /// Does it at the rest; of several things asked for meanwhile, the last.
    /// Never at once, for this may be the very end of a turn.
    func wait(for scroll: @escaping @MainActor () -> UIScrollView?, then act: @escaping @MainActor () -> Void) {
        waiting?.cancel()
        waiting = Task { [weak self] in
            var last: CGPoint?
            var frames = 0
            while !Task.isCancelled {
                guard let scroll = scroll() else { break }
                let isStill = !scroll.isMoving && scroll.contentOffset == last
                frames = isStill ? frames + 1 : 0
                last = scroll.contentOffset
                // One that stands askew for a second will not move by itself.
                if frames >= (scroll.isOnPage ? 4 : 60) { break }
                try? await Task.sleep(for: .milliseconds(16))
            }
            guard !Task.isCancelled else { return }
            self?.waiting = nil
            act()
        }
    }

    func stop() {
        waiting?.cancel()
        waiting = nil
    }
}

extension UIScrollView {
    /// Whether a finger moves it, or it still moves from one.
    var isMoving: Bool { isTracking || isDragging || isDecelerating }

    /// Whether one of its pages fills it exactly, or it has none.
    var isOnPage: Bool {
        let pages = subviews.filter { $0.frame.width > bounds.width / 2 }
        return pages.isEmpty || pages.contains { abs($0.frame.minX - bounds.minX) < 0.6 }
    }
}
