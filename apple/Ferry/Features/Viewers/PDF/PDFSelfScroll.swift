import SwiftUI
import UIKit

/// A continuous document that scrolls by itself, for hands that hold an
/// instrument or a cup (SPEC §22.10). A finger on the page holds it still
/// for as long as it is there.
@MainActor
@Observable
final class PDFSelfScroll {
    private(set) var isOn = false
    private(set) var isPaused = false

    @ObservationIgnored weak var canvas: PDFCanvas?
    @ObservationIgnored private var link: CADisplayLink?
    @ObservationIgnored private var last: CFTimeInterval = 0
    /// Less than a point is moved at a time, and the view takes whole pixels.
    @ObservationIgnored private var rest: CGFloat = 0

    func start() {
        isOn = true
        isPaused = false
        rest = 0
        last = 0
        guard link == nil else { return }
        link = CADisplayLink(target: PDFScrollBeat(self), selector: #selector(PDFScrollBeat.beat))
        link?.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        link?.add(to: .main, forMode: .common)
    }

    func pause(_ on: Bool) {
        isPaused = on
        last = 0
    }

    func stop() {
        isOn = false
        isPaused = false
        link?.invalidate()
        link = nil
    }

    /// How far to go in a moment: `speed` is in thousandths of the height a
    /// second.
    static func step(speed: Int, height: CGFloat, seconds: Double) -> CGFloat {
        CGFloat(speed) / 1000 * height * CGFloat(min(max(seconds, 0), 0.1))
    }

    /// It is being read, though nobody touches it: told every few seconds.
    @ObservationIgnored var used: (() -> Void)?
    @ObservationIgnored private var told: CFTimeInterval = 0

    fileprivate func beat(at time: CFTimeInterval) {
        defer { last = time }
        guard isOn, !isPaused, last > 0, let canvas, !canvas.isBeingMoved,
            let scroll = canvas.pdf.scrollViews.first
        else { return }
        let end = scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom
        guard scroll.contentOffset.y < end else { return pause(true) }
        rest += Self.step(speed: ReadingOptions.shared.scrollSpeed, height: scroll.bounds.height, seconds: time - last)
        let pixel = 1 / max(canvas.traitCollection.displayScale, 1)
        let whole = (rest / pixel).rounded(.down) * pixel
        guard whole > 0 else { return }
        rest -= whole
        scroll.contentOffset.y = min(scroll.contentOffset.y + whole, end)
        guard time - told > 5 else { return }
        told = time
        used?()
    }
}

/// The display's beat holds on to whom it calls: this one lets go.
private final class PDFScrollBeat: NSObject {
    private weak var scroll: PDFSelfScroll?

    init(_ scroll: PDFSelfScroll) { self.scroll = scroll }

    @MainActor @objc func beat(_ link: CADisplayLink) {
        guard let scroll else { return link.invalidate() }
        scroll.beat(at: link.timestamp)
    }
}

/// Its few buttons, while it is on.
struct PDFSelfScrollBar: View {
    let scroll: PDFSelfScroll
    private var options: ReadingOptions { .shared }

    var body: some View {
        HStack(spacing: 4) {
            button("Slower", "minus") { options.setScrollSpeed(options.scrollSpeed * 4 / 5) }
            button(scroll.isPaused ? "Scroll On" : "Pause", scroll.isPaused ? "play.fill" : "pause.fill") {
                scroll.pause(!scroll.isPaused)
            }
            button("Faster", "plus") { options.setScrollSpeed(options.scrollSpeed * 5 / 4 + 1) }
            button("Stop Scrolling", "xmark") { scroll.stop() }
        }
        .padding(.horizontal, 6)
        .background(.regularMaterial, in: .capsule)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("viewer.pdf.self-scroll")
    }

    private func button(_ words: LocalizedStringKey, _ symbol: String, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Label(words, systemImage: symbol).labelStyle(.iconOnly)
                .font(.body.weight(.semibold))
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("viewer.pdf.self-scroll.\(symbol)")
    }
}
