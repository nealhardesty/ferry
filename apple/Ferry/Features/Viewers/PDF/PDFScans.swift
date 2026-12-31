import FerryCore
import Foundation
import Observation
import Vision

/// Reads the words in pages that are pictures (SPEC §22.10), on the device
/// and only when the person asks. What it found is kept in the cache, which
/// the system may empty; of a file in a vault in memory only.
@MainActor
@Observable
final class PDFScans {
    /// Pages without any text of their own that have not been read yet;
    /// `nil` until that is known.
    private(set) var missing: [Int]?
    /// How many of how many, while it goes on.
    private(set) var progress: (done: Int, all: Int)?
    var isReading: Bool { progress != nil }
    /// Grows with every page that was read: what shows words looks again.
    private(set) var version = 0

    /// Not while the file is not found at its path.
    @ObservationIgnored var mayKeep = true
    @ObservationIgnored private var work: Task<Void, Never>?
    @ObservationIgnored private var words: PDFWords?
    @ObservationIgnored private var images: PDFImages?
    @ObservationIgnored private var file: URL?
    @ObservationIgnored private var stamp = ""
    @ObservationIgnored private var checking: Task<Void, Never>?

    /// `file`: where what is found is kept; `nil` for a vault and a zip.
    func take(_ words: PDFWords?, _ images: PDFImages?, file: URL?, stamp: String) {
        leave()
        (self.words, self.images, self.file, self.stamp) = (words, images, file, stamp)
        missing = nil
        checking = nil
        begin()
    }

    /// What was read another time is there from the start.
    func begin() {
        guard missing == nil, let file, FileManager.default.fileExists(atPath: file.path) else { return }
        Task { await check() }
    }

    /// The document has left the screen: nothing goes on through its pages.
    func leave() {
        stop()
        guard missing == nil else { return }
        checking?.cancel()
        checking = nil
    }

    func forget() { take(nil, nil, file: nil, stamp: "") }

    /// Looks which pages have no text. Asked when somebody first wants the
    /// words, and not with every document that is opened.
    func check() async {
        if checking == nil { checking = Task { await look() } }
        await checking?.value
    }

    private func look() async {
        guard let words else { return }
        if let file, let kept = await PDFScanStore.read(file, stamp: stamp) {
            await words.take(scanned: kept)
            version += 1
        }
        let found = await words.pagesWithoutText()
        guard !Task.isCancelled, words === self.words else { return }
        missing = found
    }

    /// From the page the person is at to the end, and then the rest.
    func read(from page: Int) {
        guard !isReading, let words, let images else { return }
        // Known at once, so that a second tap does not begin it again.
        progress = (0, missing?.count ?? 0)
        work = Task {
            await check()
            guard !Task.isCancelled else { return }
            guard let missing else { return progress = nil }
            let order = missing.filter { $0 >= page } + missing.filter { $0 < page }
            progress = (0, order.count)
            for (done, index) in order.enumerated() {
                guard !Task.isCancelled else { break }
                if let picture = await images.large(of: index, side: 2600) {
                    let lines = await Self.lines(in: picture)
                    guard !Task.isCancelled, words === self.words else { break }
                    if let lines { await words.take(scanned: [index: lines]) }
                }
                self.missing?.removeAll { $0 == index }
                version += 1
                progress = (done + 1, order.count)
                if done % 20 == 19 { await keep() }
            }
            await keep()
            if !Task.isCancelled { progress = nil }
        }
    }

    func stop() {
        work?.cancel()
        work = nil
        progress = nil
    }

    private func keep() async {
        guard let file, let words else { return }
        let stamp = stamp
        let lines = await words.scannedLines()
        guard mayKeep, words === self.words else { return }
        await PDFScanStore.write(lines, to: file, stamp: stamp)
    }

    /// The lines of a picture, as parts of it counted from its lower left
    /// corner; `nil` if it could not be read.
    @concurrent
    nonisolated static func lines(in picture: CGImage) async -> [PDFScanLine]? {
        var request = RecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        request.automaticallyDetectsLanguage = true
        guard let found = try? await request.perform(on: picture) else { return nil }
        return found.compactMap { one in
            let text = one.transcript
            guard !text.isEmpty, one.confidence > 0.3 else { return nil }
            let box = one.boundingBox.cgRect
            return PDFScanLine(text: text, x: box.minX, y: box.minY, width: box.width, height: box.height)
        }
    }
}

/// A line found in the picture of a page, in parts of the page as shown.
struct PDFScanLine: Codable, Equatable, Sendable {
    let text: String
    let x, y, width, height: Double

    /// Where that is on the page itself, which may be turned.
    func box(rotation: Int, page: CGRect) -> CGRect {
        let (u, v, w, h) = (x, y, width, height)
        let part =
            switch ((rotation % 360) + 360) % 360 {
            case 90: CGRect(x: 1 - v - h, y: u, width: h, height: w)
            case 180: CGRect(x: 1 - u - w, y: 1 - v - h, width: w, height: h)
            case 270: CGRect(x: v, y: 1 - u - w, width: h, height: w)
            default: CGRect(x: u, y: v, width: w, height: h)
            }
        return CGRect(
            x: page.minX + part.minX * page.width, y: page.minY + part.minY * page.height,
            width: part.width * page.width, height: part.height * page.height)
    }
}
