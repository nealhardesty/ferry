import FerryCore
import PDFKit
import SwiftUI

/// The pages of a document on the screen, drawn by the system's PDF view: one
/// of them for a continuous scroll, or a row of them, a spread each, where
/// pages are turned. The system's own way to turn pages can end the app (SPEC
/// §27, 2026-12-30).
///
/// And round it what that view does not do by itself: hearing of a new size
/// before it is drawn, of a tap on the page, of a zoom by hand, and of the
/// keys (SPEC §22.10).
final class PDFCanvas: UIView, UIGestureRecognizerDelegate, PDFViewDelegate, PageRowSource {
    /// The view the person is looking at.
    var pdf: PDFSheet { row.flatMap { sheets[$0.shown] } ?? scrolling }
    /// All pages one under the other.
    let scrolling = PDFSheet()
    private(set) var row: PageRow?
    private var sheets: [Int: PDFSheet] = [:]
    /// Views out of the row, for the next spread: the system lets go of one
    /// only seconds after, and of those of a person who leafs on there would
    /// soon be a hundred (SPEC §27, 2026-12-30).
    private var spare: [PDFSheet] = []
    private var spreads: Spreads?

    /// The room there is changed; the second is where the reader was.
    var resized: ((Place?) -> Void)?
    /// A tap that hit no link and ended no selection.
    var tapped: (() -> Void)?
    /// The same near the left or the right edge: whether it was taken.
    var tappedEdge: ((_ isLeft: Bool) -> Bool)?
    /// The person zoomed, and lifted their fingers.
    var zoomed: (() -> Void)?
    var touched: (() -> Void)?

    /// A finger was held on a link inside the document.
    var heldLink: ((PDFDestination) -> Void)?
    /// Two taps: whether they are on a column to fill the width with.
    var wantsColumn: ((CGPoint) -> Bool)?
    var fitColumn: ((CGPoint) -> Void)?
    /// What to add to the menu over selected words.
    var selectedWords: ((PDFSelection) -> [UIAction])?
    /// The pages have come to rest at a spread.
    var landed: ((Int) -> Void)?
    /// A link leads to a page elsewhere in the document.
    var followed: ((Int) -> Void)?
    /// What a screen reader says of a spread it has turned to.
    var words: ((Int) -> String)?

    private var size = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .secondarySystemBackground
        clipsToBounds = true
        scrolling.accessibilityIdentifier = Self.name
        scrolling.delegate = self
        addSubview(scrolling)

