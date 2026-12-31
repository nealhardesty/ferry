import FerryCore
import Observation
import PDFKit
import SwiftUI

/// One open PDF: its pages, how they stand, and where the person is (SPEC
/// §22.10). Each pane has its own, also for the same file.
///
/// It tells the canvas what to show: the whole document in one scroll, or
/// spreads in a row, a swipe apart.
@MainActor
@Observable
final class PDFReader {
    enum State: Equatable {
        case opening
        case ready
        /// It asks for a password; whether one was tried that is not it.
        case locked(wrong: Bool)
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

    /// Pages go on to the left: a book of Arabic, or of Japanese.
    private(set) var isRightToLeft = false
    private(set) var trimsMargins = false
    private(set) var isDark = false
    /// Bookmarked pages, counted from 0.
    private(set) var bookmarks: [Int] = []
    /// Where a link or a jump was followed from, to go back to.
    private(set) var cameFrom: Int?
    /// Another version of the file has taken its place since.
    var isReplaced = false
    var isFinding = false
    /// Grows with every turned page and every touch.
    private(set) var stirred = 0
    /// Told of the same, for the vault the file may be in. Not observed by
    /// the viewer, which would be drawn again with every page.
    @ObservationIgnored var used: (() -> Void)?
    let search = PDFSearch()
    @ObservationIgnored private(set) var images: PDFImages?
    /// Whether anything may be written down for it: nothing in a vault, nor
    /// for an entry of a zip.
    let canBookmark: Bool

    /// Every reader there is: two may show the same file, and dark pages
    /// are for all.
    private static let all = NSHashTable<PDFReader>.weakObjects()
    @ObservationIgnored private let core: (any BrowseCore & SetupCore)?
    @ObservationIgnored private var turnsSince = 0
    /// The pages as the document has them, of those that are cut.
    @ObservationIgnored private var whole: [Int: CGRect] = [:]
    @ObservationIgnored private var trimming: Task<Void, Never>?
    @ObservationIgnored private var sleeping: Task<Void, Never>?

    /// What remembers the place; none for an entry of a zip.
    @ObservationIgnored private let keeper: PDFKeeper?
    @ObservationIgnored private var isBeingRead = false
    @ObservationIgnored let canvas = PDFCanvas()
    @ObservationIgnored private(set) var document: PDFDocument?
    /// Until its pages are shown: a password may have to come first.
    @ObservationIgnored private var content: OpenedFile.Content?
    /// How far a page is zoomed in, where 1 fits it to the room.
    @ObservationIgnored private var zoom: CGFloat = 1
    /// What the scroll says of itself while it is being set is not the person.
    @ObservationIgnored private var isSetting = false
    /// Where the scroll has been sent and may still show another page.
    @ObservationIgnored private var settling: Task<Void, Never>?
    /// The page gone to in a continuous document, while it is still seen:
    /// the last one never comes to the top, and is the page all the same.
    @ObservationIgnored private var arrived: Int?
    @ObservationIgnored private var watch: PDFWatch?

    init(item: BrowseItem, core: (any BrowseCore & SetupCore)? = nil, keepsBookmarks: Bool = true) {
        self.item = item
        self.core = core
        canBookmark = keepsBookmarks && core != nil
        keeper = core.map { PDFKeeper(core: $0, locationId: item.locationId, path: item.path) }
        canvas.resized = { [weak self] here in self?.refit(to: here) }
        canvas.key = { [weak self] in self?.press($0) }
        canvas.zoomed = { [weak self] in self?.zoomedByHand() }
        canvas.touched = { [weak self] in self?.stayAwake() }
        canvas.landed = { [weak self] in self?.landed(at: $0) }
        canvas.followed = { [weak self] in self?.follow(to: $0) }
        canvas.words = { [weak self] in self?.words(at: $0) ?? "" }
        search.document = { [weak self] in self?.document }
        search.startPage = { [weak self] in self?.page ?? 0 }
        search.show = { [weak self] in self?.show(found: $0, current: $1) }
        Self.all.add(self)
        watch = PDFWatch(canvas.scrolling) { [weak self] in self?.pageChanged() }
    }

    // MARK: Opening

