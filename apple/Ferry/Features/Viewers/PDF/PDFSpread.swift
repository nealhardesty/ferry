import CoreGraphics
import FerryCore

/// How a document's pages stand, as arithmetic (SPEC §22.10): which pages
/// are side by side, and whether there is room for two.
enum PDFSpread {
    /// The narrowest a page beside another may be, in points, where the
    /// width is what makes it small.
    static let leastWidth: CGFloat = 320

    /// The first page of what stands together with `page`.
    static func first(of page: Int, in layout: ReadingLayout, two: Bool) -> Int {
        guard two else { return page }
        switch layout {
        case .continuous, .single: return page
        case .double: return page - page % 2
        case .doubleTitle: return page == 0 ? 0 : page - (page + 1) % 2
        }
    }

    /// Which of the document's spreads a page is on, and which page a spread
    /// begins with.
    static func place(of page: Int, in layout: ReadingLayout, two: Bool) -> Int {
        guard two, layout.isTwoPages else { return page }
        return layout == .doubleTitle ? (page + 1) / 2 : page / 2
    }

    static func firstPage(at place: Int, in layout: ReadingLayout, two: Bool) -> Int {
        guard two, layout.isTwoPages else { return place }
        return layout == .doubleTitle ? max(place * 2 - 1, 0) : place * 2
    }

    /// The pages that stand together with `page`, in reading order.
    static func pages(with page: Int, of count: Int, in layout: ReadingLayout, two: Bool) -> [Int] {
        let first = first(of: page, in: layout, two: two)
        guard two, layout == .double || (layout == .doubleTitle && first > 0) else { return [first] }
        return first + 1 < count ? [first, first + 1] : [first]
    }

    /// The page to go to for one step on or back, or `nil` at the ends.
    static func step(_ forward: Bool, from page: Int, of count: Int, in layout: ReadingLayout, two: Bool) -> Int? {
        let here = pages(with: page, of: count, in: layout, two: two)
        guard let first = here.first, let last = here.last else { return nil }
        if forward { return last + 1 < count ? last + 1 : nil }
        return first > 0 ? Self.first(of: first - 1, in: layout, two: two) : nil
    }

    /// Whether two pages stand side by side in this room: where each is
    /// wide enough to read, or where the height already makes one page so
    /// small that a second beside it takes little from it.
    static func fitsTwo(page: CGSize, room: CGSize) -> Bool {
        guard page.width > 0, page.height > 0, room.width > 0, room.height > 0 else { return false }
        let one = min(room.width / page.width, room.height / page.height)
        let two = min(room.width / (page.width * 2), room.height / page.height)
        return two * page.width >= leastWidth || two >= one * 0.75
    }
}

extension ReadingLayout {
    var isTwoPages: Bool { self == .double || self == .doubleTitle }
}