        let single = UITapGestureRecognizer(target: self, action: #selector(singleTap))
        let double = UITapGestureRecognizer(target: self, action: #selector(zoomEnded))
        double.numberOfTapsRequired = 2
        single.require(toFail: double)
        let column = UITapGestureRecognizer(target: self, action: #selector(columnTapped))
        column.numberOfTapsRequired = 2
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(linkHeld))
        hold.minimumPressDuration = 0.4
        for recognizer in [column, hold] {
            recognizer.delegate = self
            addGestureRecognizer(recognizer)
        }
        (self.column, self.hold) = (column, hold)
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(zoomEnded))
        for recognizer in [single, double, pinch] {
            recognizer.delegate = self
            recognizer.cancelsTouchesInView = false
            addGestureRecognizer(recognizer)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// A system view may outlive its owner, and would keep the document.
    isolated deinit { empty() }

    private static let name = "viewer.pdf.pages"

    // MARK: What is shown

    /// How the pages stand where they are turned.
    struct Spreads: Equatable {
        let document: PDFDocument
        let layout: ReadingLayout
        let two: Bool
        let isRightToLeft: Bool

        var count: Int { PDFSpread.place(of: document.pageCount - 1, in: layout, two: two) + 1 }

        func pages(at place: Int) -> [Int] {
            PDFSpread.pages(
                with: PDFSpread.firstPage(at: place, in: layout, two: two), of: document.pageCount, in: layout,
                two: two)
        }
    }

    /// Spreads a swipe apart; made anew only where they stand otherwise, or
    /// are to be drawn again.
    func show(_ wanted: Spreads, at place: Int, anew: Bool = false) {
        if let row, spreads == wanted, !anew { return row.go(to: place, slides: false) }
        cover()
        scrolling.document = nil
        scrolling.isHidden = true
        row?.empty()
        row?.removeFromSuperview()
        // They draw again what they have drawn only once the document is gone.
        if anew { spare.forEach { $0.document = nil } }
        spreads = wanted
        let made = PageRow(count: wanted.count, at: place, keepsNeighbors: true)
        made.source = self
        made.isMirrored = wanted.isRightToLeft
        made.isAnimated = !UIAccessibility.isReduceMotionEnabled
        made.isOnScreen = true
        made.frame = bounds
        row = made
        insertSubview(made, aboveSubview: scrolling)
        made.layoutIfNeeded()
        mark(place)
    }

    /// The whole document in one scroll.
    func showScroll() {
        cover()
        close()
        spare.forEach { $0.document = nil }
        scrolling.isHidden = false
    }

    private weak var covering: UIView?
    /// The spreads as they were before the size they have now.
    private var before: UIView?

    /// What was on screen stays for the moment that new views need to draw,
    /// as when one page becomes two: they would be empty until then.
    private func cover() {
        guard window != nil, spreads != nil || scrolling.document != nil,
            let picture = before ?? (row ?? scrolling).snapshotView(afterScreenUpdates: false)
        else { return }
        covering?.removeFromSuperview()
        covering = picture
        picture.isUserInteractionEnabled = false
        picture.accessibilityElementsHidden = true
        picture.center = CGPoint(x: bounds.midX, y: bounds.midY)
        addSubview(picture)
        UIView.animate(withDuration: 0.15, delay: 0.2) {
            picture.alpha = 0
        } completion: { [weak picture] _ in
            picture?.removeFromSuperview()
        }
    }

    /// Lets go of the spreads, and of the document in them.
    private func close() {
        row?.empty()
        row?.removeFromSuperview()
        row = nil
        spreads = nil
    }

    /// Lets go of all of it.
    func empty() {
        covering?.removeFromSuperview()
        close()
        spare.forEach { $0.empty() }
        spare = []
        scrolling.empty()
    }

    // MARK: Spreads

    /// How far a page is zoomed in, where 1 fits it to the room.
    private(set) var zoom: CGFloat = 1

    /// The same for every spread; the ones beside this begin at their top.
    func zoom(to wanted: CGFloat) {
        zoom = wanted
        for (place, sheet) in sheets { sheet.fit(wanted, fromTop: place != row?.shown) }
    }

    /// The spread on screen, where pages are turned.
    var shownPlace: Int? { row?.shown }

    /// Fits what is on screen, and leaves it at its place.
    func fitShown(_ zoom: CGFloat) { pdf.fit(zoom, fromTop: false) }

    /// Fits every spread to the room, from its top.
    func fit() {
        for sheet in sheets.values { sheet.fit(zoom, fromTop: true) }
    }

    /// The pages have been cut, or are whole again.
    func measureAgain() {
        for sheet in sheets.values { sheet.layoutDocumentView() }
        fit()
    }

    /// What was found, each on the view that has its page.
    var hits: [PDFSelection] = [] {
        didSet {
            if spreads == nil {
                scrolling.highlightedSelections = hits.isEmpty ? nil : hits
            } else {
                for sheet in sheets.values { light(sheet) }
            }
        }
    }

    private func light(_ sheet: PDFSheet) {
        let own = hits.filter { hit in hit.pages.contains { sheet.has($0) } }
        sheet.highlightedSelections = own.isEmpty ? nil : own
    }

    func page(at index: Int) -> UIView {
        let sheet = spare.popLast() ?? PDFSheet()
        sheet.frame = bounds
        sheet.backgroundColor = paper.ground
        guard let spreads else { return sheet }
        sheet.delegate = self
        sheet.strayed = { [weak self] page in self?.followed?(page) }
        sheet.show(spreads.pages(at: index), of: spreads)
        sheet.fit(zoom, fromTop: true)
        light(sheet)
        sheets[index] = sheet
        return sheet
    }

    func dropped(at index: Int) {
        guard let sheet = sheets.removeValue(forKey: index) else { return }
        sheet.leave()
        spare.append(sheet)
    }

    func move(at index: Int, in isIn: Bool, by act: () -> Void) { act() }

    func rested(at index: Int) {
        mark(index)
        for (place, sheet) in sheets where place != index {
            // What was selected goes with its page.
            sheet.clearSelection()
            sheet.fit(zoom, fromTop: true)
        }
        landed?(index)
    }

    func words(at index: Int) -> String { words?(index) ?? "" }

    /// Only the spread on screen is what a test or a screen reader means.
    private func mark(_ index: Int) {
        for (place, sheet) in sheets { sheet.accessibilityIdentifier = place == index ? Self.name : nil }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0 else { return }
        guard bounds.size != size else { return }
        let here = size == .zero ? nil : place
        size = bounds.size
        // One page may become two in the room there is now, or two one.
        if spreads?.layout.isTwoPages == true { before = row?.snapshotView(afterScreenUpdates: false) }
        defer { before = nil }
        if let row {
            // A swipe under way ends here, and the page nearest is there.
            row.frame = bounds
            row.layoutIfNeeded()
        } else {
            scrolling.frame = bounds
            scrolling.layoutIfNeeded()
        }
        resized?(here)
    }

    /// Its own recognizers only listen: the system's go on beside them. But
    /// a finger held down selects a word, and is no tap when it is lifted.
    func gestureRecognizer(
        _ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
    ) -> Bool {
        if recognizer === column || recognizer === hold { return false }
        return !(recognizer is UITapGestureRecognizer && other is UILongPressGestureRecognizer)
    }

    private var column: UIGestureRecognizer?
    private var hold: UIGestureRecognizer?

    /// These two act only where they have something to do; elsewhere two
    /// taps and a held finger are the system's own.
    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        if recognizer === column { return wantsColumn?(recognizer.location(in: pdf)) ?? false }
        if recognizer === hold { return innerLink(at: recognizer.location(in: pdf)) != nil }
        return super.gestureRecognizerShouldBegin(recognizer)
    }

    func gestureRecognizer(
        _ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
    ) -> Bool {
        if other.delegate === self { return false }
        if recognizer === column { return (other as? UITapGestureRecognizer)?.numberOfTapsRequired == 2 }
        if recognizer === hold { return other is UILongPressGestureRecognizer }
        return false
    }

    private func innerLink(at point: CGPoint) -> PDFDestination? {
        guard let page = pdf.page(for: point, nearest: false),
            let link = page.annotation(at: pdf.convert(point, to: page))
        else { return nil }
        return link.destination ?? (link.action as? PDFActionGoTo)?.destination
    }

    @objc private func linkHeld(_ recognizer: UIGestureRecognizer) {
        guard recognizer.state == .began, let target = innerLink(at: recognizer.location(in: pdf)) else { return }
        heldLink?(target)
    }

    @objc private func columnTapped(_ recognizer: UIGestureRecognizer) {
        touched?()
        fitColumn?(recognizer.location(in: pdf))
    }

    override func buildMenu(with builder: any UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard builder.system == .context, let selection = pdf.currentSelection else { return }
        let more = selectedWords?(selection) ?? []
        guard !more.isEmpty else { return }
        builder.insertSibling(UIMenu(title: "", options: .displayInline, children: more), afterMenu: .standardEdit)
    }

    @objc private func singleTap(_ recognizer: UITapGestureRecognizer) {
        touched?()
        // The tap of a key's pane; words selected in it keep their own.
        if pdf.currentSelection == nil { takeKeys() }
        let point = recognizer.location(in: pdf)
        if let page = pdf.page(for: point, nearest: false),
            let annotation = page.annotation(at: pdf.convert(point, to: page)),
            annotation.action != nil || annotation.url != nil || annotation.destination != nil
        {
            return
        }
        if pdf.currentSelection?.string?.isEmpty == false {
            pdf.clearSelection()
            return
        }
        if let isLeft = Self.edge(at: recognizer.location(in: self).x, width: bounds.width),
            tappedEdge?(isLeft) == true
        {
            return
        }
        tapped?()
    }

    /// Which edge a tap is near: about a thumb's width, and never so much
    /// that the middle is hard to meet.
    static func edge(at x: CGFloat, width: CGFloat) -> Bool? {
        let part = min(width * 0.2, 110)
        return x < part ? true : x > width - part ? false : nil
    }

    @objc private func zoomEnded(_ recognizer: UIGestureRecognizer) {
        touched?()
        guard recognizer.state == .ended else { return }
        // Once it has sprung back from beyond its limits.
        Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(450))
            self?.zoomed?()
        }
    }

    /// The room round the pages is as light or dark as they are: by the style
    /// and by its color, in every spread there is or will be.
    var paper = ReadingPaper.white {
        didSet {
            overrideUserInterfaceStyle = paper.isDark ? .dark : .unspecified
            backgroundColor = paper.ground
            for sheet in [scrolling] + spare + sheets.values { sheet.backgroundColor = paper.ground }
        }
    }

    // MARK: What a document may ask for (SPEC §22.10)

    /// A link out of the document goes to the browser, by the rule that
    /// holds for every page Ferry shows; to a program or a file it goes
    /// nowhere.
    nonisolated func pdfViewWillClick(onLink sender: PDFView, with url: URL) {
        MainActor.assumeIsolated {
            guard case .openOutside(let url) = WebSandbox.verdict(for: url, tapped: true, mainFrame: true) else {
                return
            }
            UIApplication.shared.open(url)
        }
    }

    /// To another file, which a document from anywhere has no say in.
    nonisolated func pdfViewOpenPDF(_ sender: PDFView, forRemoteGoToAction action: PDFActionRemoteGoTo) {}

    /// Whether a finger moves the pages, or they still move from one.
    var isBeingMoved: Bool { row?.isMoving == true || pdf.scrollViews.contains { $0.isMoving } }

    // MARK: Where the scroll is

    /// What of the document lies at the top of the view.
    struct Place {
        let page: PDFPage
        let point: CGPoint
    }

    /// Below what the bars cover.
    private var top: CGPoint { CGPoint(x: 0, y: pdf.scrollViews.first?.adjustedContentInset.top ?? 0) }

    var place: Place? {
        pdf.page(for: top, nearest: true).map { Place(page: $0, point: pdf.convert(top, to: $0)) }
    }

    /// Scrolls so that it lies there again. PDFKit's own way, to go to its
    /// `currentDestination`, misses by up to a page (iOS 27.3).
    func go(to place: Place) {
        guard let scroll = pdf.scrollViews.first else { return }
        pdf.layoutDocumentView()
        pdf.layoutIfNeeded()
        let now = pdf.convert(place.point, from: place.page)
        let inset = scroll.adjustedContentInset
        let most = CGPoint(
            x: scroll.contentSize.width - scroll.bounds.width + inset.right,
            y: scroll.contentSize.height - scroll.bounds.height + inset.bottom)
        scroll.contentOffset = CGPoint(
            x: max(min(scroll.contentOffset.x + now.x - top.x, most.x), -inset.left),
            y: max(min(scroll.contentOffset.y + now.y - top.y, most.y), -inset.top))
    }

    // MARK: Keys (SPEC §22.8)

    var key: ((PDFKey) -> Void)?
    /// Whether the keys are for this one: the file on screen, or of two
    /// panes the one touched last.
    private var wantsKeys = false

    func takeKeys(_ on: Bool = true) {
        wantsKeys = on
        if !on { resignFirstResponder() } else if window != nil { becomeFirstResponder() }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil, wantsKeys { becomeFirstResponder() }
    }

    override var canBecomeFirstResponder: Bool { true }

    /// None: opening the viewer's menu brings up the screen's keyboard for
    /// whatever has the focus, though nothing here takes text (iOS 27.3).
    private let noKeyboard = UIView(frame: .zero)
    override var inputView: UIView? { noKeyboard }

    override var keyCommands: [UIKeyCommand]? {
        PDFKey.allCases.flatMap { key in
            key.inputs.map { input, modifiers in
                let command = UIKeyCommand(
                    title: "", action: #selector(keyPressed), input: input, modifierFlags: modifiers,
                    propertyList: key.rawValue)
                command.wantsPriorityOverSystemBehavior = true
                return command
            }
        }
    }

    @objc private func keyPressed(_ command: UIKeyCommand) {
        guard let name = command.propertyList as? String, let pressed = PDFKey(rawValue: name) else { return }
        key?(pressed)
    }
}