    func open(_ content: OpenedFile.Content) async {
        guard document == nil else { return }
        if let kept = await keeper?.place() {
            layout = kept.layout
            page = Int(kept.page)
            isRightToLeft = kept.rightToLeft
            trimsMargins = kept.trimMargins
        }
        if let core, canBookmark {
            bookmarks = ((try? await core.readingBookmarks(locationId: item.locationId, path: item.path)) ?? [])
                .map(Int.init)
        }
        if let core { isDark = (try? await core.settingJSON(key: Self.darkKey)) == "true" }
        await take(content)
    }

    /// Another version of the same file, at the page the person is at.
    func replace(with content: OpenedFile.Content) async {
        trimming?.cancel()
        endFinding()
        cameFrom = nil
        isReplaced = false
        whole = [:]
        await take(content)
    }

    private func take(_ content: OpenedFile.Content) async {
        self.content = content
        guard let found = await PDFFile.document(content), found.isLocked || found.pageCount > 0 else {
            state = .unreadable
            return
        }
        document = found
        if found.isLocked { state = .locked(wrong: false) } else { await showPages(password: nil) }
    }

    /// The password is used here, and kept nowhere: not for the next time,
    /// and not by the reader.
    func unlock(_ password: String) async {
        guard let document, document.isLocked else { return }
        guard document.unlock(withPassword: password), !document.isLocked, document.pageCount > 0 else {
            state = .locked(wrong: true)
            return
        }
        await showPages(password: password)
    }

    private func showPages(password: String?) async {
        guard let document else { return }
        images = content.flatMap { PDFImages($0, password: password) }
        content = nil
        count = document.pageCount
        // It may have become shorter since.
        page = min(page, count - 1)
        (document as? PDFShownDocument)?.isDark = isDark
        canvas.isDark = isDark
        state = .ready
        arrange()
        if trimsMargins { trim() }
    }

    /// It is on screen, and not only made ready beside the file that is.
    func beginReading() {
        guard !isBeingRead else { return }
        isBeingRead = true
        remember()
        stayAwake()
        canvas.takeKeys()
    }

    /// It has left the screen.
    func endReading() {
        isBeingRead = false
        sleeping?.cancel()
        ScreenAwake.hold(false, for: self)
        endFinding()
        canvas.takeKeys(false)
    }

    /// The screen stays on while a document is read, and until ten minutes
    /// after the last touch: someone who fell asleep over it does not find
    /// the battery empty.
    private func stayAwake() {
        guard isBeingRead else { return }
        stirred += 1
        used?()
        ScreenAwake.hold(true, for: self)
        sleeping?.cancel()
        sleeping = Task { [weak self] in
            try? await Task.sleep(for: .seconds(600))
            guard !Task.isCancelled else { return }
            if let self { ScreenAwake.hold(false, for: self) } else { ScreenAwake.refresh() }
        }
    }

    /// Whether everything said so far has been written down: for tests.
    func isRemembered() async { await keeper?.settled() }

    private func remember(chosen: Bool = false) {
        guard isBeingRead || chosen, state == .ready else { return }
        keeper?.keep(
            ReadingPlace(
                layout: layout, page: UInt32(page), rightToLeft: isRightToLeft, trimMargins: trimsMargins),
            chosen: chosen)
    }

    // MARK: How the pages stand

    func choose(_ wanted: ReadingLayout) {
        guard wanted != layout else { return }
        layout = wanted
        zoom = 1
        arrange()
        remember(chosen: true)
    }

    func setRightToLeft(_ on: Bool) {
        isRightToLeft = on
        arrange()
        remember()
    }

    func setTrimsMargins(_ on: Bool) {
        trimsMargins = on
        remember()
        if on { trim() } else { untrim() }
    }

    static let darkKey = "reading.dark_pages"

    /// For every document, now and later.
    func setDark(_ on: Bool) {
        for reader in Self.all.allObjects { reader.showDark(on) }
        if let core { Task { try? await core.setSetting(key: Self.darkKey, json: on ? "true" : "false") } }
    }

    private func showDark(_ on: Bool) {
        guard on != isDark else { return }
        isDark = on
        canvas.isDark = on
        guard state == .ready, let shown = document as? PDFShownDocument else { return }
        shown.isDark = on
        // The view keeps pictures of the pages it has drawn: it forgets
        // them only with the document.
        let here = canvas.place
        arrange(anew: true)
        if !isPaged, let here { canvas.go(to: here) }
    }

    // MARK: Margins (SPEC §22.10)

