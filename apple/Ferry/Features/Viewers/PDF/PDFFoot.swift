import SwiftUI

/// Bars over the pages are as light or dark as the paper, whatever the
/// system is.
struct PDFOnPaper: ViewModifier {
    let reader: PDFReader
    @Environment(\.colorScheme) private var system

    func body(content: Content) -> some View {
        content.environment(\.colorScheme, reader.paper.scheme ?? system)
    }
}

/// And so are the reader's sheets: a white one over black paper would
/// blind. In a pane it is only the sheet's own part of the window.
struct PDFSheetOnPaper: ViewModifier {
    let reader: PDFReader
    let pane: BrowsePane

    func body(content: Content) -> some View {
        content
            .modifier(PDFOnPaper(reader: reader))
            .preferredColorScheme(pane.sheet == nil ? reader.paper.scheme : nil)
    }
}

/// What stands at the foot of a document (SPEC §22.10): with the bars, a
/// line to go through the whole of it, the page, and the way back after a
/// jump; without them, for a moment, the page only.
struct PDFFoot: View {
    let reader: PDFReader
    /// The bars are away: the pages have all the room.
    let isAlone: Bool
    /// Little height: one row instead of two.
    let isLow: Bool
    @State private var number = ""
    /// What the bar takes, with what lies under it; what the voice's
    /// buttons take on top; and the page's number where it is alone.
    @State private var barRoom: CGFloat = 0
    @State private var voiceRoom: CGFloat = 0
    @State private var numberRoom: CGFloat = 0

    /// Where the pages end.
    private var room: CGFloat { barRoom + (voiceRoom > 0 ? voiceRoom + (barRoom > 0 ? 0 : numberRoom) : 0) }

    var body: some View {
        VStack(spacing: 8) {
            if reader.selfScroll.isOn { PDFSelfScrollBar(scroll: reader.selfScroll) }
            if reader.speech.state != .off {
                PDFSpeechBar(speech: reader.speech, hasChapters: !reader.chapters.isEmpty)
                    // What is read stands above it, the last line too.
                    .onGeometryChange(for: CGFloat.self) {
                        $0.size.height
                    } action: {
                        voiceRoom = $0 + 16
                    }
                    .onDisappear { voiceRoom = 0 }
            }
            foot
        }
        .onChange(of: room, initial: true) { _, room in reader.footRoom = room }
        // Here and not at its button: the keyboard makes the pane low, the
        // foot then has another button, and the question went with the old.
        .alert(
            "Go to Page",
            isPresented: Binding(get: { reader.isAskingPage }, set: { reader.isAskingPage = $0 })
        ) {
            TextField("1–\(reader.count)", text: $number)
                // The pad with nothing but numbers lies over an iPad's window by
                // itself, and the first tap on Go only sends it away.
                .keyboardType(UIDevice.current.userInterfaceIdiom == .pad ? .numbersAndPunctuation : .numberPad)
                .accessibilityIdentifier("viewer.pdf.goto")
            Button("Cancel", role: .cancel) {}
            Button("Go") {
                if let wanted = Int(number) { reader.jump(to: min(max(wanted, 1), reader.count) - 1) }
            }
        }
        .onChange(of: reader.isAskingPage) { _, asks in if asks { number = "" } }
        .alert(
            "Nothing to Read Aloud",
            isPresented: Binding(
                get: { reader.speech.foundNothing }, set: { if !$0 { reader.speech.foundNothing = false } })
        ) {
            Button("Recognize Text") {
                // Its progress is in that bar.
                reader.isFinding = true
                reader.scans.read(from: reader.page)
            }
            Button("OK", role: .cancel) {}
        } message: {
            Text(
                "There are no words from this page on that Ferry can read. If the pages are pictures, their text can be recognized on this device."
            )
        }
    }

    @ViewBuilder
    private var foot: some View {
        if isAlone || reader.isFinding {
            PDFPosition(reader: reader)
                .padding(.bottom, 6)
                // Its own height counts only under the voice's buttons.
                .onGeometryChange(for: CGFloat.self) {
                    $0.size.height + $0.safeAreaInsets.bottom
                } action: {
                    numberRoom = $0
                }
                .onAppear { barRoom = 0 }
        } else {
            bar
                .frame(maxWidth: 700)
                .padding(.horizontal, 16)
                .padding(.vertical, isLow ? 2 : 6)
                .frame(maxWidth: .infinity)
                // As the bar at the top: the paper goes on under both.
                .background { Color(uiColor: reader.paper.ground).ignoresSafeArea() }
                // Not only its own height: it lies on the edge of the
                // screen, down to which the pages would go.
                .onGeometryChange(for: CGFloat.self) {
                    $0.size.height + $0.safeAreaInsets.bottom
                } action: {
                    barRoom = $0
                }
        }
    }