/// The system's view of a document, or of one spread of it.
///
/// It takes the keyboard's focus with every new layout, out of a field
/// someone is typing in: here it does not. Selected words still get it, for
/// they have a view of their own inside.
final class PDFSheet: PDFView {
    override var canBecomeFirstResponder: Bool { false }

    /// The view has gone to a page that is not its own, as when a link was
    /// tapped; it is back already.
    var strayed: ((Int) -> Void)?
    /// The pages that stand here, counted from 0; none where all of them do.
    private(set) var own: [Int] = []
    private var isGoing = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .secondarySystemBackground
        pageShadowsEnabled = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    private var spreads: PDFCanvas.Spreads?

    /// One spread, and nothing else of the document.
    func show(_ pages: [Int], of wanted: PDFCanvas.Spreads) {
        if spreads == nil {
            NotificationCenter.default.addObserver(
                self, selector: #selector(changed), name: .PDFViewPageChanged, object: self)
        }
        for index in pages { wanted.document.page(at: index)?.lockFields() }
        own = pages
        isGoing = true
        if spreads != wanted || document == nil {
            // From right to left the first pair stands the wrong way round
            // unless the view gets its document after the rest.
            document = nil
            displayMode = wanted.two ? .twoUp : .singlePage
            displaysAsBook = wanted.two && wanted.layout == .doubleTitle
            displaysRTL = wanted.isRightToLeft
            displayDirection = .horizontal
            document = wanted.document
            spreads = wanted
        }
        goHome()
    }

    /// Out of the row, to be used for another spread.
    func leave() {
        strayed = nil
        highlightedSelections = nil
        clearSelection()
        accessibilityIdentifier = nil
    }

    /// Lets go of the document.
    func empty() {
        NotificationCenter.default.removeObserver(self)
        leave()
        own = []
        spreads = nil
        document = nil
    }

    func has(_ page: PDFPage) -> Bool { document.map { own.contains($0.index(for: page)) } ?? false }

    /// A page to the room there is, times this. The top of what is read
    /// first is where it begins.
    func fit(_ zoom: CGFloat, fromTop: Bool) {
        let whole = scaleFactorForSizeToFit
        guard whole > 0 else { return }
        minScaleFactor = whole
        maxScaleFactor = max(whole * 8, 4)
        let wanted = zoom <= 1.01 ? whole : whole * zoom
        if zoom <= 1.01 { autoScales = true }
        if abs(scaleFactor - wanted) > 0.0001 { scaleFactor = wanted }
        guard fromTop, zoom > 1.01, let scroll = scrollViews.first else { return }
        layoutIfNeeded()
        let right = max(scroll.contentSize.width - scroll.bounds.width, 0)
        scroll.contentOffset = CGPoint(x: own.count == 2 && displaysRTL ? right : 0, y: 0)
    }

    // MARK: It stays where it is

    private func goHome() {
        guard let first = own.first, let page = document?.page(at: first) else { return }
        isGoing = true
        super.go(to: page)
        isGoing = false
    }

    /// A tap on a link moves the view by itself. Its pages are its own: the
    /// row turns instead.
    override func go(to destination: PDFDestination) {
        guard let target = destination.page else { return super.go(to: destination) }
        guard !stray(to: target) else { return }
        let point = destination.point
        guard !own.isEmpty, !isGoing, point.x < CGFloat(kPDFDestinationUnspecifiedValue),
            point.y < CGFloat(kPDFDestinationUnspecifiedValue)
        else { return super.go(to: destination) }
        move { scroll in
            let there = scroll.convert(convert(point, from: target), from: self)
            return CGRect(origin: there, size: scroll.bounds.size)
        }
    }

    override func go(to selection: PDFSelection) {
        guard let page = selection.pages.first(where: { has($0) }) else { return super.go(to: selection) }
        go(to: selection.bounds(for: page), on: page)
    }

    override func go(to box: CGRect, on page: PDFPage) {
        guard !own.isEmpty, has(page) else { return super.go(to: box, on: page) }
        move { scroll in scroll.convert(convert(box, from: page), from: self).insetBy(dx: -40, dy: -60) }
    }

    /// Within the spread. The system's own way there fits the page to the
    /// room again where pages are turned (SPEC §27, 2026-12-31).
    private func move(to place: (UIScrollView) -> CGRect) {
        guard let scroll = scrollViews.first else { return }
        layoutIfNeeded()
        // Not past the edges, and not at all where it is seen already.
        let whole = CGRect(origin: .zero, size: scroll.contentSize)
        let wanted = place(scroll)
        let x = min(max(wanted.minX, 0), max(whole.maxX - wanted.width, 0))
        let y = min(max(wanted.minY, 0), max(whole.maxY - wanted.height, 0))
        scroll.scrollRectToVisible(CGRect(x: x, y: y, width: wanted.width, height: wanted.height), animated: false)
    }

    /// Whatever else moves it, by a way that is not known here.
    @objc private func changed() {
        guard let page = currentPage, stray(to: page) else { return }
        goHome()
    }

    /// Whether that is a page of another spread, which is then told.
    private func stray(to page: PDFPage) -> Bool {
        guard !isGoing, !own.isEmpty, let index = document?.index(for: page), index != NSNotFound,
            !own.contains(index)
        else { return false }
        strayed?(index)
        return true
    }
}

extension PDFPage {
    /// The fields of a form are shown as they are, not filled in: what was
    /// typed would be gone, since the file is never written.
    func lockFields() {
        for field in annotations where field.type == "Widget" { field.isReadOnly = true }
    }
}

/// What a key does in a document.
enum PDFKey: String, CaseIterable {
    case left, right, up, down, on, back, start, end, larger, smaller, fit, find

