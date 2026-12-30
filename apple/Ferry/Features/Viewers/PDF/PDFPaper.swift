import PDFKit
import Synchronization

/// A document whose pages can be drawn on another paper: the file is never
/// changed, only the drawing is (SPEC §22.10).
final class PDFShownDocument: PDFDocument, PDFDocumentDelegate {
    enum Paper: Int {
        case white, sepia, gray, black
    }

    private let kept = Atomic(0)

    /// Pages are drawn by the system on threads of its own.
    var paper: Paper {
        get { Paper(rawValue: kept.load(ordering: .relaxed)) ?? .white }
        set { kept.store(newValue.rawValue, ordering: .relaxed) }
    }

    /// Before any page is asked for, or it is one of the system's.
    func takesItsPages() { delegate = self }

    func classForPage() -> AnyClass { PDFShownPage.self }
}

final class PDFShownPage: PDFPage {
    /// Where its pictures are, once it was drawn dark.
    private let pictures = Mutex<[PDFPictures.Outline]?>(nil)

    override func draw(with box: PDFDisplayBox, to context: CGContext) {
        super.draw(with: box, to: context)
        guard let paper = (document as? PDFShownDocument)?.paper, paper != .white else { return }
        context.saveGState()
        defer { context.restoreGState() }
        // To the page's own measure, turned and cut as it is shown.
        transform(context, for: box)
        let all = bounds(for: .mediaBox).union(bounds(for: box)).insetBy(dx: -2, dy: -2)
        func lay(_ mode: CGBlendMode, _ red: CGFloat, _ green: CGFloat, _ blue: CGFloat) {
            context.setBlendMode(mode)
            context.setFillColor(red: red, green: green, blue: blue, alpha: 1)
            context.fill(all)
        }
        if paper == .sepia { return lay(.multiply, 0.965, 0.925, 0.835) }
        // Pictures stay as they were printed.
        for picture in whereItsPicturesAre() {
            context.addRect(all)
            context.addLines(between: picture.corners)
            context.closePath()
            context.clip(using: .evenOdd)
        }
        // White less what is there: every color becomes its opposite.
        lay(.difference, 1, 1, 1)
        if paper == .gray { lay(.screen, 0.18, 0.18, 0.18) }
    }

    private func whereItsPicturesAre() -> [PDFPictures.Outline] {
        pictures.withLock { kept in
            if let kept { return kept }
            let found = pageRef.map { PDFPictures.outlines(of: $0) } ?? []
            kept = found
            return found
        }
    }
}

/// Where the pictures on a page are, read from the instructions that draw
/// it. A page that is mostly picture is a scan: that is the page itself, and
/// is turned dark with the rest.
enum PDFPictures {
    /// More than this of the page, and it is a scan.
    static let scanned: CGFloat = 0.55
    /// More pieces than this are a drawing or a page cut in strips.
    static let most = 40
    /// Smaller than this, it is a letter or an ornament.
    static let least: CGFloat = 24

    /// Its four corners: a picture may stand at a slant.
    struct Outline: Equatable, Sendable {
        let corners: [CGPoint]

        init(_ place: CGAffineTransform) {
            corners = [(0, 0), (1, 0), (1, 1), (0, 1)].map { CGPoint(x: $0.0, y: $0.1).applying(place) }
        }

        var box: CGRect {
            let (x, y) = (corners.map(\.x), corners.map(\.y))
            let (left, low) = (x.min() ?? 0, y.min() ?? 0)
            return CGRect(x: left, y: low, width: (x.max() ?? 0) - left, height: (y.max() ?? 0) - low)
        }
    }

    static func outlines(of page: CGPDFPage) -> [Outline] {
        let box = page.getBoxRect(.cropBox)
        let finder = PDFPictureFinder()
        finder.read(CGPDFContentStreamCreateWithPage(page))
        let area = box.width * box.height
        let seen = finder.found.filter { $0.box.intersects(box) }
        let covered = seen.map { $0.box.intersection(box) }.reduce(0) { $0 + $1.width * $1.height }
        guard area > 0, !finder.isTooMuch, covered < area * scanned else { return [] }
        let large = seen.filter { $0.box.width >= least && $0.box.height >= least }
        return large.count > most ? [] : large
    }
}