    /// How long the chapter still takes, once that can be told.
    @ViewBuilder
    private var left: some View {
        if let minutes = reader.minutesInChapter {
            Text("\(minutes) min left in chapter")
                .foregroundStyle(.secondary).monospacedDigit().lineLimit(1)
                .accessibilityIdentifier("viewer.pdf.left")
        }
    }

    @ViewBuilder
    private var bar: some View {
        if isLow {
            HStack(spacing: 14) {
                PDFPageButton(reader: reader)
                PDFScrubber(reader: reader)
                PDFBackButton(reader: reader, isShort: true)
            }
            .font(.footnote.weight(.medium))
        } else {
            VStack(spacing: 2) {
                PDFScrubber(reader: reader)
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) {
                        PDFPageButton(reader: reader)
                        Spacer(minLength: 8)
                        if reader.cameFrom != nil { PDFBackButton(reader: reader) } else { left }
                    }
                    VStack(spacing: 6) {
                        PDFPageButton(reader: reader)
                        PDFBackButton(reader: reader)
                    }
                    .frame(maxWidth: .infinity)
                }
                .font(.footnote.weight(.medium))
            }
        }
    }
}

/// The document as a line. A finger on it goes through the pages, seeing
/// each as a small picture; the document itself follows when it is lifted.
struct PDFScrubber: View {
    let reader: PDFReader
    /// The page under the finger.
    @State private var wanted: Int?
    @State private var width: CGFloat = 0

    private var shown: Int { wanted ?? reader.page }
    /// Pages that lie from right to left are gone through that way too.
    private var isTurned: Bool { reader.isRightToLeft && reader.layout != .continuous }

    /// Where a page lies on the line, from 0 to 1.
    static func part(of page: Int, count: Int, isTurned: Bool) -> CGFloat {
        guard count > 1 else { return 0 }
        let part = CGFloat(min(max(page, 0), count - 1)) / CGFloat(count - 1)
        return isTurned ? 1 - part : part
    }

    static func page(at part: CGFloat, count: Int, isTurned: Bool) -> Int {
        let part = min(max(isTurned ? 1 - part : part, 0), 1)
        return Int((part * CGFloat(max(count - 1, 0))).rounded())
    }

    /// Where the chapters begin; none when they would be a fence.
    private var starts: [Int] {
        let top = reader.chapters.filter { $0.depth == 0 }.compactMap(\.page).filter { $0 > 0 }
        return top.count > 40 ? [] : top
    }

    var body: some View {
        let knob: CGFloat = wanted == nil ? 14 : 22
        let part = Self.part(of: shown, count: reader.count, isTurned: isTurned)
        ZStack(alignment: .leading) {
            Capsule().fill(.quaternary).frame(height: 4)
            Capsule().fill(.tint)
                .frame(width: max(width * (isTurned ? 1 - part : part), 4), height: 4)
                .offset(x: isTurned ? width * part : 0)
            ForEach(starts, id: \.self) { start in
                Capsule().fill(.secondary)
                    .frame(width: 2, height: 9)
                    .offset(x: width * Self.part(of: start, count: reader.count, isTurned: isTurned) - 1)
            }
            Circle().fill(.tint)
                .frame(width: knob, height: knob)
                .offset(x: min(max(width * part - knob / 2, 0), max(width - knob, 0)))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            width = $0
        }
        .frame(height: 32)
        .contentShape(.rect)
        // From left to right in every language: it follows the pages.
        .environment(\.layoutDirection, .leftToRight)
        .overlay(alignment: .bottomLeading) { card(part) }
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { move in
                    guard width > 0 else { return }
                    let page = Self.page(at: move.location.x / width, count: reader.count, isTurned: isTurned)
                    if page != wanted { wanted = page }
                }
                .onEnded { _ in
                    if let wanted { reader.jump(to: wanted) }
                    wanted = nil
                }
        )
        .animation(.easeOut(duration: 0.12), value: wanted == nil)
        .accessibilityElement()
        .accessibilityLabel(Text("Through the document"))
        .accessibilityValue(Text("Page \(reader.page + 1) of \(reader.count)"))
        .accessibilityAdjustableAction { direction in
            // A chapter, or a twentieth where there are none.
            let step = max(reader.count / 20, 1)
            switch direction {
            case .increment:
                reader.jump(to: starts.first { $0 > reader.page } ?? min(reader.page + step, reader.count - 1))
            case .decrement:
                reader.jump(to: starts.last { $0 < reader.page } ?? max(reader.page - step, 0))
            @unknown default: break
            }
        }
        .accessibilityIdentifier("viewer.pdf.scrubber")
    }

    @ViewBuilder
    private func card(_ part: CGFloat) -> some View {
        if let wanted {
            let side: CGFloat = 200
            PDFScrubCard(reader: reader, page: wanted)
                .frame(width: side)
                .offset(x: min(max(width * part - side / 2, 0), max(width - side, 0)), y: -44)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
                .transition(.opacity)
        }
    }
}