    var inputs: [(String, UIKeyModifierFlags)] {
        switch self {
        case .left: [(UIKeyCommand.inputLeftArrow, [])]
        case .right: [(UIKeyCommand.inputRightArrow, [])]
        case .up: [(UIKeyCommand.inputUpArrow, [])]
        case .down: [(UIKeyCommand.inputDownArrow, [])]
        case .on: [(" ", []), (UIKeyCommand.inputPageDown, [])]
        case .back: [(" ", .shift), (UIKeyCommand.inputPageUp, [])]
        case .start: [(UIKeyCommand.inputHome, []), (UIKeyCommand.inputUpArrow, .command)]
        case .end: [(UIKeyCommand.inputEnd, []), (UIKeyCommand.inputDownArrow, .command)]
        case .larger: [("+", .command), ("=", .command)]
        case .smaller: [("-", .command)]
        case .fit: [("0", .command)]
        case .find: [("f", .command)]
        }
    }
}

/// The canvas in SwiftUI. The reader keeps it: made anew by a change of
/// the screen around it, it is the same one at the same page.
struct PDFCanvasView: UIViewRepresentable {
    let canvas: PDFCanvas

    func makeUIView(context: Context) -> PDFCanvas { canvas }
    func updateUIView(_ view: PDFCanvas, context: Context) {}
}
