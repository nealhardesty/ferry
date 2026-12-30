import PDFKit
import Synchronization

/// A document whose pages can be drawn dark: light on black. The file is
/// never changed; only the drawing is.
final class PDFShownDocument: PDFDocument, PDFDocumentDelegate {
    private let dark = Atomic(false)

    /// Pages are drawn by the system on threads of its own.
    var isDark: Bool {
        get { dark.load(ordering: .relaxed) }
        set { dark.store(newValue, ordering: .relaxed) }
    }

    /// Before any page is asked for, or it is one of the system's.
    func takesItsPages() { delegate = self }

    func classForPage() -> AnyClass { PDFShownPage.self }
}

final class PDFShownPage: PDFPage {
    override func draw(with box: PDFDisplayBox, to context: CGContext) {
        super.draw(with: box, to: context)
        guard (document as? PDFShownDocument)?.isDark == true else { return }
        // White less what is there: every colour becomes its opposite.
        context.saveGState()
        context.setBlendMode(.difference)
        context.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
        context.fill(bounds(for: .mediaBox).union(bounds(for: box)).insetBy(dx: -2, dy: -2))
        context.restoreGState()
    }
}
