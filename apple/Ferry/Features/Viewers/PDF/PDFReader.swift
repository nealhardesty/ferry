import FerryCore
import Observation
import PDFKit
import SwiftUI

/// One open PDF: its pages, how they stand, and where the person is (SPEC
/// §22.10). Each pane has its own, also for the same file.
///
/// It drives the system's `PDFView`. Three things that view leaves to its
/// owner, found by trying it (SPEC §27, 2026-12-30): in a paged layout it
/// turns pages by a swipe only through its page view controller; that takes
/// a new layout only when it is switched off and on again; and it neither
/// fits a page to a new size nor keeps the zoom from one page to the next.
@MainActor
@Observable
final class PDFReader {
    enum State: Equatable {
        case opening
        case ready
        /// Nothing in it that can be shown as a PDF.
        case unreadable
    }

    let item: BrowseItem
    private(set) var state = State.opening
    private(set) var layout = ReadingLayout.continuous
    /// Whether two pages stand side by side now: chosen, and there is room.
    private(set) var showsTwo = false
    /// The page the person is at, counted from 0.
    private(set) var page = 0
    private(set) var count = 0

    /// What remembers the place; none for an entry of a zip.
    @ObservationIgnored private let keeper: PDFKeeper?
    @ObservationIgnored private var isBeingRead = false
    @ObservationIgnored let canvas = PDFCanvas()
    @ObservationIgnored private(set) var document: PDFDocument?
    /// How far a page is zoomed in, where 1 fits it to the room.
    @ObservationIgnored private var zoom: CGFloat = 1
    /// What the view says of itself while it is being set is not the person.
    @ObservationIgnored private var isSetting = false
    /// Where the view has been sent and may still show another page.
    @ObservationIgnored private var settling: Task<Void, Never>?
    /// The page gone to in a continuous document, while it is still seen:
    /// the last one never comes to the top, and is the page all the same.
    @ObservationIgnored private var arrived: Int?
    @ObservationIgnored private var watch: PDFWatch?

    init(item: BrowseItem, core: (any BrowseCore)? = nil) {
        self.item = item
        keeper = core.map { PDFKeeper(core: $0, locationId: item.locationId, path: item.path) }
        canvas.resized = { [weak self] here in self?.refit(to: here) }
        canvas.zoomed = { [weak self] in self?.zoomedByHand() }
        canvas.key = { [weak self] in self?.press($0) }
        watch = PDFWatch(canvas.pdf) { [weak self] in self?.pageChanged() }
    }

    // MARK: Opening

    func open(_ content: OpenedFile.Content) async {
        guard document == nil else { return }
        let kept = await keeper?.place()
        guard let found = await PDFFile.document(content), found.pageCount > 0 else {
            state = .unreadable
            return
        }
        document = found
        count = found.pageCount
        if let kept {
            layout = kept.layout
            // It may have become shorter since.
            page = min(Int(kept.page), count - 1)
        }
        isSetting = true
        canvas.pdf.document = found
        state = .ready
        arrange()
    }

    /// It is on screen, and not only made ready beside the file that is.
    func beginReading() {
        guard !isBeingRead else { return }
        isBeingRead = true
        remember()
    }

    /// Whether everything said so far has been written down: for tests.
    func isRemembered() async { await keeper?.settled() }

    private func remember(chosen: Bool = false) {
        guard isBeingRead || chosen, state == .ready else { return }
        keeper?.keep(
            ReadingPlace(layout: layout, page: UInt32(page), rightToLeft: false, trimMargins: false), chosen: chosen)
    }

    // MARK: How the pages stand

    func choose(_ wanted: ReadingLayout) {
        guard wanted != layout else { return }
        layout = wanted
        zoom = 1
        arrange()
        remember(chosen: true)
    }

    private var isPaged: Bool { layout != .continuous }

