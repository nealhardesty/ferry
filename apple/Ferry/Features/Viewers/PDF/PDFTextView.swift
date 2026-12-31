import FerryCore
import SwiftUI

/// A document as text, in letters of one's own size (SPEC §22.10, Show as
/// Text): page after page, each under its number, at the page the reader is
/// at.
struct PDFTextView: View {
    let reader: PDFReader
    /// The page at the top.
    @State private var top: Int?

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                ForEach(0..<reader.count, id: \.self) { page in
                    PDFTextPage(reader: reader, page: page).id(page)
                }
            }
            .scrollTargetLayout()
            .frame(maxWidth: 680)
            .frame(maxWidth: .infinity)
        }
        .scrollPosition(id: $top, anchor: .top)
        .contentMargins(.bottom, reader.footRoom + 24, for: .scrollContent)
        .background(Color(uiColor: reader.paper.color), ignoresSafeAreaEdges: .all)
        .environment(\.colorScheme, reader.paper.isDark ? .dark : .light)
        .contentShape(.rect)
        .onTapGesture { reader.canvas.tapped?() }
        .background { keys }
        .onAppear { top = reader.page }
        .onChange(of: top) { _, page in if let page { reader.readTo(page) } }
        .onChange(of: reader.page) { _, page in if page != top { top = page } }
        .accessibilityIdentifier("viewer.pdf.text")
    }

    /// Not by the keyboard's focus, which the pages must leave alone
    /// (SPEC §27, 2026-12-30).
    private var keys: some View {
        Group {
            Button("Next Page") { reader.turn(true) }.keyboardShortcut(.rightArrow, modifiers: [])
            Button("Previous Page") { reader.turn(false) }.keyboardShortcut(.leftArrow, modifiers: [])
            Button("Find in Document") { reader.isFinding = true }.keyboardShortcut("f")
        }
        .opacity(0)
        .accessibilityHidden(true)
        .disabled(reader.isFinding)
    }
}

private struct PDFTextPage: View {
    let reader: PDFReader
    let page: Int
    @State private var text: PDFPageText?
    /// Follows the system's text size, and the reader's own on top of it.
    @ScaledMetric(relativeTo: .body) private var usual: CGFloat = 18

    private var size: CGFloat { usual * CGFloat(ReadingOptions.shared.textSize) / 100 }

    var body: some View {
        VStack(alignment: .leading, spacing: size * 0.7) {
            Text("Page \(page + 1)")
                .font(.caption).foregroundStyle(.secondary).monospacedDigit()
                .frame(maxWidth: .infinity)
                .accessibilityAddTraits(.isHeader)
            if let text {
                if text.isDoubtful {
                    nothing("Ferry cannot put the words of this page in their right order.", isPicture: true)
                } else if text.isEmpty {
                    nothing("There is no text on this page. It may be a picture.", isPicture: true)
                } else {
                    ForEach(text.blocks) { block in
                        Text(shown(block))
                            .font(
                                .system(
                                    size: block.kind == .heading ? size * 1.25 : size,
                                    weight: block.kind == .heading ? .bold : .regular, design: .serif)
                            )
                            .lineSpacing(size * 0.32)
                            .foregroundStyle(Color(uiColor: reader.paper.ink))
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .textSelection(.enabled)
                            .accessibilityAddTraits(block.kind == .heading ? .isHeader : [])
                    }
                }
            } else {
                // About as high as it will be, so that the pages after it
                // do not jump when it comes.
                Color.clear.frame(height: 500)
            }
        }
        .padding(.horizontal, 22)
        .padding(.vertical, 18)
        .task(id: reader.scans.version) { text = await reader.text(of: page) }
    }

    /// Why there are no words here, with the page itself one tap away.
    private func nothing(_ why: LocalizedStringKey, isPicture: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(why).font(.callout).foregroundStyle(.secondary)
            if isPicture {
                PDFScansOffer(reader: reader).font(.footnote).buttonStyle(.bordered)
            }
            Button("Show the Page") {
                reader.readTo(page)
                reader.setAsText(false)
            }
            .buttonStyle(.bordered)
            .accessibilityIdentifier("viewer.pdf.text.show-page")
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 24)
        // Not on the offer: it is empty until this is known, and what is
        // empty never begins.
        .task { if isPicture { await reader.scans.check() } }
    }

    /// With what is being read aloud and what is searched for marked.
    private func shown(_ block: PDFPageText.Block) -> AttributedString {
        var made = AttributedString(block.text)
        func mark(_ range: NSRange, _ color: UIColor) {
            guard let there = Range(range, in: block.text), let part = Range(there, in: made) else { return }
            made[part].backgroundColor = Color(uiColor: color)
        }
        if reader.isFinding, let pattern = PDFSearch.pattern(reader.search.text) {
            for range in PDFSearch.matches(of: pattern, in: block.text) {
                mark(range, .systemYellow.withAlphaComponent(0.5))
            }
        }
        if let spoken = reader.speech.current, spoken.page == page, spoken.block == block.id {
            mark(spoken.range, PDFSpeech.color)
        }
        return made
    }
}
