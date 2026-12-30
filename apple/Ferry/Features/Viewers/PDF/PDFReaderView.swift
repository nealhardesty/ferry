import FerryCore
import SwiftUI

/// PDF documents (SPEC §22.10): read as a book is. Its buttons and its menu
/// are in the viewer's bar, which finds the reader through `ViewerChrome`.
struct PDFViewer: View {
    @Environment(ViewerChrome.self) private var chrome
    @Environment(BrowseServices.self) private var services
    let context: ViewerContext
    @State private var reader: PDFReader?

    var body: some View {
        Group {
            switch reader?.state {
            case nil, .opening:
                ProgressView()
            case .ready:
                if let reader { PDFCanvasView(canvas: reader.canvas) }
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
        .background(Color(uiColor: .secondarySystemBackground), ignoresSafeAreaEdges: .all)
        .task {
            guard let file = context.file, reader == nil else { return }
            let made = PDFReader(item: context.item, core: context.isEntry ? nil : services.core)
            reader = made
            chrome.readers[context.item] = made
            await made.open(file.content)
        }
        .onAppear { if let reader { chrome.readers[context.item] = reader } }
        .onDisappear {
            if chrome.readers[context.item] === reader { chrome.readers[context.item] = nil }
        }
    }
}

/// What the viewer's menu has for a PDF.
struct PDFMenuItems: View {
    let reader: PDFReader

    var body: some View {
        Section {
            Picker(selection: Binding(get: { reader.layout }, set: { reader.choose($0) })) {
                ForEach(ReadingLayout.offered, id: \.self) { layout in
                    Label(layout.words, systemImage: layout.symbol).tag(layout)
                }
            } label: {
                Label("Page Layout", systemImage: reader.layout.symbol)
            }
            .pickerStyle(.menu)
        }
    }
}

/// "Page 12 of 240", at the foot of the page.
struct PDFPosition: View {
    let reader: PDFReader

    var body: some View {
        words
            .font(.footnote.weight(.medium))
            .monospacedDigit()
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(.thinMaterial, in: .capsule)
            .accessibilityIdentifier("viewer.pdf.position")
    }

    private var words: Text {
        let shown = PDFSpread.pages(with: reader.page, of: reader.count, in: reader.layout, two: reader.showsTwo)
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