    /// Sets the view up for the layout, at the page the person is at.
    private func arrange() {
        guard let document, canvas.bounds.width > 0, let target = document.page(at: page) else { return }
        let view = canvas.pdf
        isSetting = true
        showsTwo = layout.isTwoPages && hasRoomForTwo
        if view.isUsingPageViewController { view.usePageViewController(false) }
        view.displayMode = isPaged ? (showsTwo ? .twoUp : .singlePage) : .singlePageContinuous
        view.displaysAsBook = layout == .doubleTitle && showsTwo
        view.displayDirection = isPaged ? .horizontal : .vertical
        if isPaged { view.usePageViewController(true) }
        view.layoutDocumentView()
        if isPaged { view.scrollViews.forEach { $0.showsHorizontalScrollIndicator = false } }
        fit()
        view.go(to: target)
        settle()
    }

    /// The view takes a new layout and a jump in its own time, and says it
    /// is at the first page until then: it is believed only once it has got
    /// where it was sent.
    private func settle() {
        isSetting = true
        arrived = page
        settling?.cancel()
        settling = Task { [weak self] in
            for _ in 0..<8 {
                try? await Task.sleep(for: .milliseconds(40))
                guard !Task.isCancelled, let self, let document = self.document else { return }
                if let shown = self.canvas.pdf.currentPage, self.isHere(document.index(for: shown)) { break }
                if let target = document.page(at: self.page) { self.canvas.pdf.go(to: target) }
            }
            guard !Task.isCancelled else { return }
            self?.isSetting = false
        }
    }

    /// Whether a page is the one the person is at, or stands beside it.
    private func isHere(_ index: Int) -> Bool {
        if isPaged {
            return PDFSpread.first(of: index, in: layout, two: showsTwo)
                == PDFSpread.first(of: page, in: layout, two: showsTwo)
        }
        return index == page || sees(page)
    }

    private func sees(_ index: Int) -> Bool {
        guard let page = document?.page(at: index) else { return false }
        return canvas.pdf.visiblePages.contains(page)
    }

    private var hasRoomForTwo: Bool {
        guard let size = document?.page(at: page)?.shownSize else { return false }
        return PDFSpread.fitsTwo(page: size, room: canvas.bounds.size)
    }

    /// The pages to the room there is, times the zoom that is kept.
    private func fit() {
        let view = canvas.pdf
        let whole = view.scaleFactorForSizeToFit
        guard whole > 0 else { return }
        view.minScaleFactor = whole
        view.maxScaleFactor = max(whole * 8, 4)
        if zoom <= 1.01 {
            view.autoScales = true
            view.scaleFactor = whole
        } else {
            view.scaleFactor = whole * zoom
        }
    }

    /// The device was turned, the divider dragged, the bars hidden.
    private func refit(to here: PDFDestination?) {
        guard document != nil else { return }
        if isPaged {
            arrange()
        } else {
            isSetting = true
            fit()
            if let here { canvas.pdf.go(to: here) }
            settle()
            if canvas.pdf.currentPage == nil { arrange() }
        }
    }

    private func zoomedByHand() {
        let view = canvas.pdf
        guard view.scaleFactorForSizeToFit > 0 else { return }
        zoom = max(view.scaleFactor / view.scaleFactorForSizeToFit, 1)
    }

    // MARK: Where the person is

    private func pageChanged() {
        guard !isSetting, let document, let shown = canvas.pdf.currentPage else { return }
        let index = document.index(for: shown)
        guard index != NSNotFound else { return }
        let first = PDFSpread.first(of: index, in: layout, two: showsTwo)
        // The second page of a pair is still where the person is.
        guard first != PDFSpread.first(of: page, in: layout, two: showsTwo) else { return }
        if !isPaged, let arrived, arrived == page, sees(arrived), !canvas.isBeingMoved { return }
        arrived = nil
        page = first
        moved()
    }

    private func moved() {
        remember()
        if isPaged, zoom > 1.01 { keepZoom() }
    }

    /// The view shows each new page whole: zoomed as the last one was, from
    /// its top.
    private func keepZoom() {
        let view = canvas.pdf
        isSetting = true
        fit()
        if let target = document?.page(at: page) {
            let box = target.bounds(for: view.displayBox)
            view.go(to: PDFDestination(page: target, at: CGPoint(x: box.minX, y: box.maxY)))
        }
        isSetting = false
    }

