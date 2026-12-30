import PDFKit
import SwiftUI

/// The system's PDF view, and round it what it does not do by itself:
/// hearing of a new size before it is drawn, of a tap on the page, of a
/// zoom by hand, and of the keys (SPEC §22.10).
final class PDFCanvas: UIView, UIGestureRecognizerDelegate {
    let pdf = PDFView()

    /// The room there is changed; the second is where the reader was.
    var resized: ((PDFDestination?) -> Void)?
    /// A tap that hit no link and ended no selection.
    var tapped: (() -> Void)?
    /// The person zoomed, and lifted their fingers.
    var zoomed: (() -> Void)?
    var touched: (() -> Void)?
    var key: ((PDFKey) -> Void)?

    private var size = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .secondarySystemBackground
        pdf.backgroundColor = .secondarySystemBackground
        pdf.pageShadowsEnabled = true
        pdf.accessibilityIdentifier = "viewer.pdf.pages"
        addSubview(pdf)

        let single = UITapGestureRecognizer(target: self, action: #selector(singleTap))
        let double = UITapGestureRecognizer(target: self, action: #selector(zoomEnded))
        double.numberOfTapsRequired = 2
        single.require(toFail: double)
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
        let here = size == .zero ? nil : pdf.currentDestination
        size = bounds.size
        pdf.frame = bounds
        pdf.layoutIfNeeded()
        resized?(here)
    }

    /// Its own recognizers only listen: the system's go on beside them.
    func gestureRecognizer(
        _ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
    ) -> Bool { true }

    @objc private func singleTap(_ recognizer: UITapGestureRecognizer) {
        touched?()
        becomeFirstResponder()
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
        tapped?()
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

    /// Whether a finger moves the pages, or they still move from one.
    var isBeingMoved: Bool { pdf.scrollViews.contains { $0.isTracking || $0.isDragging || $0.isDecelerating } }

    // MARK: Keys (SPEC §22.8)

    override var canBecomeFirstResponder: Bool { true }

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
        touched?()
        key?(pressed)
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
        case .start: [(UIKeyCommand.inputHome, [])]
        case .end: [(UIKeyCommand.inputEnd, [])]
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
