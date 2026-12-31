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
    /// What its pages are drawn on now: never "automatic".
    private(set) var paper = ReadingPaper.white
    /// Whether the system is dark, for the automatic paper.
    var systemIsDark = false { didSet { if systemIsDark != oldValue { showPaper() } } }
    /// Its own table of contents, once it is open.
    private(set) var chapters: [PDFChapter] = []
    /// Bookmarked pages, counted from 0.
    private(set) var bookmarks: [Int] = []
    /// Where a link or a jump was followed from, to go back to.
    private(set) var cameFrom: Int?
    /// Another version of the file has taken its place since.
    var isReplaced = false
    var isFinding = false
    /// The sheet that saves or prints some of its pages.
    var isTaking = false
    /// The question for a page by its number.
    var isAskingPage = false
    var notesFailed: FerryError?
    /// What the bar at the foot takes from the pages while it is there.
    var footRoom: CGFloat = 0
    /// Grows with every turned page and every touch.
    private(set) var stirred = 0
    /// Told of the same, for the vault the file may be in. Not observed by
    /// the viewer, which would be drawn again with every page.
    @ObservationIgnored var used: (() -> Void)?
    let search = PDFSearch()
    let selfScroll = PDFSelfScroll()
    let speech = PDFSpeech()
    let scans = PDFScans()
    @ObservationIgnored private var marks: [(PDFPage, PDFAnnotation)] = []
    /// What the file looked like when it was opened.
    @ObservationIgnored private var stamp: FileStamp?
    /// Its words are shown instead of its pages.
    private(set) var isAsText = false
    @ObservationIgnored private var words: PDFWords?
    /// It is in a vault: no trace of it stays on the device.
    let isPrivate: Bool
    /// A look at where a link leads, while it is there.
    var peek: PDFPeek?
    /// Its author asked for a password, and got it.
    private(set) var askedForPassword = false
    /// How long a page takes this person, once enough were read (SPEC
    /// §22.10).
    private(set) var pageMs: UInt64?
    @ObservationIgnored private var pageSince: ContinuousClock.Instant?

    /// The page another pane asked for, instead of the remembered one.
    static var opensAt: [ItemPlace: Int] = [:]
    @ObservationIgnored private(set) var images: PDFImages?
    /// Whether anything may be written down for it: nothing in a vault, nor
    /// for an entry of a zip.
    let canBookmark: Bool
    /// It has a place of its own: not an entry of a zip.
    var canRemember: Bool { core != nil }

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
    /// The file is not at its path any more: nothing more is written down.
    @ObservationIgnored private(set) var isLost = false
    /// Whether what is read in its pictures may be kept: with Recents.
    @ObservationIgnored private var keepsWords = true
    /// The last page on screen, as it was told.
    @ObservationIgnored private var told: Int?
    @ObservationIgnored private var seeing: Task<Void, Never>?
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
        isPrivate = !keepsBookmarks
        keeper = core.map { PDFKeeper(core: $0, locationId: item.locationId, path: item.path) }
        canvas.resized = { [weak self] here in self?.refit(to: here) }
        canvas.key = { [weak self] in self?.press($0) }
        canvas.zoomed = { [weak self] in self?.zoomedByHand() }
        canvas.heldLink = { [weak self] in self?.look(at: $0) }
        canvas.wantsColumn = { [weak self] in self?.column(at: $0) != nil }
        canvas.fitColumn = { [weak self] in self?.fitColumn(at: $0) }
        canvas.selectedWords = { [weak self] in self?.offers($0) ?? [] }
        canvas.touched = { [weak self] in self?.stayAwake() }
        canvas.tappedEdge = { [weak self] in self?.turnAtEdge(isLeft: $0) ?? false }
        selfScroll.canvas = canvas
        selfScroll.used = { [weak self] in self?.used?() }
        speech.text = { [weak self] in await self?.text(of: $0) }
        speech.count = { [weak self] in self?.count ?? 0 }
        speech.spoken = { [weak self] in self?.spoken($0) }
        speech.chapterEnd = { [weak self] in self?.chapterEnd(from: $0) }
        speech.title = { [weak self] in await self?.titleForLockScreen() }
        search.scan = { [weak self] in await self?.words?.scan(of: $0) }
        canvas.landed = { [weak self] in self?.landed(at: $0) }
        canvas.followed = { [weak self] in self?.follow(to: $0) }
        canvas.words = { [weak self] in self?.words(at: $0) ?? "" }
        search.document = { [weak self] in self?.document }
        search.startPage = { [weak self] in self?.page ?? 0 }
        search.show = { [weak self] in self?.show(found: $0, current: $1) }
        Self.all.add(self)
        watch = PDFWatch(canvas.scrolling) { [weak self] in
            self?.pageChanged()
        } seen: { [weak self] in
            self?.watchTheEnd()
        }
    }

    // MARK: Opening

    func open(_ content: OpenedFile.Content, seen: FileStamp? = nil) async {
        stamp = seen
        guard document == nil else { return }
        if let kept = await keeper?.place() {
            layout = kept.layout
            page = Int(kept.page)
            isRightToLeft = kept.rightToLeft
            trimsMargins = kept.trimMargins
            isAsText = kept.asText
        }
        if let asked = Self.opensAt.removeValue(forKey: ItemPlace(locationId: item.locationId, path: item.path)) {
            page = asked
        }
        if let core, canBookmark {
            bookmarks = ((try? await core.readingBookmarks(locationId: item.locationId, path: item.path)) ?? [])
                .map(Int.init)
        }
        if let core {
            await ReadingOptions.shared.load(from: core)
            keepsWords = (try? await core.settingJSON(key: SettingKey.recentsEnabled.name)) != "false"
        }
        paper = ReadingOptions.shared.paper.shown(systemIsDark: systemIsDark)
        await take(content)
    }

    /// Another version of the same file, at the page the person is at.
    func replace(with content: OpenedFile.Content, seen: FileStamp? = nil) async {
        stamp = seen
        trimming?.cancel()
        endFinding()
        speech.stop()
        scans.forget()
        marks = []
        words = nil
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
        words = content.flatMap { PDFWords($0, password: password) }
        // Nothing is kept of a vault, a zip, or what asked for a password.
        let keeps = canBookmark && keepsWords && password == nil && stamp != nil
        scans.take(
            words, images,
            file: keeps ? PDFScanStore.url(ItemPlace(locationId: item.locationId, path: item.path)) : nil,
            stamp: stamp.map { "\($0.size ?? 0) \($0.modifiedMs ?? 0) \($0.version ?? "")" } ?? "")
        content = nil
        askedForPassword = password != nil
        count = document.pageCount
        // It may have become shorter since.
        page = min(page, count - 1)
        (document as? PDFShownDocument)?.paper = paper.printed
        canvas.paper = paper
        chapters = PDFChapter.list(document)
        state = .ready
        arrange()
        if trimsMargins { trim() }
    }

    /// It is on screen, and not only made ready beside the file that is.
    func beginReading() {
        guard !isBeingRead else { return }
        isBeingRead = true
        pageSince = .now
        remember()
        if let core {
            Task {
                pageMs = try? await core.readingPace(locationId: item.locationId, path: item.path, ms: 0, pages: 0)
            }
        }
        scans.begin()
        watchTheEnd()
        stayAwake()
        canvas.takeKeys()
    }

    /// It has left the screen.
    func endReading() {
        if isBeingRead {
            // Two pages may have become one, or the end just come in sight.
            if lastSeen != told { remember() }
            tellRecents()
        }
        isBeingRead = false
        seeing?.cancel()
        seeing = nil
        peek = nil
        pageSince = nil
        sleeping?.cancel()
        selfScroll.stop()
        speech.stop()
        scans.leave()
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
        // Read aloud, the screen may go off: the voice goes on.
        guard speech.state != .speaking else { return ScreenAwake.hold(false, for: self) }
        ScreenAwake.hold(true, for: self)
        sleeping?.cancel()
        sleeping = Task { [weak self] in
            try? await Task.sleep(for: .seconds(600))
            guard !Task.isCancelled else { return }
            if let self { ScreenAwake.hold(false, for: self) } else { ScreenAwake.refresh() }
        }
    }

    /// Recents lists it anew, and its picture when that has been made.
    private func tellRecents() {
        Task { [keeper] in
            await keeper?.settled()
            ReadingPicturesNews.shared.tell()
        }
        keepPicture()
    }

    /// For Continue Reading. Not of what is in a vault, which leaves
    /// nothing on the device, nor of an entry of a zip, nor of a document
    /// with a password.
    private func keepPicture() {
        guard canBookmark, !isLost, !askedForPassword, state == .ready, page > 0, let images else { return }
        let place = ItemPlace(locationId: item.locationId, path: item.path)
        Task { [page, core, keeper] in
            // Only of what is listed there: the core knows the rules.
            await keeper?.settled()
            guard
                let listed = try? await core?.readingUnderWay(limit: ReadingPictures.listed),
                listed.contains(where: { $0.locationId == place.locationId && $0.path == place.path })
            else { return }
            guard let picture = await images.picture(of: page, side: ReadingPictures.side) else { return }
            await ReadingPictures.keep(picture, of: place)
            ReadingPicturesNews.shared.tell()
        }
    }

    /// Whether everything said so far has been written down: for tests.
    func isRemembered() async { await keeper?.settled() }

    private func remember(chosen: Bool = false) {
        guard isBeingRead || chosen, !isLost, state == .ready else { return }
        let last = lastSeen
        told = last
        keeper?.keep(
            ReadingPlace(
                layout: layout, page: UInt32(page), rightToLeft: isRightToLeft, trimMargins: trimsMargins,
                asText: isAsText, pages: UInt32(count), lastSeen: UInt32(last)),
            chosen: chosen)
    }

    /// The last page on screen: of two side by side the second. A scroll
    /// may end with several in sight, the last never at the top: it counts
    /// once its middle is seen.
    private var lastSeen: Int {
        guard !isPaged || isAsText else { return shownPages.last ?? page }
        guard !isAsText, !isSetting, let last = document?.page(at: count - 1), sees(count - 1) else { return page }
        let view = canvas.scrolling
        let middle = view.convert(last.bounds(for: .cropBox), from: last).midY
        return (view.bounds.minY...view.bounds.maxY).contains(middle) ? count - 1 : page
    }

    /// While the last page is in sight of a scroll: whether its middle is.
    /// Nothing tells of that where the page the scroll is at stays the same.
    private func watchTheEnd() {
        guard isBeingRead, !isPaged, seeing == nil, sees(count - 1) else { return }
        seeing = Task { [weak self] in
            while !Task.isCancelled, let self, self.isBeingRead, !self.isPaged, self.sees(self.count - 1) {
                if self.lastSeen == self.count - 1, self.told != self.count - 1 { self.remember() }
                try? await Task.sleep(for: .milliseconds(400))
            }
            if !Task.isCancelled { self?.seeing = nil }
        }
    }

    /// The file was not found at its path: it was moved, renamed or
    /// deleted, or its location removed, while it is open. It can be read
    /// on, but nothing is remembered any more, and what was written under
    /// the old path since goes (SPEC §22.10). One that is only being saved
    /// anew is back after the pause.
    func lost(after pause: Duration = .seconds(1)) async {
        guard !isLost, let core else { return }
        isLost = true
        scans.mayKeep = false
        try? await Task.sleep(for: pause)
        do {
            _ = try await core.stat(locationId: item.locationId, path: item.path)
            return found()
        } catch {
            guard FerryError.from(error).kind() == .notFound else { return found() }
        }
        guard isLost else { return }
        await keeper?.settled()
        try? await core.forgetReadingPlace(locationId: item.locationId, path: item.path)
        await ReadingCaches.forget(ItemPlace(locationId: item.locationId, path: item.path))
        ReadingPicturesNews.shared.tell()
    }

    /// It is there, or there again.
    func found() {
        guard isLost else { return }
        isLost = false
        scans.mayKeep = true
        remember()
    }

    // MARK: How the pages stand

    func choose(_ wanted: ReadingLayout) {
        guard wanted != layout else { return }
        if wanted != .continuous { selfScroll.stop() }
        isAsText = false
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

    /// Another paper was chosen, for every document.
    static func paperChanged() {
        for reader in all.allObjects { reader.showPaper() }
    }

    private func showPaper() {
        let wanted = ReadingOptions.shared.paper.shown(systemIsDark: systemIsDark)
        guard wanted != paper else { return }
        paper = wanted
        canvas.paper = wanted
        guard state == .ready, let shown = document as? PDFShownDocument else { return }
        shown.paper = wanted.printed
        // The view keeps pictures of the pages it has drawn: it forgets
        // them only with the document.
        let here = canvas.place
        arrange(anew: true)
        if !isPaged, let here { canvas.go(to: here) }
    }

    // MARK: Its words (SPEC §22.10, Show as Text)

    func text(of page: Int) async -> PDFPageText? { await words?.text(of: page) }

    func setAsText(_ on: Bool) {
        guard on != isAsText else { return }
        selfScroll.stop()
        isAsText = on
        if !on { arrange() }
        remember()
        stayAwake()
    }

    /// The text was scrolled to a page.
    func readTo(_ page: Int) {
        guard page != self.page else { return }
        read(on: page)
        turnsSince += 1
        self.page = page
        moved()
    }

    /// The vault it is in was locked: no words of it stay, and none are
    /// spoken any more.
    func forgetWords() {
        speech.stop()
        scans.forget()
        trimming?.cancel()
        PDFPrinting.close(of: self)
        mark([])
        words = nil
        if isAsText { setAsText(false) }
    }

    /// What is spoken is marked where it stands, and its page is shown.
    private func spoken(_ sentence: PDFPageText.Sentence?) {
        guard let sentence else {
            if !isFinding {
                canvas.hits = []
                mark([])
            }
            return
        }
        // Being read aloud is use too, on a page that takes long.
        used?()
        if !shownPages.contains(sentence.page) { go(to: sentence.page) }
        guard !isAsText, !isFinding else { return }
        Task {
            guard let text = await text(of: sentence.page), speech.current == sentence, !isFinding,
                let page = document?.page(at: sentence.page), text.blocks.indices.contains(sentence.block)
            else { return }
            let ranges = PDFPageText.onPage(sentence.range, of: text.blocks[sentence.block])
            // On dark paper only the letters take the color, so it is a full one.
            let color = paper.isDark ? UIColor.systemOrange : PDFSpeech.color
            if let lines = await words?.scan(of: sentence.page) {
                guard speech.current == sentence else { return }
                return mark(
                    lines.flatMap { line in ranges.compactMap { PDFLayout.part($0, of: line) } }
                        .map { (page, $0, color) })
            }
            mark([])
            let parts = ranges.compactMap { page.selection(for: $0) }
            for part in parts { part.color = color }
            canvas.hits = parts
            if layout == .continuous, let first = parts.first { keepInSight(first, on: page) }
        }
    }

    /// Scrolls on when what is spoken is no longer well in sight; not while
    /// a finger moves the page.
    private func keepInSight(_ part: PDFSelection, on page: PDFPage) {
        guard !canvas.isBeingMoved else { return }
        let box = canvas.pdf.convert(part.bounds(for: page), from: page)
        guard box.minY < canvas.bounds.height * 0.08 || box.maxY > canvas.bounds.height * 0.75 else { return }
        let left = canvas.pdf.convert(CGPoint.zero, to: page).x
        canvas.go(to: .init(page: page, point: CGPoint(x: left, y: part.bounds(for: page).maxY + 60)))
    }

    /// Its name, unless a lock or a vault says that nobody is to see it.
    private func titleForLockScreen() async -> String? {
        guard !isPrivate, let core, (try? await core.settingJSON(key: "security.app_lock")) == "false" else {
            return nil
        }
        return item.name
    }

    // MARK: Chapters

    /// The last page before the next chapter begins.
    func chapterEnd(from page: Int) -> Int {
        (chapters.compactMap(\.page).first { $0 > page } ?? count) - 1
    }

    /// The last line of the table of contents at or before a page.
    func chapter(at page: Int) -> PDFChapter? { chapters.last { ($0.page ?? .max) <= page } }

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

    // MARK: How much is left (SPEC §22.10)

    /// The person went on to the next page: what the last one took them
    /// counts. Not a jump, not what was read aloud, and not time that Ferry
    /// was away.
    private func read(on next: Int) {
        defer { pageSince = .now }
        let pages = next - page
        guard let core, let pageSince, isBeingRead, (1...2).contains(pages), speech.state == .off, !isFinding else {
            return
        }
        let ms = UInt64((ContinuousClock.now - pageSince) / .milliseconds(1))
        Task {
            pageMs = try? await core.readingPace(
                locationId: item.locationId, path: item.path, ms: ms, pages: UInt32(pages))
        }
    }

    /// Minutes to the end of the chapter; `nil` without chapters, or before
    /// there is enough to go by.
    var minutesInChapter: Int? {
        guard let pageMs, chapter(at: page) != nil else { return nil }
        return Self.minutes(pages: chapterEnd(from: page) - page + 1, each: pageMs)
    }

    var minutesInBook: Int? { pageMs.map { Self.minutes(pages: count - page, each: $0) } }

    static func minutes(pages: Int, each ms: UInt64) -> Int {
        max(Int((Double(max(pages, 0)) * Double(ms) / 60_000).rounded()), 1)
    }

    // MARK: Some of its pages

    enum Act { case save, print, copy }

    /// What its author allows with it.
    func may(_ act: Act) -> Bool {
        switch act {
        case .save: document?.allowsDocumentAssembly != false && document?.allowsCopying != false
        case .print: document?.allowsPrinting != false
        case .copy: document?.allowsCopying != false
        }
    }

    /// A document of its own with these pages.
    /// `nil` too if the vault it is in was locked meanwhile.
    func document(of pages: [Int]) async -> Data? {
        guard let words else { return nil }
        let made = await words.document(of: pages)
        return words === self.words ? made : nil
    }

    // MARK: A finger held on a link, and two taps on a column

    private func look(at target: PDFDestination) {
        guard let page = target.page, let index = document?.index(for: page), index != NSNotFound else { return }
        let box = page.bounds(for: .cropBox)
        let isPlace = target.point.y < CGFloat(kPDFDestinationUnspecifiedValue) && box.height > 0
        let part = isPlace ? (box.maxY - target.point.y) / box.height : 0
        peek = PDFPeek(page: index, part: min(max(part, 0), 1))
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
    }

    /// The column of text under a point of the canvas; `nil` where there is
    /// none, and where a page is zoomed in: two taps show it whole again.
    private func column(at point: CGPoint) -> (page: PDFPage, box: CGRect)? {
        guard zoom <= 1.01, !showsTwo, let page = canvas.pdf.page(for: point, nearest: false) else { return nil }
        let there = canvas.pdf.convert(point, to: page)
        guard page.rotation % 180 == 0,
            let box = PDFLayout.column(at: there, of: PDFWords.lines(of: page)),
            // As wide as the page nearly: nothing would be gained.
            box.width < page.bounds(for: .cropBox).width * 0.86
        else { return nil }
        return (page, box)
    }

    private func fitColumn(at point: CGPoint) {
        guard let (page, box) = column(at: point), let document else { return }
        let view = canvas.pdf
        let whole = view.scaleFactorForSizeToFit
        guard whole > 0 else { return }
        let rim: CGFloat = 8
        zoom = min(max(canvas.bounds.width / (box.width + 2 * rim) / whole, 1), 8)
        if isPaged {
            canvas.zoom(to: zoom)
        } else {
            isSetting = true
            self.page = document.index(for: page)
            fit()
        }
        let height = canvas.bounds.height / view.scaleFactor
        let tapped = view.convert(point, to: page).y
        view.go(
            to: PDFDestination(
                page: page, at: CGPoint(x: box.minX - rim, y: min(tapped + height / 2, box.maxY + rim))))
        if !isPaged { settle() }
    }

    /// What Ferry adds to the system's menu over selected words.
    private func offers(_ selection: PDFSelection) -> [UIAction] {
        guard let words = selection.string?.split(whereSeparator: \.isWhitespace).joined(separator: " "),
            !words.isEmpty, let page = selection.pages.first, let index = document?.index(for: page)
        else { return [] }
        let start = selection.range(at: 0, on: page).location
        return [
            UIAction(title: String(localized: "Find in Document"), image: UIImage(systemName: "magnifyingglass")) {
                [weak self] _ in
                self?.canvas.pdf.clearSelection()
                self?.isFinding = true
                self?.search.text = String(words.prefix(80))
            },
            UIAction(title: String(localized: "Read Aloud from Here"), image: UIImage(systemName: "speaker.wave.2")) {
                [weak self] _ in
                self?.canvas.pdf.clearSelection()
                self?.speech.start(at: index, from: start)
            },
        ]
    }

    // MARK: Bookmarks

    func setBookmark(_ on: Bool, on page: Int) {
        guard canBookmark, !isLost, let core else { return }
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
    var shownPages: [Int] { isAsText ? [page] : PDFSpread.pages(with: page, of: count, in: layout, two: showsTwo) }

    // MARK: Search

    private func show(found: [PDFFound], current: PDFFound?) {
        let now = search.at.flatMap { found.indices.contains($0) ? $0 : nil }
        for (index, one) in found.enumerated() {
            one.selection?.color = index == now ? .systemOrange : .systemYellow
        }
        canvas.hits = found.compactMap(\.selection)
        mark(
            found.enumerated().filter { $0.element.selection == nil }.map { index, one in
                (one.page, one.box, index == now ? .systemOrange : .systemYellow)
            })
        guard let current, let index = document?.index(for: current.page), index != NSNotFound else { return }
        if isAsText { return go(to: index) }
        if !shownPages.contains(index) { go(to: index) }
        guard !isPaged else {
            // Where a page is zoomed in the words may be out of sight. While
            // a finger turns the pages they are brought there afterwards.
            sought = current
            if !canvas.isBeingMoved { bringSought() }
            return
        }
        bring(current)
        // Near the top: further down the screen's keyboard may lie over it.
        let left = canvas.pdf.convert(CGPoint.zero, to: current.page).x
        canvas.go(to: .init(page: current.page, point: CGPoint(x: left, y: current.box.maxY + 60)))
    }

    /// Colors places on pages that are pictures, on the screen only: the
    /// file is never written from here.
    private func mark(_ places: [(page: PDFPage, box: CGRect, color: UIColor)]) {
        for (page, mark) in marks { page.removeAnnotation(mark) }
        marks = places.map { page, box, color in
            let mark = PDFAnnotation(bounds: box.insetBy(dx: -1, dy: -1), forType: .highlight, withProperties: nil)
            mark.color = color
            page.addAnnotation(mark)
            return (page, mark)
        }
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
    @ObservationIgnored private var sought: PDFFound?

    private func bringSought() {
        guard let found = sought else { return }
        guard let index = document?.index(for: found.page), shownPages.contains(index) else {
            // Something else was asked for since.
            sought = nil
            return
        }
        guard canvas.shownPlace == PDFSpread.place(of: index, in: layout, two: showsTwo) else { return }
        sought = nil
        bring(found)
    }

    /// Words, or on a page that is a picture the place where they stand.
    private func bring(_ found: PDFFound) {
        if let selection = found.selection {
            canvas.pdf.go(to: selection)
        } else {
            canvas.pdf.go(to: found.box, on: found.page)
        }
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
        // While the words are shown they say which page it is.
        guard isPaged, !isAsText else { return }
        guard spread != place else { return bringSought() }
        let next = PDFSpread.firstPage(at: spread, in: layout, two: showsTwo)
        read(on: next)
        turnsSince += 1
        page = next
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
            self?.watchTheEnd()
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
        read(on: index)
        // No finger moved it there and Ferry did not: a link was followed.
        if abs(index - page) > 2, !canvas.isBeingMoved { left(page) } else { turnsSince += 1 }
        page = index
        moved()
    }

    private func moved() {
        // Someone who reads on, or came back by themselves, has arrived.
        if turnsSince > 5 || page == cameFrom { cameFrom = nil }
        if !isAsText { lockForms() }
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
        if isAsText {
            page = wanted
            return moved()
        }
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
        if isAsText {
            let next = page + (forward ? 1 : -1)
            return (0..<count).contains(next) ? go(to: next) : ()
        }
        guard let next = PDFSpread.step(forward, from: page, of: count, in: layout, two: showsTwo) else { return }
        read(on: next)
        go(to: next, slides: true)
    }

    /// A tap at the edge the next page comes from goes on, the other goes
    /// back. A page that is zoomed in is being looked at, not turned; and
    /// where there is no page to turn to, the tap is like any other.
    private func turnAtEdge(isLeft: Bool) -> Bool {
        guard ReadingOptions.shared.tapsEdges, isPaged, zoom <= 1.01 else { return false }
        let forward = isLeft == isRightToLeft
        guard PDFSpread.step(forward, from: page, of: count, in: layout, two: showsTwo) != nil else { return false }
        turn(forward)
        return true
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
    private let seen: () -> Void

    init(_ view: PDFView, changed: @escaping () -> Void, seen: @escaping () -> Void) {
        self.changed = changed
        self.seen = seen
        super.init()
        NotificationCenter.default.addObserver(
            self, selector: #selector(heard), name: .PDFViewPageChanged, object: view)
        NotificationCenter.default.addObserver(
            self, selector: #selector(sighted), name: .PDFViewVisiblePagesChanged, object: view)
    }

    @objc private func heard() { changed() }
    @objc private func sighted() { seen() }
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
