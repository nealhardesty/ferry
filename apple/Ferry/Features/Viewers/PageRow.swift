import UIKit

/// What stands in a row of pages, and hears what becomes of it.
@MainActor
protocol PageRowSource: AnyObject {
    /// Makes the page for a place in the row.
    func page(at index: Int) -> UIView
    /// It is no longer wanted, and is out of the row.
    func dropped(at index: Int)
    /// Puts a page into the row, or takes it out, by what is given.
    func move(at index: Int, in isIn: Bool, by act: () -> Void)
    /// Nothing moves any more, and this is the page on screen.
    func rested(at index: Int)
    /// What a screen reader says of a page it has turned to.
    func words(at index: Int) -> String
}

/// Pages side by side, a swipe apart: the files of a folder, and the pages of
/// a PDF. The one on screen is there and the ones beside it, each at its
/// place in a wide scroll view of Ferry's own.
///
/// SwiftUI's paged `TabView` never ends an update in which a page moves the
/// keyboard's focus, and `UIPageViewController`, which is also inside
/// PDFKit's paged layouts, can end the app within a swipe (SPEC §27,
/// 2026-12-30). So which pages there are changes here only while nothing
/// moves, or as a finger begins another swipe; and it is told which one is on
/// screen when they have come to rest.
final class PageRow: UIView, UIScrollViewDelegate {
    weak var source: (any PageRowSource)?
    var count: Int
    /// Whether a page that is asked for slides in.
    var isAnimated = true
    /// Whether it is on screen: nothing slides where nobody sees it.
    var isOnScreen = false
    /// No finger turns the page.
    var isHeld = false { didSet { if isHeld != oldValue { hold(isHeld) } } }
    /// Whether the pages go on to the left; by default as the app is written.
    var isMirrored: Bool?
    /// A page of SwiftUI's takes itself for shown as soon as it has a window,
    /// and is in the row only while some of it is in sight. Others stand
    /// ready beside the one on screen.
    let keepsNeighbors: Bool

    let scroll = PagesScroll()
    private var pages: [Int: UIView] = [:]
    /// The page that was at rest last.
    private(set) var shown: Int
    /// The page asked for by other means than a swipe, while something moves.
    private var wanted: Int?
    /// A page from further away slides in from the place beside this one.
    private var guest: (index: Int, place: Int)?
    /// The page that slides in without a finger, until one stops it.
    private var coming: Int?
    private var isTurning = false
    private let rest = PagerRest()
    private var size = CGSize.zero

    /// How many places there are to either side: a row of ten thousand would
    /// be too wide for exact places.
    private let reach = 50

