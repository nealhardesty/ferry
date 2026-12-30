import FerryCore
import PDFKit
import SwiftUI

/// One line of a document's own table of contents.
struct PDFChapter: Identifiable, Equatable {
    let id: Int
    let title: String
    /// Counted from 0; `nil` where it leads nowhere in this document.
    let page: Int?
    let depth: Int

    /// As a flat list, in order. A table is as long as its author made it,
    /// and may lead back into itself: both are bounded.
    static func list(_ document: PDFDocument, most: Int = 5000) -> [PDFChapter] {
        guard let root = document.outlineRoot else { return [] }
        var list: [PDFChapter] = []
        func add(_ entry: PDFOutline, depth: Int) {
            for index in 0..<entry.numberOfChildren {
                guard list.count < most, depth < 12, let child = entry.child(at: index) else { return }
                let target = child.destination?.page ?? (child.action as? PDFActionGoTo)?.destination.page
                let page = target.map { document.index(for: $0) }
                let title = (child.label ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                list.append(
                    PDFChapter(id: list.count, title: title, page: page == NSNotFound ? nil : page, depth: depth))
                add(child, depth: depth + 1)
            }
        }
        add(root, depth: 0)
        return list
    }
}

/// Contents, page pictures and bookmarks: where to go in a document.
struct PDFContentsView: View {
    enum Part: Hashable {
        case chapters, pages, bookmarks
    }

    @Environment(\.dismiss) private var dismiss
    @Environment(BrowseServices.self) private var services
    let pane: BrowsePane
    let reader: PDFReader
    let close: () -> Void
    @State private var part = Part.pages
    private var chapters: [PDFChapter] { reader.chapters }
    @State private var isReady = false

    var body: some View {
        NavigationStack {
            Group {
                switch part {
                case .chapters: chapterList
                case .pages: PDFPageGrid(reader: reader, go: go)
                case .bookmarks: bookmarkList
                }
            }
            .safeAreaInset(edge: .top, spacing: 0) {
                Picker("Show", selection: $part) {
                    if !chapters.isEmpty { Text("Contents").tag(Part.chapters) }
                    Text("Pages").tag(Part.pages)
                    if reader.canBookmark { Text("Bookmarks").tag(Part.bookmarks) }
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(.bar)
                .accessibilityIdentifier("pdf.contents.part")
            }
            .navigationTitle("Contents")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done", action: close).accessibilityIdentifier("pdf.contents.done")
                }
            }
        }
        .onAppear {
            guard !isReady else { return }
            isReady = true
            if !chapters.isEmpty { part = .chapters }
        }
    }

    private func go(_ page: Int) {
        close()
        reader.jump(to: page)
    }

    private var here: Int? { reader.chapter(at: reader.page)?.id }

    private var chapterList: some View {
        ScrollViewReader { scroll in
            List {
                if let minutes = reader.minutesInBook, !chapters.isEmpty {
                    Text(
                        "About \(Duration.seconds(minutes * 60).formatted(.units(allowed: [.hours, .minutes], width: .abbreviated))) left in this document"
                    )
                    .font(.footnote).foregroundStyle(.secondary)
                    .accessibilityIdentifier("pdf.contents.left")
                }
                ForEach(chapters) { chapter in
                    Button {
                        if let page = chapter.page { go(page) }
                    } label: {
                        HStack(alignment: .firstTextBaseline) {
                            Text(verbatim: chapter.title)
                                .fontWeight(chapter.id == here ? .semibold : .regular)
                            Spacer(minLength: 12)
                            if let page = chapter.page {
                                Text(verbatim: "\(page + 1)").monospacedDigit().foregroundStyle(.secondary)
                            }
                        }
                        .padding(.leading, CGFloat(min(chapter.depth, 5)) * 16)
                        .contentShape(.rect)
                    }
                    .tint(.primary)
                    .disabled(chapter.page == nil)
                    .contextMenu {
                        if let page = chapter.page, reader.canRemember {
                            Button {
                                close()
                                PDFOtherPane(services: services, pane: pane).show(reader, page: page)
                            } label: {
                                Label("Open in the Other Pane", systemImage: "rectangle.split.2x1")
                            }
                        }
                    }
                    .accessibilityIdentifier("pdf.chapter.\(chapter.id)")
                }
            }
            .listStyle(.plain)
            .onAppear { if let here { scroll.scrollTo(here, anchor: .center) } }
        }
    }

    @ViewBuilder
    private var bookmarkList: some View {
        if reader.bookmarks.isEmpty {
            ContentUnavailableView {
                Label("No Bookmarks", systemImage: "bookmark")
            } description: {
                Text("Add Bookmark in the document's menu saves the page you are at. The file itself is not changed.")
            }
        } else {
            List {
                ForEach(reader.bookmarks, id: \.self) { page in
                    Button {
                        go(page)
                    } label: {
                        Label("Page \(page + 1)", systemImage: "bookmark.fill").contentShape(.rect)
                    }
                    .tint(.primary)
                    .accessibilityIdentifier("pdf.bookmark.\(page + 1)")
                }
                .onDelete { places in
                    for page in places.map({ reader.bookmarks[$0] }) { reader.setBookmark(false, on: page) }
                }
            }
            .listStyle(.plain)
        }
    }
}

/// Every page, small. A picture is made as it comes into view.
private struct PDFPageGrid: View {
    let reader: PDFReader
    let go: (Int) -> Void

    var body: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 92, maximum: 140), spacing: 14)], spacing: 16) {
                    ForEach(0..<reader.count, id: \.self) { page in
                        Button {
                            go(page)
                        } label: {
                            PDFPagePicture(reader: reader, page: page)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text("Page \(page + 1)"))
                        .accessibilityAddTraits(page == reader.page ? .isSelected : [])
                        .accessibilityIdentifier("pdf.page.\(page + 1)")
                    }
                }
                .padding(16)
            }
            .onAppear { scroll.scrollTo(reader.page, anchor: .center) }
        }
    }
}

private struct PDFPagePicture: View {
    @Environment(\.displayScale) private var displayScale
    let reader: PDFReader
    let page: Int
    @State private var picture: CGImage?

    var body: some View {
        VStack(spacing: 6) {
            ZStack {
                if let picture {
                    Image(decorative: picture, scale: displayScale)
                        .resizable()
                        .scaledToFit()
                        .border(
                            page == reader.page ? AnyShapeStyle(.tint) : AnyShapeStyle(.separator),
                            width: page == reader.page ? 3 : 1)
                } else {
                    Rectangle().fill(.quaternary)
                }
            }
            .frame(height: 124)
            HStack(spacing: 3) {
                if reader.bookmarks.contains(page) { Image(systemName: "bookmark.fill").foregroundStyle(.tint) }
                Text(verbatim: "\(page + 1)").monospacedDigit()
            }
            .font(.caption)
        }
        .contentShape(.rect)
        .task { picture = await reader.images?.picture(of: page, side: Int(130 * displayScale)) }
    }
}
