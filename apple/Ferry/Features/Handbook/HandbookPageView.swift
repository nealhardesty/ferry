import SwiftUI

/// One page of the handbook, drawn with the app's own views so that it
/// follows the text size, the colours and VoiceOver like any other screen
/// (SPEC §22.5, §22.7). It sits inside whatever navigation stack shows it.
struct HandbookPageView: View {
    let page: HandbookPage

    private var blocks: [HandbookBlock] { HandbookMarkdown.blocks(page.body) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 6) {
                    Text(verbatim: page.title)
                        .font(.largeTitle.bold())
                        .accessibilityAddTraits(.isHeader)
                    if !page.summary.isEmpty {
                        Text(verbatim: page.summary)
                            .font(.title3)
                            .foregroundStyle(.secondary)
                    }
                }
                .padding(.bottom, 4)

                ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                    HandbookBlockView(block: block)
                }
            }
            .textSelection(.enabled)
            .frame(maxWidth: 700, alignment: .leading)
            .padding()
            .frame(maxWidth: .infinity)
        }
        .navigationTitle(Text(verbatim: page.title))
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("handbook.content.\(page.id)")
    }
}

/// One block of a page.
private struct HandbookBlockView: View {
    let block: HandbookBlock

    private static func font(forHeading level: Int) -> Font {
        switch level {
        case ...1: .title.bold()
        case 2: .title2.bold()
        default: .headline
        }
    }

    var body: some View {
        switch block {
        case .heading(let level, let text):
            Text(HandbookMarkdown.inline(text))
                .font(Self.font(forHeading: level))
                .padding(.top, level <= 2 ? 8 : 2)
                .accessibilityAddTraits(.isHeader)
        case .paragraph(let text):
            Text(HandbookMarkdown.inline(text))
                .frame(maxWidth: .infinity, alignment: .leading)
        case .bullets(let items):
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Text(verbatim: "•")
                            .foregroundStyle(.secondary)
                            .accessibilityHidden(true)
                        Text(HandbookMarkdown.inline(item))
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        case .numbered(let items):
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Text(verbatim: "\(index + 1).")
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                        Text(HandbookMarkdown.inline(item))
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        case .callout(let kind, let text):
            HandbookCallout(kind: kind, text: text)
        case .table(let header, let rows):
            HandbookTable(header: header, rows: rows)
        case .rule:
            Divider()
        case .code(let text):
            Text(verbatim: text)
                .font(.callout.monospaced())
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(.secondarySystemBackground), in: .rect(cornerRadius: 10))
        }
    }
}

/// A block quote. A note or a caution says which it is in words and with a
/// symbol, never by colour alone (SPEC §22.7).
private struct HandbookCallout: View {
    let kind: HandbookCalloutKind
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            if let symbol {
                Image(systemName: symbol)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(kind == .caution ? AnyShapeStyle(.orange) : AnyShapeStyle(.tint))
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 4) {
                switch kind {
                case .note:
                    Text("Note").font(.subheadline.bold())
                case .caution:
                    Text("Caution").font(.subheadline.bold())
                case .quote:
                    EmptyView()
                }
                Text(HandbookMarkdown.inline(text))
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(.secondarySystemBackground), in: .rect(cornerRadius: 12))
        .accessibilityElement(children: .combine)
    }

    private var symbol: String? {
        switch kind {
        case .note: "info.circle"
        case .caution: "exclamationmark.triangle"
        case .quote: nil
        }
    }
}

/// A table. In a narrow window with several columns, and at the largest
/// text sizes, each row is shown as a small stack of "heading: value"
/// pairs, so nothing is squeezed or cut off.
private struct HandbookTable: View {
    let header: [String]
    let rows: [[String]]

    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.horizontalSizeClass) private var widthClass

    private var stacked: Bool {
        typeSize.isAccessibilitySize || (widthClass == .compact && header.count > 2)
    }

    var body: some View {
        Group {
            if stacked {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                        if index > 0 { Divider() }
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(Array(row.enumerated()), id: \.offset) { column, cell in
                                if !cell.isEmpty {
                                    VStack(alignment: .leading, spacing: 1) {
                                        if column > 0, column < header.count {
                                            Text(HandbookMarkdown.inline(header[column]))
                                                .font(.caption)
                                                .foregroundStyle(.secondary)
                                        }
                                        Text(HandbookMarkdown.inline(cell))
                                            .font(column == 0 ? .body.weight(.semibold) : .body)
                                    }
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 10)
                        .accessibilityElement(children: .combine)
                    }
                }
            } else {
                Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 10) {
                    GridRow {
                        ForEach(Array(header.enumerated()), id: \.offset) { _, cell in
                            Text(HandbookMarkdown.inline(cell))
                                .font(.subheadline.bold())
                                .foregroundStyle(.secondary)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                        Divider()
                            .gridCellUnsizedAxes(.horizontal)
                        GridRow {
                            ForEach(Array(header.indices), id: \.self) { column in
                                Text(HandbookMarkdown.inline(column < row.count ? row[column] : ""))
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                    }
                }
                .padding(.vertical, 12)
            }
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(.secondarySystemBackground), in: .rect(cornerRadius: 12))
    }
}

#if DEBUG
    #Preview("A page") {
        NavigationStack {
            HandbookPageView(page: HandbookPreview.page)
        }
    }
#endif