private final class PDFPictureFinder {
    private(set) var found: [PDFPictures.Outline] = []
    /// A page may have any number of instructions, and forms in forms.
    private(set) var isTooMuch = false
    private var place = CGAffineTransform.identity
    private var before: [CGAffineTransform] = []
    private var depth = 0
    private var steps = 0
    private static let mostSteps = 200_000

    /// Made once, and only read from then on.
    nonisolated(unsafe) private static let table: CGPDFOperatorTableRef? = {
        guard let table = CGPDFOperatorTableCreate() else { return nil }
        CGPDFOperatorTableSetCallback(table, "q") { _, info in PDFPictureFinder.of(info)?.save() }
        CGPDFOperatorTableSetCallback(table, "Q") { _, info in PDFPictureFinder.of(info)?.restore() }
        CGPDFOperatorTableSetCallback(table, "cm") { scanner, info in PDFPictureFinder.of(info)?.move(scanner) }
        CGPDFOperatorTableSetCallback(table, "Do") { scanner, info in PDFPictureFinder.of(info)?.draw(scanner) }
        // A small picture may stand among the instructions themselves.
        CGPDFOperatorTableSetCallback(table, "EI") { _, info in PDFPictureFinder.of(info)?.add() }
        return table
    }()

    private static func of(_ info: UnsafeMutableRawPointer?) -> PDFPictureFinder? {
        guard let info else { return nil }
        let finder = Unmanaged<PDFPictureFinder>.fromOpaque(info).takeUnretainedValue()
        finder.steps += 1
        if finder.steps > mostSteps { finder.isTooMuch = true }
        return finder.isTooMuch ? nil : finder
    }

    func read(_ stream: CGPDFContentStreamRef) {
        defer { CGPDFContentStreamRelease(stream) }
        guard let table = Self.table else { return }
        let scanner = CGPDFScannerCreate(stream, table, Unmanaged.passUnretained(self).toOpaque())
        defer { CGPDFScannerRelease(scanner) }
        CGPDFScannerScan(scanner)
    }

    private func save() { if before.count < 1000 { before.append(place) } }
    private func restore() { if let last = before.popLast() { place = last } }
    private func add() { found.append(.init(place)) }

    private func move(_ scanner: CGPDFScannerRef) {
        var numbers = [CGPDFReal](repeating: 0, count: 6)
        for index in (0..<6).reversed() {
            guard CGPDFScannerPopNumber(scanner, &numbers[index]) else { return }
        }
        place = Self.transform(numbers).concatenating(place)
    }

    private static func transform(_ n: [CGPDFReal]) -> CGAffineTransform {
        CGAffineTransform(a: n[0], b: n[1], c: n[2], d: n[3], tx: n[4], ty: n[5])
    }

    private func draw(_ scanner: CGPDFScannerRef) {
        var name: UnsafePointer<CChar>?
        guard CGPDFScannerPopName(scanner, &name), let name else { return }
        let content = CGPDFScannerGetContentStream(scanner)
        var stream: CGPDFStreamRef?
        guard let object = CGPDFContentStreamGetResource(content, "XObject", name),
            CGPDFObjectGetValue(object, .stream, &stream), let stream,
            let facts = CGPDFStreamGetDictionary(stream)
        else { return }
        var kind: UnsafePointer<CChar>?
        guard CGPDFDictionaryGetName(facts, "Subtype", &kind), let kind else { return }
        switch String(cString: kind) {
        case "Image":
            // A mask is print in the shape of a picture.
            var isMask: CGPDFBoolean = 0
            if !CGPDFDictionaryGetBoolean(facts, "ImageMask", &isMask) || isMask == 0 { add() }
        case "Form" where depth < 6:
            let (kept, outer) = (place, before)
            depth += 1
            var matrix: CGPDFArrayRef?
            if CGPDFDictionaryGetArray(facts, "Matrix", &matrix), let matrix, CGPDFArrayGetCount(matrix) == 6 {
                var numbers = [CGPDFReal](repeating: 0, count: 6)
                for index in 0..<6 { CGPDFArrayGetNumber(matrix, index, &numbers[index]) }
                place = Self.transform(numbers).concatenating(place)
            }
            var resources: CGPDFDictionaryRef?
            CGPDFDictionaryGetDictionary(facts, "Resources", &resources)
            read(CGPDFContentStreamCreateWithStream(stream, resources ?? facts, content))
            depth -= 1
            (place, before) = (kept, outer)
        default: break
        }
    }
}
