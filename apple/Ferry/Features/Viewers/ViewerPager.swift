import SwiftUI

/// The files side by side, a swipe apart: the one on screen, and its
/// neighbours, which a finger brings.
///
/// They stand in a `PageRow`, for which neither SwiftUI's paged `TabView` nor
/// the system's page view controller would do (SPEC §27, 2026-12-30).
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

/// Gives the row its pages, each a small world of SwiftUI's, and tells the
/// index when they have come to rest.
final class PagesController<Page: View>: UIViewController, PageRowSource {
    private var pager: ViewerPager<Page>
    private let row: PageRow
    private var pages: [Int: UIHostingController<Page>] = [:]
    private var isOnScreen = false

    /// The index as it was last agreed on. The binding does not do for this:
    /// an old one reads the new value too.
    private var known: Int

    init(_ pager: ViewerPager<Page>) {
        self.pager = pager
        known = pager.index
        row = PageRow(count: pager.count, at: pager.index, keepsNeighbors: false)
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        row.source = self
        row.isAnimated = pager.animated
        row.isHeld = pager.isHeld
        view.addSubview(row)
    }

    /// In the same pass: the pages have their new size with the screen.
    override func viewWillLayoutSubviews() {
        super.viewWillLayoutSubviews()
        row.frame = view.bounds
        row.layoutIfNeeded()
    }

    func update(_ new: ViewerPager<Page>) {
        pager = new
        row.count = new.count
        row.isAnimated = new.animated
        for (index, page) in pages { page.rootView = new.page(index) }
        row.isHeld = new.isHeld
        // Only what is new in it was asked for: a swipe moves the pages
        // first and the index when it has ended.
        guard new.index != known else { return }
        known = new.index
        row.bring(known)
    }

    // MARK: The pages

    func page(at index: Int) -> UIView {
        let page = UIHostingController(rootView: pager.page(index))
        pages[index] = page
        addChild(page)
        page.view.backgroundColor = .clear
        page.didMove(toParent: self)
        return page.view
    }

    func dropped(at index: Int) {
        guard let page = pages.removeValue(forKey: index) else { return }
        page.willMove(toParent: nil)
        page.removeFromParent()
    }

    func move(at index: Int, in isIn: Bool, by act: () -> Void) {
        let page = isOnScreen ? pages[index] : nil
        page?.beginAppearanceTransition(isIn, animated: false)
        act()
        page?.endAppearanceTransition()
    }

    func rested(at index: Int) {
        guard known != index else { return }
        known = index
        pager.index = index
    }

    func words(at index: Int) -> String { String(localized: "\(index + 1) of \(pager.count)") }

    // MARK: Being on screen

    /// The pages in the row hear of what happens to the whole.
    override var shouldAutomaticallyForwardAppearanceMethods: Bool { false }

    private var inRow: [UIViewController] { pages.values.filter { $0.view.superview != nil } }

    private func tell(_ isSeen: Bool, _ animated: Bool) {
        isOnScreen = isSeen
        row.isOnScreen = isSeen
        for page in inRow { page.beginAppearanceTransition(isSeen, animated: animated) }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        tell(true, animated)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        for page in inRow { page.endAppearanceTransition() }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        tell(false, animated)
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        for page in inRow { page.endAppearanceTransition() }
    }
}