    /// Measures the pages away from the main thread: first the ones near by
    /// and a few from all over, which say how the document is usually
    /// printed, then the rest, and shows them cut all at once each time.
    private func trim() {
        trimming?.cancel()
        guard let images, let document else { return }
        trimming = Task { [weak self, count, page] in
            let near = Set(max(page - 6, 0)...min(page + 6, count - 1))
            let few = Set(stride(from: 0, to: count, by: max(count / 24, 1)).flatMap { [$0, min($0 + 1, count - 1)] })
            var boxes: [Int: CGRect] = [:]
            func measure(_ pages: [Int]) async {
                for index in pages where !Task.isCancelled && boxes[index] == nil {
                    boxes[index] = await images.filled(of: index)
                }
            }
            await measure(near.union(few).sorted())
            let usual = [0, 1].map { side in
                // The title page is unlike any other.
                PDFTrim.usual(boxes.filter { $0.key % 2 == side && $0.key > 0 }.sorted { $0.key < $1.key }.map(\.value))
            }
            guard !Task.isCancelled else { return }
            self?.cut(near.union(few), in: document, boxes, usual)
            await measure(Array(0..<count))
            guard !Task.isCancelled else { return }
            self?.cut(Set(0..<count), in: document, boxes, usual)
        }
    }

    private func cut(_ pages: Set<Int>, in document: PDFDocument, _ boxes: [Int: CGRect], _ usual: [CGRect?]) {
        guard document === self.document, trimsMargins else { return }
        for index in pages {
            guard let page = document.page(at: index) else { continue }
            let whole = whole[index] ?? page.bounds(for: .cropBox)
            self.whole[index] = whole
            page.setBounds(PDFTrim.box(page: whole, filled: boxes[index], usual: usual[index % 2]), for: .cropBox)
        }
        arrangeAgain()
    }

    private func untrim() {
        trimming?.cancel()
        for (index, box) in whole { document?.page(at: index)?.setBounds(box, for: .cropBox) }
        whole = [:]
        arrangeAgain()
    }

    /// The same place, after the pages changed their size.
    private func arrangeAgain() {
        guard !isPaged else {
            // Smaller pages may leave room for two.
            return hasRoomForTwo == showsTwo || !layout.isTwoPages ? canvas.measureAgain() : arrange()
        }
        let here = canvas.place
        arrange()
        if let here { canvas.go(to: here) }
    }

    // MARK: Bookmarks

    func setBookmark(_ on: Bool, on page: Int) {
        guard canBookmark, let core else { return }
        Task {
            guard
                let now = try? await core.setReadingBookmark(
                    locationId: item.locationId, path: item.path, page: UInt32(page), on: on)
            else { return }
            for reader in Self.all.allObjects
            where reader.canBookmark && reader.item.locationId == item.locationId && reader.item.path == item.path {
                reader.bookmarks = now.map(Int.init)
            }
        }
    }

    /// The bookmarked pages among those on screen.
    var bookmarkHere: Int? { shownPages.first { bookmarks.contains($0) } }
    var shownPages: [Int] { PDFSpread.pages(with: page, of: count, in: layout, two: showsTwo) }

    // MARK: Search

    private func show(found: [PDFSelection], current: PDFSelection?) {
        for one in found { one.color = one === current ? .systemOrange : .systemYellow }
        canvas.hits = found
        guard let current, let target = current.pages.first else { return }
        if let index = document?.index(for: target), index != NSNotFound, !shownPages.contains(index) {
            go(to: index)
        }
        guard !isPaged else {
            // Where a page is zoomed in the words may be out of sight. While
            // a finger turns the pages they are brought there afterwards.
            sought = current
            if !canvas.isBeingMoved { bringSought() }
            return
        }
        canvas.pdf.go(to: current)
        // Near the top: further down the screen's keyboard may lie over it.
        let left = canvas.pdf.convert(CGPoint.zero, to: target).x
        canvas.go(to: .init(page: target, point: CGPoint(x: left, y: current.bounds(for: target).maxY + 60)))
    }

    func endFinding() {
        let wasFinding = isFinding
        isFinding = false
        if wasFinding, isBeingRead { canvas.takeKeys() }
        search.end()
    }

    private var isPaged: Bool { layout != .continuous }

    // MARK: What the canvas is told

