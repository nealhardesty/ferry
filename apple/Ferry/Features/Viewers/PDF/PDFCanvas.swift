import PDFKit
import SwiftUI

/// The system's PDF view, and round it what it does not do by itself:
/// hearing of a new size before it is drawn, of a tap on the page, of a
/// zoom by hand, and of the keys (SPEC §22.10).
final class PDFCanvas: UIView, UIGestureRecognizerDelegate, PDFViewDelegate {
    let pdf: PDFView = PDFPagesView()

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

    private var size = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .secondarySystemBackground
        pdf.backgroundColor = .secondarySystemBackground
        pdf.pageShadowsEnabled = true
        pdf.accessibilityIdentifier = "viewer.pdf.pages"
        pdf.delegate = self
        addSubview(pdf)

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

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0 else { return }
        guard bounds.size != size else { return }
        let here = size == .zero ? nil : place
        size = bounds.size
        pdf.frame = bounds
        pdf.layoutIfNeeded()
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

    /// The room round the pages is as light or dark as they are. By the
    /// style and not only by a color, for the system's page turner keeps one
    /// of its own.
    var paper = ReadingPaper.white {
        didSet {
            overrideUserInterfaceStyle = paper.isDark ? .dark : .unspecified
            backgroundColor = paper.ground
            pdf.backgroundColor = paper.ground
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
    var isBeingMoved: Bool { pdf.scrollViews.contains { $0.isTracking || $0.isDragging || $0.isDecelerating } }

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

/// The system's view takes the keyboard's focus with every new layout, out
/// of a field someone is typing in: here it does not. Selected words still
/// get it, for they have a view of their own inside.
private final class PDFPagesView: PDFView {
    override var canBecomeFirstResponder: Bool { false }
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
