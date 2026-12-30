import FerryCore
import SwiftUI

/// PDF documents (SPEC §22.10): read as a book is. Its buttons and its menu
/// are in the viewer's bar, which finds the reader through `ViewerChrome`.
struct PDFViewer: View {
    @Environment(ViewerChrome.self) private var chrome
    @Environment(BrowseServices.self) private var services
    let context: ViewerContext
    @State private var reader: PDFReader?
    @State private var newer: OpenedFile?

    var body: some View {
        Group {
            switch reader?.state {
            case nil, .opening:
                ProgressView()
            case .ready:
                if let reader { PDFCanvasView(canvas: reader.canvas) }
            case .locked(let wrong):
                if let reader { PDFPasswordView(reader: reader, wrong: wrong) }
            case .unreadable:
                ContentUnavailableView {
                    Label("This PDF cannot be opened", systemImage: "doc.richtext")
                } description: {
                    Text("It may be damaged, or only a part of it arrived.")
                }
                .accessibilityIdentifier("viewer.pdf.unreadable")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(uiColor: PDFCanvas.ground(dark: reader?.isDark == true)), ignoresSafeAreaEdges: .all)
        .task {
            guard let file = context.file, reader == nil else { return }
            let made = PDFReader(
                item: context.item, core: context.isEntry ? nil : services.core,
                keepsBookmarks: !services.isVault(context.item.locationId))
            reader = made
            chrome.readers[context.item] = made
            await made.open(file.content)
        }
        .task { await watchFile() }
        .safeAreaInset(edge: .top, spacing: 0) {
            if let reader, reader.isReplaced { replaced(reader) }
        }
        .onAppear { if let reader { chrome.readers[context.item] = reader } }
        .onDisappear {
            if chrome.readers[context.item] === reader { chrome.readers[context.item] = nil }
            if let newer {
                let core = services.core
                Task { await core.closeFile(newer) }
            }
        }
    }

    // MARK: Another version while it is open

    /// The version on screen stays until the person asks for the other.
    private func watchFile() async {
        guard let file = context.file, !context.isEntry else { return }
        let folder = FileNames.parent(of: context.item.path)
        for await event in services.core.events() {
            switch event {
            case .folderChanged(let id, let path) where id == context.item.locationId && path == folder: break
            case .missed: break
            default: continue
            }
            guard
                let now = try? await services.core.stat(
                    locationId: context.item.locationId, path: context.item.path)
            else { continue }
            reader?.isReplaced = FileStamp(now) != (newer?.seen ?? file.seen)
        }
    }

    private func replaced(_ reader: PDFReader) -> some View {
        HStack {
            Text("There is a newer version of this file.").font(.footnote)
            Spacer(minLength: 8)
            Button("Show") {
                Task {
                    guard let opened = try? await services.core.openFile(item: context.item, progress: { _ in })
                    else { return }
                    if let newer { await services.core.closeFile(newer) }
                    newer = opened
                    await reader.replace(with: opened.content)
                }
            }
            .buttonStyle(.bordered)
            .accessibilityIdentifier("viewer.pdf.newer")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(.bar)
    }
}

/// Asks for the document's password, each time it is opened. The question
/// is the system's, over the viewer: a field among its pages must not have
/// the keyboard while they change (SPEC §27, 2026-12-30).
private struct PDFPasswordView: View {
    let reader: PDFReader
    let wrong: Bool
    @State private var password = ""
    @State private var isAsking = false

    var body: some View {
        ContentUnavailableView {
            Label("This PDF asks for a password", systemImage: "lock.doc")
        } description: {
            if wrong {
                Text("That is not its password.").accessibilityIdentifier("viewer.pdf.password.wrong")
            } else {
                Text("Ferry does not keep the password, and asks each time.")
            }
        } actions: {
            Button("Enter Password") { isAsking = true }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("viewer.pdf.password")
        }
        .alert("This PDF asks for a password", isPresented: $isAsking) {
            SecureField("Password", text: $password)
            Button("Cancel", role: .cancel) { password = "" }
            Button("Open") {
                let given = password
                password = ""
                Task { await reader.unlock(given) }
            }
        }
    }
}

/// What the viewer's menu has for a PDF.
struct PDFMenuItems: View {
    let reader: PDFReader

    var body: some View {
        // Standing in the menu itself, and first: a menu inside it closed by
        // itself in the right one of two panes (iPadOS 27.3), and a phone on
        // its side, where two pages have room, shows only the first rows.
        Picker(selection: Binding(get: { reader.layout }, set: { reader.choose($0) })) {
            ForEach(ReadingLayout.offered, id: \.self) { layout in
                Label(layout.words, systemImage: layout.symbol).tag(layout)
            }
        } label: {
            Text("Page Layout")
        }
        .pickerStyle(.inline)
        Section {
            Button {
                reader.isFinding = true
            } label: {
                Label("Find in Document", systemImage: "magnifyingglass")
            }
            if reader.canBookmark {
                Button {
                    let here = reader.bookmarkHere
                    reader.setBookmark(here == nil, on: here ?? reader.page)
                } label: {
                    if reader.bookmarkHere == nil {
                        Label("Add Bookmark", systemImage: "bookmark")
                    } else {
                        Label("Remove Bookmark", systemImage: "bookmark.slash")
                    }
                }
            }
        }
        Section {
            Toggle(isOn: Binding(get: { reader.isDark }, set: { reader.setDark($0) })) {
                Label("Dark Pages", systemImage: "moon")
            }
            Toggle(isOn: Binding(get: { reader.trimsMargins }, set: { reader.setTrimsMargins($0) })) {
                Label("Trim Margins", systemImage: "crop")
            }
            if reader.layout != .continuous {
                Toggle(isOn: Binding(get: { reader.isRightToLeft }, set: { reader.setRightToLeft($0) })) {
                    Label("Right to Left", systemImage: "arrow.left")
                }
            }
        }
    }
}

/// "Page 12 of 240", at the foot of the page: a tap asks for another. After
/// a jump the way back stands beside it.
struct PDFPosition: View {
    let reader: PDFReader
    @State private var isAsking = false
    @State private var number = ""
    @State private var isShown = true
    @Environment(\.accessibilityVoiceOverEnabled) private var hasVoiceOver

    /// It lies over the foot of the page, so it goes when the page has
    /// rested a moment. A screen reader finds it at any time.
    private var isSeen: Bool { isShown || hasVoiceOver || isAsking || Self.stays }

    /// For the tests, which are slower than a person.
    private static let stays = LaunchArguments.bool("FerryPageNumberStays")

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { parts }.fixedSize()
            VStack(spacing: 8) { parts }
        }
        .font(.footnote.weight(.medium))
        .monospacedDigit()
        .buttonStyle(.plain)
        .allowsHitTesting(isSeen)
        .task(id: reader.stirred) {
            withAnimation(.easeIn(duration: 0.15)) { isShown = true }
            try? await Task.sleep(for: .seconds(3))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.6)) { isShown = false }
        }
        .alert("Go to Page", isPresented: $isAsking) {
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
    }

    @ViewBuilder
    private var parts: some View {
        if let back = reader.cameFrom, !reader.isFinding {
            Button {
                reader.goBack()
            } label: {
                capsule(Label("Back to Page \(back + 1)", systemImage: "arrow.uturn.backward"))
            }
            .accessibilityIdentifier("viewer.pdf.back")
        }
        Button {
            number = ""
            isAsking = true
        } label: {
            capsule(
                HStack(spacing: 5) {
                    if reader.bookmarkHere != nil { Image(systemName: "bookmark.fill").foregroundStyle(.tint) }
                    words
                })
        }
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

    private func capsule(_ content: some View) -> some View {
        content
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(.thinMaterial, in: .capsule)
            .contentShape(.capsule)
            // Not the button: what is not seen, a screen reader would not
            // find either.
            .opacity(isSeen ? 1 : 0)
    }

    private var words: Text {
        let shown = reader.shownPages
        if let last = shown.last, shown.count == 2 {
            return Text("Pages \(shown[0] + 1) and \(last + 1) of \(reader.count)")
        }
        return Text("Page \(reader.page + 1) of \(reader.count)")
    }
}

extension ReadingLayout {
    static let offered: [ReadingLayout] = [.continuous, .single, .double, .doubleTitle]

    var words: LocalizedStringKey {
        switch self {
        case .continuous: "Continuous Scroll"
        case .single: "One Page"
        case .double: "Two Pages"
        case .doubleTitle: "Two Pages, Title Page Alone"
        }
    }

    var symbol: String {
        switch self {
        case .continuous: "scroll"
        case .single: "doc"
        case .double: "book"
        case .doubleTitle: "book.closed"
        }
    }
}
