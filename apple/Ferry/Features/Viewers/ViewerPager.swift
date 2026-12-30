import SwiftUI

/// The files side by side, a swipe apart: the one on screen, and its
/// neighbours, which a finger brings.
///
/// A scroll view of Ferry's own. SwiftUI's paged `TabView` never ends an
/// update in which a page moves the keyboard's focus, and
/// `UIPageViewController` ends the app when the device is turned within a
/// swipe (SPEC §27, 2026-12-30).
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

    func makeUIViewController(context: Context) -> PagesController<Page> { PagesController(self) }

    func updateUIViewController(_ pages: PagesController<Page>, context: Context) { pages.update(self) }
}

/// Holds the page on screen and the ones beside it, each at its place in a
/// row. Which there are changes only while nothing moves, or as a finger
/// begins another swipe; and the index is told when the pages have come to
/// rest. A neighbour is in the row only while some of it is in sight: a page
/// of SwiftUI's takes itself for shown as soon as it has a window.
final class PagesController<Page: View>: UIViewController, UIScrollViewDelegate {
    private var pager: ViewerPager<Page>
    private let scroll = PagesScroll()
    private var pages: [Int: UIHostingController<Page>] = [:]
    private var isOnScreen = false

    /// The page that was at rest last.
    private var shown: Int
    /// The index as it was last agreed on. The binding does not do for this:
    /// an old one reads the new value too.
    private var known: Int
    /// The file asked for by other means than a swipe, while something moves.
    private var wanted: Int?
    /// A file from further away slides in from the place beside this one.
    private var guest: (index: Int, place: Int)?
    /// The file that slides in without a finger, until one stops it.
    private var coming: Int?
    private var isTurning = false
    private let rest = PagerRest()
    private var size = CGSize.zero

    /// How many places there are to either side: a row of ten thousand would
    /// be too wide for exact places.
    private let reach = 50

    init(_ pager: ViewerPager<Page>) {
        self.pager = pager
        shown = pager.index
        known = pager.index
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    // MARK: What SwiftUI says

    func update(_ new: ViewerPager<Page>) {
        // Only what is new in it was asked for: a swipe moves the pages
        // first and the index when it has ended.
        if new.index != known {
            known = new.index
            wanted = known
        }
        pager = new
        for (index, page) in pages { page.rootView = new.page(index) }
        if scroll.isScrollEnabled == new.isHeld { hold(new.isHeld) }
        guard !isTurning, wanted != nil else { return }
        // After the update that asked for it: a page that comes may move the
        // keyboard's focus, and in the midst of an update that never ends.
        begin()
    }

    private func hold(_ on: Bool) {
        scroll.isScrollEnabled = !on
        guard on, isTurning, guest == nil else { return }
        // The text is on the page the swipe was leaving.
        put(shown)
    }

    // MARK: Where the pages are

    private var isMirrored: Bool { view.effectiveUserInterfaceLayoutDirection == .rightToLeft }
    private var first: Int { max(shown - reach, 0) }
    private var places: Int { max(min(shown + reach + 1, pager.count) - first, 1) }

    private func left(of place: Int) -> CGFloat {
        let column = place - first
        return CGFloat(isMirrored ? places - 1 - column : column) * size.width
    }

    /// The page nearest to the middle of the screen.
    private var nearest: Int {
        guard size.width > 0 else { return shown }
        let column = Int((scroll.contentOffset.x / size.width).rounded())
        let place = min(max(first + (isMirrored ? places - 1 - column : column), first), first + places - 1)
        return guest?.place == place ? guest?.index ?? place : place
    }

    private func frame(of index: Int) -> CGRect {
        CGRect(origin: CGPoint(x: left(of: guest?.index == index ? guest?.place ?? index : index), y: 0), size: size)
    }

    /// Puts every page at its place, and this one on the screen.
    private func put(_ index: Int) {
        if guest?.index != index { guest = nil }
        if guest == nil { shown = min(max(index, 0), max(pager.count - 1, 0)) }
        scroll.contentSize = CGSize(width: CGFloat(places) * size.width, height: size.height)
        for (index, page) in pages { page.view.frame = frame(of: index) }
        scroll.setContentOffset(CGPoint(x: frame(of: index).minX, y: 0), animated: false)
        look()
    }

    // MARK: Turning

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
        if let next, next != here, (0..<pager.count).contains(next) { return go(to: next) }
        isTurning = false
        guard known != here else { return }
        known = here
        pager.index = here
    }

    /// To a file that was asked for, from the pages at rest.
    private func go(to index: Int) {
        guard pager.animated, isOnScreen else {
            fill(around: index)
            put(index)
            return begin()
        }
        let place = index > shown ? shown + 1 : shown - 1
        if place != index {
            // Its neighbour makes room: it comes from beside this one.
            drop(place)
            guest = (index, place)
        }
        coming = index
        add(index)
        begin()
        scroll.slide(to: frame(of: index).minX)
    }