/// The page under the finger: its picture, its number and its chapter.
private struct PDFScrubCard: View {
    @Environment(\.displayScale) private var displayScale
    let reader: PDFReader
    let page: Int
    @State private var picture: CGImage?

    var body: some View {
        VStack(spacing: 6) {
            Group {
                if let picture {
                    Image(decorative: picture, scale: displayScale).resizable().scaledToFit()
                        .border(.separator, width: 1)
                } else {
                    Rectangle().fill(.quaternary).aspectRatio(0.72, contentMode: .fit)
                }
            }
            .frame(height: 130)
            Text("Page \(page + 1)").font(.footnote.weight(.semibold)).monospacedDigit()
            if let title = reader.chapter(at: page)?.title, !title.isEmpty {
                Text(verbatim: title).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                    .multilineTextAlignment(.center)
            }
        }
        // It lies over the page: past this size it would hide all of it.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .padding(12)
        .frame(maxWidth: .infinity)
        .background(.regularMaterial, in: .rect(cornerRadius: 16))
        .shadow(color: .black.opacity(0.18), radius: 10, y: 3)
        .task(id: page) {
            // A finger that hurries past does not want every page.
            try? await Task.sleep(for: .milliseconds(40))
            guard !Task.isCancelled else { return }
            let made = await reader.images?.picture(of: page, side: Int(130 * displayScale))
            if !Task.isCancelled { picture = made }
        }
    }
}

/// After a jump: back to where it was made.
struct PDFBackButton: View {
    let reader: PDFReader
    var isShort = false
    /// Faded, it is still there for a screen reader: what is in the button
    /// fades, and not the button.
    var isSeen = true

    var body: some View {
        if let back = reader.cameFrom, !reader.isFinding {
            Button {
                reader.goBack()
            } label: {
                Group {
                    if isShort {
                        Label("\(back + 1)", systemImage: "arrow.uturn.backward")
                    } else {
                        Label("Back to Page \(back + 1)", systemImage: "arrow.uturn.backward")
                    }
                }
                .opacity(isSeen ? 1 : 0)
                .frame(minHeight: 32)
                .contentShape(.rect)
            }
            .accessibilityLabel(Text("Back to Page \(back + 1)"))
            .accessibilityIdentifier("viewer.pdf.back")
        }
    }
}

/// "Page 12 of 240": a tap asks for another.
struct PDFPageButton: View {
    let reader: PDFReader
    var isSeen = true

    var body: some View {
        Button {
            reader.isAskingPage = true
        } label: {
            HStack(spacing: 5) {
                if reader.bookmarkHere != nil { Image(systemName: "bookmark.fill").foregroundStyle(.tint) }
                words
            }
            .monospacedDigit()
            .opacity(isSeen ? 1 : 0)
            .frame(minHeight: 32)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(words)
        .accessibilityValue(reader.bookmarkHere == nil ? Text(verbatim: "") : Text("Bookmarked"))
        .accessibilityHint(Text("Goes to a page by its number"))
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: reader.turn(true)
            case .decrement: reader.turn(false)
            @unknown default: break
            }
        }
        .accessibilityIdentifier("viewer.pdf.position")
    }

    private var words: Text {
        let shown = reader.shownPages
        if let last = shown.last, shown.count == 2 {
            return Text("Pages \(shown[0] + 1) and \(last + 1) of \(reader.count)")
        }
        return Text("Page \(reader.page + 1) of \(reader.count)")
    }
}

/// The page's number while the pages have all the room. It lies over them,
/// so it goes when they have rested a moment. A screen reader finds it at
/// any time.
struct PDFPosition: View {
    let reader: PDFReader
    @State private var isShown = true
    @Environment(\.accessibilityVoiceOverEnabled) private var hasVoiceOver

    private var isSeen: Bool { isShown || hasVoiceOver || reader.isAskingPage || Self.stays }

    /// For the interface tests, which cannot be quick enough.
    private static let stays = LaunchArguments.bool("FerryPageNumberStays")

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { parts }.fixedSize()
            VStack(spacing: 8) { parts }
        }
        .font(.footnote.weight(.medium))
        .buttonStyle(.plain)
        .allowsHitTesting(isSeen)
        .task(id: reader.stirred) {
            withAnimation(.easeIn(duration: 0.15)) { isShown = true }
            try? await Task.sleep(for: .seconds(3))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.6)) { isShown = false }
        }
    }

    @ViewBuilder
    private var parts: some View {
        if reader.cameFrom != nil, !reader.isFinding { capsule(PDFBackButton(reader: reader, isSeen: isSeen)) }
        capsule(PDFPageButton(reader: reader, isSeen: isSeen))
    }

    private func capsule(_ content: some View) -> some View {
        content
            .padding(.horizontal, 12)
            .background { Capsule().fill(.thinMaterial).opacity(isSeen ? 1 : 0) }
    }
}