    init(count: Int, at index: Int, keepsNeighbors: Bool) {
        self.count = count
        self.keepsNeighbors = keepsNeighbors
        shown = index
        super.init(frame: .zero)
        scroll.isPagingEnabled = true
        scroll.showsHorizontalScrollIndicator = false
        scroll.showsVerticalScrollIndicator = false
        scroll.scrollsToTop = false
        scroll.bounces = true
        scroll.alwaysBounceHorizontal = true
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.delegate = self
        scroll.turned = { [weak self] forward in self?.turned(forward) ?? false }
        scroll.mirrored = { [weak self] in self?.goesLeft ?? false }
        addSubview(scroll)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    private func hold(_ on: Bool) {
        scroll.isScrollEnabled = !on
        guard on, isTurning, guest == nil else { return }
        // What holds it is on the page the swipe was leaving.
        put(shown)
    }

    /// The pages there are, wherever they stand.
    var standing: [UIView] { Array(pages.values) }

    /// Whether a finger moves the pages, or they still move.
    var isMoving: Bool { scroll.isMoving || coming != nil }

    // MARK: Where the pages are

    private var goesLeft: Bool { isMirrored ?? (effectiveUserInterfaceLayoutDirection == .rightToLeft) }
    private var first: Int { max(shown - reach, 0) }
    private var places: Int { max(min(shown + reach + 1, count) - first, 1) }

    private func left(of place: Int) -> CGFloat {
        let column = place - first
        return CGFloat(goesLeft ? places - 1 - column : column) * size.width
    }

    /// The page nearest to the middle of the screen.
    var nearest: Int {
        guard size.width > 0 else { return shown }
        let column = Int((scroll.contentOffset.x / size.width).rounded())
        let place = min(max(first + (goesLeft ? places - 1 - column : column), first), first + places - 1)
        return guest?.place == place ? guest?.index ?? place : place
    }

    private func frame(of index: Int) -> CGRect {
        CGRect(origin: CGPoint(x: left(of: guest?.index == index ? guest?.place ?? index : index), y: 0), size: size)
    }

    /// Puts every page at its place, and this one on the screen.
    private func put(_ index: Int) {
        if guest?.index != index { guest = nil }
        if guest == nil { shown = min(max(index, 0), max(count - 1, 0)) }
        scroll.contentSize = CGSize(width: CGFloat(places) * size.width, height: size.height)
        for (index, page) in pages { page.frame = frame(of: index) }
        scroll.setContentOffset(CGPoint(x: frame(of: index).minX, y: 0), animated: false)
        look()
    }

    // MARK: Turning

    /// Brings a page once the pages rest. It may be asked for in the midst of
    /// an update of SwiftUI's, which must not meet a change of the pages: one
    /// that comes may move the keyboard's focus, and the update never ends.
    func bring(_ index: Int) {
        wanted = index
        if !isTurning { begin() }
    }

    /// Goes to a page at once, unless a finger is at work: then when it is
    /// done. A page that still slides in is there first.
    func go(to index: Int, slides: Bool) {
        wanted = index
        guard size.width > 0 else {
            // Not laid out yet: that begins with it.
            shown = min(max(index, 0), max(count - 1, 0))
            return
        }
        guard !scroll.isMoving else { return begin() }
        rest.stop()
        scroll.stop()
        let animated = isAnimated
        isAnimated = animated && slides
        end()
        isAnimated = animated
    }

    /// What is to be done once the pages rest is done then.
    private func begin() {
        isTurning = true
        rest.wait(for: { [weak self] in self?.scroll }) { [weak self] in self?.end() }
    }

    private func end() {
        guard size.width > 0 else {
            // Not laid out yet: that begins again.
            isTurning = false
            return
        }
        let here = coming ?? nearest
        coming = nil
        guest = nil
        fill(around: here)
        put(here)
        let next = wanted
        wanted = nil
        if let next, next != here, (0..<count).contains(next) { return turn(to: next) }
        isTurning = false
        source?.rested(at: here)
    }

    /// To a page that was asked for, from the pages at rest.
    private func turn(to index: Int) {
        guard isAnimated, isOnScreen else {
            fill(around: index)
            put(index)
            return begin()
        }
        let place = index > shown ? shown + 1 : shown - 1
        if place != index {
            // Its neighbor makes room: it comes from beside this one.
            drop(place)
            guest = (index, place)
        }
        coming = index
        add(index)
        begin()
        scroll.slide(to: frame(of: index).minX)
    }

    // MARK: Which pages there are

    /// The page at a place in the row, if it is there.
    func page(at index: Int) -> UIView? { pages[index] }

    private func fill(around index: Int) {
        for other in pages.keys where abs(other - index) > 1 { drop(other) }
        for other in index - 1...index + 1 where (0..<count).contains(other) { add(other) }
        for (other, page) in pages { page.accessibilityElementsHidden = other != index }
    }

    private func add(_ index: Int) {
        guard pages[index] == nil, let source else { return }
        let page = source.page(at: index)
        pages[index] = page
        guard keepsNeighbors else { return }
        page.frame = frame(of: index)
        take(index, page, in: true)
    }

    private func drop(_ index: Int) {
        guard let page = pages.removeValue(forKey: index) else { return }
        take(index, page, in: false)
        source?.dropped(at: index)
    }

    /// Every page, before the row goes or is made anew.
    func empty() {
        rest.stop()
        for index in pages.keys { drop(index) }
    }

    // MARK: Which of them are in sight

    /// A page comes into the row with its first edge, and leaves it once it
    /// is at rest out of sight.
    private func look() {
        guard size.width > 0, !keepsNeighbors else { return }
        for (index, page) in pages {
            let place = frame(of: index)
            if place.insetBy(dx: 1, dy: 0).intersects(scroll.bounds) {
                page.frame = place
                take(index, page, in: true)
            } else if !isMoving {
                take(index, page, in: false)
            }
        }
    }

    private func take(_ index: Int, _ page: UIView, in isIn: Bool) {
        guard isIn != (page.superview === scroll) else { return }
        let act = { [scroll] in if isIn { scroll.addSubview(page) } else { page.removeFromSuperview() } }
        if let source { source.move(at: index, in: isIn, by: act) } else { act() }
    }

    // MARK: The scroll view

    /// Another size, as when the device is turned or the divider dragged: the
    /// same page, in the same pass. A swipe under way ends here, at the page
    /// it was nearest to.
    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.size != size, bounds.width > 0 else { return }
        // One that was asked for comes, however far it has got.
        let here = size == .zero ? shown : coming ?? nearest
        scroll.stop()
        size = bounds.size
        scroll.frame = bounds
        add(here)
        put(here)
        begin()
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        coming = nil
        // A swipe right after another goes on from a page that has not come
        // to rest: the next one has to be there.
        if guest == nil {
            let here = nearest
            for other in pages.keys where abs(other - here) > 2 { drop(other) }
            for other in here - 1...here + 1 where (first..<first + places).contains(other) {
                add(other)
                pages[other]?.accessibilityElementsHidden = other != shown
            }
        }
        begin()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { look() }

    /// The three-finger swipe of VoiceOver.
    private func turned(_ forward: Bool) -> Bool {
        let next = nearest + (forward ? 1 : -1)
        guard !isHeld, (0..<count).contains(next) else { return false }
        bring(next)
        UIAccessibility.post(notification: .pageScrolled, argument: source?.words(at: next))
        return true
    }
}

/// The scroll view of the pages.
final class PagesScroll: UIScrollView {
    /// Asked to turn on, or back; whether there was a page.
    var turned: ((Bool) -> Bool)?
    /// Whether the pages go on to the left.
    var mirrored: (() -> Bool)?