    /// The place found in the text, to be brought into view.
    @ObservationIgnored private var sought: PDFSelection?

    private func bringSought() {
        guard let found = sought else { return }
        guard let page = found.pages.first, let index = document?.index(for: page), shownPages.contains(index) else {
            // Something else was asked for since.
            sought = nil
            return
        }
        guard canvas.shownPlace == PDFSpread.place(of: index, in: layout, two: showsTwo) else { return }
        sought = nil
        canvas.pdf.go(to: found)
    }

    /// Sets the canvas up for the layout, at the page the person is at.
    /// `anew` where the pages are to be drawn again.
    private func arrange(anew: Bool = false) {
        guard state == .ready, let document, canvas.bounds.width > 0 else { return }
        settling?.cancel()
        showsTwo = layout.isTwoPages && hasRoomForTwo
        if isPaged {
            isSetting = false
            if canvas.zoom != zoom { canvas.zoom(to: zoom) }
            canvas.show(
                .init(document: document, layout: layout, two: showsTwo, isRightToLeft: isRightToLeft), at: place,
                anew: anew)
        } else {
            arrangeScroll(document, anew: anew)
            settle()
        }
        canvas.hits = canvas.hits
    }

    private func arrangeScroll(_ document: PDFDocument, anew: Bool) {
        guard let target = document.page(at: page) else { return }
        isSetting = true
        canvas.showScroll()
        let view = canvas.scrolling
        if anew { view.document = nil }
        // Not before it has its size: without one the view offers every
        // page of the document to the screen reader at once.
        view.frame = canvas.bounds
        if view.document !== document { view.document = document }
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.layoutDocumentView()
        fit()
        view.go(to: target)
        lockForms()
    }

    /// Which spread the person is at.
    private var place: Int { PDFSpread.place(of: page, in: layout, two: showsTwo) }

    /// The pages have come to rest, whoever turned them.
    private func landed(at spread: Int) {
        guard isPaged, spread != place else { return bringSought() }
        turnsSince += 1
        page = PDFSpread.firstPage(at: spread, in: layout, two: showsTwo)
        sought = nil
        moved()
    }

    /// A link inside the document.
    private func follow(to index: Int) {
        guard index != page else { return }
        if abs(index - page) > 2 { left(page) } else { turnsSince += 1 }
        go(to: index)
    }

    /// The scroll takes a new layout and a jump in its own time, and says it
    /// is at the first page until then: it is believed only once it has got
    /// where it was sent.
    private func settle() {
        isSetting = true
        arrived = page
        settling?.cancel()
        settling = Task { [weak self] in
            for _ in 0..<50 {
                try? await Task.sleep(for: .milliseconds(40))
                guard !Task.isCancelled, let self, let document = self.document else { return }
                // The person goes on by themselves.
                if self.canvas.isBeingMoved { break }
                if let shown = self.canvas.scrolling.currentPage, self.isHere(document.index(for: shown)) { break }
                if let target = document.page(at: self.page) { self.canvas.scrolling.go(to: target) }
            }
            guard !Task.isCancelled else { return }
            self?.isSetting = false
        }
    }

    private func isHere(_ index: Int) -> Bool { index == page || sees(page) }

    private func sees(_ index: Int) -> Bool {
        guard let page = document?.page(at: index) else { return false }
        return canvas.scrolling.visiblePages.contains(page)
    }

    private var hasRoomForTwo: Bool {
        guard let size = document?.page(at: page)?.shownSize else { return false }
        return PDFSpread.fitsTwo(page: size, room: canvas.bounds.size)
    }

    /// The pages to the room there is, times the zoom that is kept.
    private func fit() { canvas.fitShown(zoom) }

    /// The device was turned, the divider dragged, the bars hidden.
    private func refit(to here: PDFCanvas.Place?) {
        guard document != nil, state == .ready else { return }
        if isPaged {
            // A swipe under way has ended at the page it was nearest to.
            if let spread = canvas.shownPlace, spread != place { landed(at: spread) }
            // The layout is made anew only where one page becomes two.
            if canvas.shownPlace == nil || (layout.isTwoPages && hasRoomForTwo) != showsTwo {
                arrange()
            } else {
                canvas.fit()
            }
        } else {
            isSetting = true
            fit()
            if let here { canvas.go(to: here) }
            settle()
            if canvas.scrolling.currentPage == nil { arrange() }
        }
    }