    func go(to index: Int) {
        let wanted = min(max(index, 0), count - 1)
        guard let target = document?.page(at: wanted) else { return }
        page = PDFSpread.first(of: wanted, in: layout, two: showsTwo)
        canvas.pdf.go(to: target)
        settle()
        moved()
    }

    /// One page on or back; two where two stand together.
    func turn(_ forward: Bool) {
        guard let next = PDFSpread.step(forward, from: page, of: count, in: layout, two: showsTwo) else { return }
        go(to: next)
    }

    private func press(_ key: PDFKey) {
        switch key {
        case .right: turn(true)
        case .left: turn(false)
        case .on: isPaged ? turn(true) : scroll(by: 0.9)
        case .back: isPaged ? turn(false) : scroll(by: -0.9)
        case .down: isPaged ? turn(true) : scroll(by: 0.15)
        case .up: isPaged ? turn(false) : scroll(by: -0.15)
        case .start: go(to: 0)
        case .end: go(to: count - 1)
        case .larger: zoom(by: 1.25)
        case .smaller: zoom(by: 0.8)
        case .fit: zoom(by: 0)
        case .find: break
        }
    }

    /// Zero: the page whole again.
    func zoom(by factor: CGFloat) {
        zoom = min(max(zoom * factor, 1), 8)
        fit()
    }

    /// Moves a continuous document by a part of what is seen of it.
    private func scroll(by part: CGFloat) {
        guard let scroll = canvas.pdf.scrollViews.first else { return }
        let low = -scroll.adjustedContentInset.top
        let high = max(
            low, scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom)
        let wanted = scroll.contentOffset.y + scroll.bounds.height * part
        arrived = nil
        scroll.setContentOffset(
            CGPoint(x: scroll.contentOffset.x, y: min(max(wanted, low), high)),
            animated: !UIAccessibility.isReduceMotionEnabled)
    }
}

/// Tells the core where a document is being read, one call after the other:
/// the last thing said is the one that stays.
@MainActor
final class PDFKeeper {
    private let core: any BrowseCore
    private let locationId: Int64
    private let path: String
    private var waiting: (place: ReadingPlace, chosen: Bool)?
    private var writing: Task<Void, Never>?

    init(core: any BrowseCore, locationId: Int64, path: String) {
        self.core = core
        self.locationId = locationId
        self.path = path
    }

    func place() async -> ReadingPlace? {
        try? await core.readingPlace(locationId: locationId, path: path)
    }

    func keep(_ place: ReadingPlace, chosen: Bool) {
        waiting = (place, chosen || waiting?.chosen == true)
        guard writing == nil else { return }
        writing = Task {
            while let next = waiting {
                waiting = nil
                try? await core.setReadingPlace(
                    locationId: locationId, path: path, place: next.place, chosen: next.chosen)
            }
            writing = nil
        }
    }

    func settled() async { await writing?.value }
}

/// Hears the view's notifications for as long as its reader lives.
@MainActor
private final class PDFWatch: NSObject {
    private let changed: () -> Void

    init(_ view: PDFView, changed: @escaping () -> Void) {
        self.changed = changed
        super.init()
        NotificationCenter.default.addObserver(
            self, selector: #selector(heard), name: .PDFViewPageChanged, object: view)
    }

    @objc private func heard() { changed() }
}

/// Reading a file into a document, away from the main thread.
enum PDFFile {
    @concurrent
    static func document(_ content: OpenedFile.Content) async -> sending PDFDocument? {
        switch content {
        case .file(let url): PDFDocument(url: url)
        case .memory(let data): PDFDocument(data: data)
        }
    }
}

extension PDFPage {
    /// Its size as it is shown: turned as the page says.
    var shownSize: CGSize {
        let box = bounds(for: .cropBox).size
        return rotation % 180 == 0 ? box : CGSize(width: box.height, height: box.width)
    }
}

extension UIView {
    /// The scroll views that a system view is made of, the outermost first.
    var scrollViews: [UIScrollView] {
        subviews.flatMap { view in ((view as? UIScrollView).map { [$0] } ?? []) + view.scrollViews }
    }
}
