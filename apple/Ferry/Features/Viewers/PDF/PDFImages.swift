import CoreGraphics
import Foundation

/// Draws a document's pages small, away from the main thread, from a copy
/// of its own that it reads: the pictures in Contents, and where on a page
/// there is anything at all (SPEC §22.10).
actor PDFImages {
    private let document: CGPDFDocument
    private var kept: [Int: CGImage] = [:]
    private var order: [Int] = []
    /// Pictures kept: some screens of them, whatever the document's length.
    private static let most = 80

    init?(_ content: OpenedFile.Content, password: String?) {
        let found: CGPDFDocument? =
            switch content {
            case .file(let url): CGPDFDocument(url as CFURL)
            case .memory(let data): CGDataProvider(data: data as CFData).flatMap { CGPDFDocument($0) }
            }
        guard let found else { return nil }
        if !found.isUnlocked, !found.unlockWithPassword(""), !found.unlockWithPassword(password ?? "") { return nil }
        document = found
    }

    /// A page, at most `side` pixels long.
    func picture(of index: Int, side: Int) -> CGImage? {
        // Asked for small first, and larger now: drawn again.
        if let found = kept[index], max(found.width, found.height) + 2 >= side { return found }
        guard let page = document.page(at: index + 1) else { return nil }
        let box = page.getBoxRect(.cropBox)
        let turned = page.rotationAngle % 180 != 0
        let size = turned ? CGSize(width: box.height, height: box.width) : box.size
        guard size.width > 0, size.height > 0 else { return nil }
        let scale = CGFloat(side) / max(size.width, size.height)
        let room = CGRect(x: 0, y: 0, width: (size.width * scale).rounded(), height: (size.height * scale).rounded())
        guard let context = Self.canvas(room.size, colour: true) else { return nil }
        // The transform makes pages smaller and never larger.
        if scale > 1 { context.scaleBy(x: scale, y: scale) }
        let target = scale > 1 ? CGRect(origin: .zero, size: size) : room
        context.concatenate(page.getDrawingTransform(.cropBox, rect: target, rotate: 0, preserveAspectRatio: true))
        context.clip(to: box)
        context.drawPDFPage(page)
        guard let made = context.makeImage() else { return nil }
        if kept.updateValue(made, forKey: index) == nil { order.append(index) }
        if order.count > Self.most { kept[order.removeFirst()] = nil }
        return made
    }

    /// A page for once, larger, and not kept.
    func large(of index: Int, side: Int = 2400) -> CGImage? {
        let before = kept.removeValue(forKey: index)
        defer {
            kept[index] = before
            if before == nil { order.removeAll { $0 == index } }
        }
        return picture(of: index, side: side)
    }

    /// The part of a page that has something on it, in the page's own
    /// measure, or `nil` for an empty one.
    func filled(of index: Int) -> CGRect? {
        guard let page = document.page(at: index + 1) else { return nil }
        let box = page.getBoxRect(.cropBox)
        guard box.width > 0, box.height > 0 else { return nil }
        let scale = 200 / max(box.width, box.height)
        let size = CGSize(width: (box.width * scale).rounded(.up), height: (box.height * scale).rounded(.up))
        guard let context = Self.canvas(size, colour: false) else { return nil }
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: -box.minX, y: -box.minY)
        context.clip(to: box)
        context.drawPDFPage(page)
        guard let bytes = context.data else { return nil }
        let (width, height, row) = (context.width, context.height, context.bytesPerRow)
        let pixels = bytes.bindMemory(to: UInt8.self, capacity: row * height)
        guard let found = PDFTrim.filled(width: width, height: height, at: { pixels[$1 * row + $0] }) else {
            return nil
        }
        // The first row of the pixels is the top of the page.
        return CGRect(
            x: box.minX + found.minX / scale, y: box.maxY - found.maxY / scale, width: found.width / scale,
            height: found.height / scale
        ).intersection(box)
    }

    private static func canvas(_ size: CGSize, colour: Bool) -> CGContext? {
        let made = CGContext(
            data: nil, width: max(Int(size.width), 1), height: max(Int(size.height), 1), bitsPerComponent: 8,
            bytesPerRow: 0, space: colour ? CGColorSpaceCreateDeviceRGB() : CGColorSpaceCreateDeviceGray(),
            bitmapInfo: (colour ? CGImageAlphaInfo.noneSkipLast : .none).rawValue)
        made?.setFillColor(gray: 1, alpha: 1)
        made?.fill(CGRect(origin: .zero, size: size))
        return made
    }
}

/// Which part of each page is shown when the empty margins are cut off.
///
/// The pages of one document are cut alike, left pages like left pages and
/// right like right, so that the text does not jump as pages are turned.
/// And **never into anything**: a page with something further out is cut
/// only up to that.
enum PDFTrim {
    /// What is left round the text, in points.
    static let rim: CGFloat = 10

    /// The rectangle that holds every pixel unlike the paper, whose shade
    /// is that of the page's corners.
    static func filled(width: Int, height: Int, at pixel: (Int, Int) -> UInt8) -> CGRect? {
        guard width > 2, height > 2 else { return nil }
        let corners = [pixel(1, 1), pixel(width - 2, 1), pixel(1, height - 2), pixel(width - 2, height - 2)].sorted()
        let paper = Int(corners[2])
        var (left, top, right, bottom) = (width, height, -1, -1)
        for y in 0..<height {
            for x in 0..<width where abs(Int(pixel(x, y)) - paper) > 24 {
                left = min(left, x)
                right = max(right, x)
                top = min(top, y)
                bottom = max(bottom, y)
            }
        }
        guard right >= left else { return nil }
        return CGRect(x: left, y: top, width: right - left + 1, height: bottom - top + 1)
    }

    /// The usual box of some pages: the middle one of each edge.
    static func usual(_ boxes: [CGRect]) -> CGRect? {
        guard !boxes.isEmpty else { return nil }
        func middle(_ edge: (CGRect) -> CGFloat) -> CGFloat { boxes.map(edge).sorted()[boxes.count / 2] }
        let (left, low) = (middle(\.minX), middle(\.minY))
        return CGRect(x: left, y: low, width: middle(\.maxX) - left, height: middle(\.maxY) - low)
    }

    /// What is shown of a page.
    static func box(page: CGRect, filled: CGRect?, usual: CGRect?) -> CGRect {
        guard var box = filled ?? usual else { return page }
        if let usual { box = box.union(usual) }
        let shown = box.insetBy(dx: -rim, dy: -rim).intersection(page)
        // A sliver is no page: something is odd about it.
        guard shown.width >= page.width * 0.2, shown.height >= page.height * 0.2 else { return page }
        return shown
    }
}