    private func zoomedByHand() {
        let view = canvas.pdf
        guard view.scaleFactorForSizeToFit > 0 else { return }
        zoom = max(view.scaleFactor / view.scaleFactorForSizeToFit, 1)
        if isPaged { canvas.zoom(to: zoom) }
    }

    // MARK: Where the person is

    /// The scroll has come to another page.
    private func pageChanged() {
        guard !isPaged, !isSetting, let document, let shown = canvas.scrolling.currentPage else { return }
        let index = document.index(for: shown)
        guard index != NSNotFound, index != page else { return }
        if let arrived, arrived == page, sees(arrived), !canvas.isBeingMoved { return }
        arrived = nil
        // No finger moved it there and Ferry did not: a link was followed.
        if abs(index - page) > 2, !canvas.isBeingMoved { left(page) } else { turnsSince += 1 }
        page = index
        moved()
    }

    private func moved() {
        // Someone who reads on, or came back by themselves, has arrived.
        if turnsSince > 5 || page == cameFrom { cameFrom = nil }
        lockForms()
        remember()
        stayAwake()
    }

    /// To a page from a list or by its number: the way back is offered.
    func jump(to index: Int) {
        guard index != page else { return }
        left(page)
        go(to: index)
    }

    func goBack() {
        guard let back = cameFrom else { return }
        cameFrom = nil
        go(to: back)
    }

    private func left(_ page: Int) {
        cameFrom = page
        turnsSince = 0
    }

    /// Of the scroll; a spread sees to its own.
    private func lockForms() {
        if !isPaged { canvas.scrolling.visiblePages.forEach { $0.lockFields() } }
    }

    func go(to index: Int) { go(to: index, slides: false) }

    private func go(to index: Int, slides: Bool) {
        let wanted = min(max(index, 0), count - 1)
        guard let target = document?.page(at: wanted) else { return }
        page = PDFSpread.first(of: wanted, in: layout, two: showsTwo)
        if isPaged {
            canvas.row?.go(to: place, slides: slides)
        } else {
            // From here on the scroll's own word does not count.
            isSetting = true
            canvas.scrolling.go(to: target)
            settle()
        }
        moved()
    }

    /// What a screen reader says of a spread it has turned to.
    private func words(at spread: Int) -> String {
        let pages = PDFSpread.pages(
            with: PDFSpread.firstPage(at: spread, in: layout, two: showsTwo), of: count, in: layout, two: showsTwo)
        guard let first = pages.first, let last = pages.last, first != last else {
            return String(localized: "Page \((pages.first ?? 0) + 1) of \(count)")
        }
        return String(localized: "Pages \(first + 1) and \(last + 1) of \(count)")
    }

    /// One page on or back; two where two stand together.
    func turn(_ forward: Bool) {
        guard let next = PDFSpread.step(forward, from: page, of: count, in: layout, two: showsTwo) else { return }
        go(to: next, slides: true)
    }

    private func press(_ key: PDFKey) {
        stayAwake()
        switch key {
        // The way the pages lie.
        case .right: turn(!(isPaged && isRightToLeft))
        case .left: turn(isPaged && isRightToLeft)
        case .on: isPaged ? turn(true) : scroll(by: 0.9)
        case .back: isPaged ? turn(false) : scroll(by: -0.9)
        case .down: isPaged ? turn(true) : scroll(by: 0.15)
        case .up: isPaged ? turn(false) : scroll(by: -0.15)
        case .start: go(to: 0)
        case .end: go(to: count - 1)
        case .larger: zoom(by: 1.25)
        case .smaller: zoom(by: 0.8)
        case .fit: zoom(by: 0)
        case .find: isFinding = true
        }
    }

    /// Zero: the page whole again.
    func zoom(by factor: CGFloat) {
        zoom = min(max(zoom * factor, 1), 8)
        if isPaged { canvas.zoom(to: zoom) } else { fit() }
    }

    /// Moves a continuous document by a part of what is seen of it.
    private func scroll(by part: CGFloat) {
        guard let scroll = canvas.scrolling.scrollViews.first else { return }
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
        let found: PDFShownDocument? =
            switch content {
            case .file(let url): PDFShownDocument(url: url)
            case .memory(let data): PDFShownDocument(data: data)
            }
        found?.takesItsPages()
        return found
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