    // MARK: Which pages there are

    private func fill(around index: Int) {
        for other in pages.keys where abs(other - index) > 1 { drop(other) }
        for other in index - 1...index + 1 where (0..<pager.count).contains(other) { add(other) }
        for (other, page) in pages { page.view.accessibilityElementsHidden = other != index }
    }

    private func add(_ index: Int) {
        guard pages[index] == nil else { return }
        let page = UIHostingController(rootView: pager.page(index))
        pages[index] = page
        addChild(page)
        page.view.backgroundColor = .clear
        page.didMove(toParent: self)
    }

    private func drop(_ index: Int) {
        guard let page = pages.removeValue(forKey: index) else { return }
        take(page, in: false)
        page.willMove(toParent: nil)
        page.removeFromParent()
    }

    // MARK: Which of them are in sight

    /// A page comes into the row with its first edge, and leaves it once it
    /// is at rest out of sight.
    private func look() {
        guard size.width > 0 else { return }
        let isMoving = scroll.isMoving || coming != nil
        for (index, page) in pages {
            let place = frame(of: index)
            if place.insetBy(dx: 1, dy: 0).intersects(scroll.bounds) {
                page.view.frame = place
                take(page, in: true)
            } else if !isMoving {
                take(page, in: false)
            }
        }
    }

    private func take(_ page: UIViewController, in isIn: Bool) {
        guard isIn != (page.view.superview === scroll) else { return }
        let tells = isOnScreen
        if tells { page.beginAppearanceTransition(isIn, animated: false) }
        if isIn { scroll.addSubview(page.view) } else { page.view.removeFromSuperview() }
        if tells { page.endAppearanceTransition() }
    }

    /// The pages in the row hear of what happens to the whole.
    override var shouldAutomaticallyForwardAppearanceMethods: Bool { false }

    private func tell(_ isSeen: Bool, _ animated: Bool) {
        isOnScreen = isSeen
        for page in pages.values where page.view.superview === scroll {
            page.beginAppearanceTransition(isSeen, animated: animated)
        }
    }

    private func told() {
        for page in pages.values where page.view.superview === scroll { page.endAppearanceTransition() }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        tell(true, animated)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        told()
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        tell(false, animated)
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        told()
    }

    // MARK: The scroll view

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        scroll.backgroundColor = .clear
        scroll.isPagingEnabled = true
        scroll.showsHorizontalScrollIndicator = false
        scroll.showsVerticalScrollIndicator = false
        scroll.scrollsToTop = false
        scroll.bounces = true
        scroll.alwaysBounceHorizontal = true
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.isScrollEnabled = !pager.isHeld
        scroll.delegate = self
        scroll.turned = { [weak self] forward in self?.turned(forward) ?? false }
        view.addSubview(scroll)
        add(shown)
    }

    /// Another size, as when the device is turned or the divider dragged: the
    /// same page, in the same pass. A swipe under way ends here, at the page
    /// it was nearest to.
    override func viewWillLayoutSubviews() {
        super.viewWillLayoutSubviews()
        guard view.bounds.size != size, view.bounds.width > 0 else { return }
        let isFirst = size == .zero
        // One that was asked for comes, however far it has got.
        let here = isFirst ? shown : coming ?? nearest
        scroll.stop()
        size = view.bounds.size
        scroll.frame = view.bounds
        put(here)
        guard isFirst || here != known || isTurning else { return }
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
                pages[other]?.view.accessibilityElementsHidden = other != shown
            }
        }
        begin()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { look() }

    /// The three-finger swipe of VoiceOver.
    private func turned(_ forward: Bool) -> Bool {
        let next = nearest + (forward ? 1 : -1)
        guard !pager.isHeld, (0..<pager.count).contains(next) else { return false }
        wanted = next
        if !isTurning { begin() }
        UIAccessibility.post(
            notification: .pageScrolled, argument: String(localized: "\(next + 1) of \(pager.count)"))
        return true
    }
}

/// The scroll view of the pages.
final class PagesScroll: UIScrollView {
    /// Asked to turn on, or back; whether there was a page.
    var turned: ((Bool) -> Bool)?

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

    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        let isMirrored = effectiveUserInterfaceLayoutDirection == .rightToLeft
        switch direction {
        case .next: return turned?(true) ?? false
        case .previous: return turned?(false) ?? false
        // A swipe to the left brings what is on the right.
        case .left: return turned?(!isMirrored) ?? false
        case .right: return turned?(isMirrored) ?? false
        default: return false
        }
    }
}