    private var isSliding = false

    func slide(to place: CGFloat) {
        isSliding = true
        super.setContentOffset(CGPoint(x: place, y: 0), animated: true)
        isSliding = false
    }

    /// The system scrolls a field that takes the keyboard's focus into view,
    /// also out of the page beside this one (SPEC §27, 2026-12-30). These
    /// pages move for a finger and for Ferry only.
    override func scrollRectToVisible(_ rect: CGRect, animated: Bool) {}

    override func setContentOffset(_ contentOffset: CGPoint, animated: Bool) {
        guard !animated || isSliding else { return }
        super.setContentOffset(contentOffset, animated: animated)
    }

    /// Ends what a finger does, and what still moves from one.
    func stop() {
        let isAllowed = panGestureRecognizer.isEnabled
        panGestureRecognizer.isEnabled = false
        panGestureRecognizer.isEnabled = isAllowed
        setContentOffset(contentOffset, animated: false)
    }

    /// A row inside a row, as the pages of a PDF among the files: a finger on
    /// it turns its pages, and at the last one it bounces.
    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        if recognizer === panGestureRecognizer, inner(at: recognizer.location(in: self)) != nil { return false }
        return super.gestureRecognizerShouldBegin(recognizer)
    }

    /// The row inside this one that has a place on the screen.
    func inner(at point: CGPoint) -> PagesScroll? {
        var view = hitTest(point, with: nil)
        while let here = view, here !== self {
            if let row = here as? PagesScroll { return row }
            view = here.superview
        }
        return nil
    }

    private var isInner: Bool {
        var view = superview
        while let here = view {
            if here is PagesScroll { return true }
            view = here.superview
        }
        return false
    }

    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        let isMirrored = mirrored?() ?? false
        let forward: Bool
        switch direction {
        case .next: forward = true
        case .previous: forward = false
        // A swipe to the left brings what is on the right.
        case .left: forward = !isMirrored
        case .right: forward = isMirrored
        default: return false
        }
        // At its end an inner row does not hand on to the one round it.
        return turned?(forward) == true || isInner
    }
}
