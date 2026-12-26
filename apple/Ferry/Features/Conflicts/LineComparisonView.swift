import SwiftUI

/// A line comparison (SPEC §6.7), drawn: side by side where the screen is
/// wide, one column with a sign on each line where it is not.
///
/// Whose line a line is, is said three ways and never by colour alone
/// (SPEC §22.7): a sign in the gutter, the side it sits on, and a spoken
/// label. Long runs of lines that are the same are folded to one row.
struct LineComparisonView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.dynamicTypeSize) private var typeSize
    let comparison: LineComparison
    let names: SideNames

    @State private var unfolded: Set<Int> = []

    /// One row to draw: a line, or a fold of lines that are the same.
    enum Row: Identifiable, Equatable {
        case line(LineComparison.Line)
        case fold(first: Int, count: Int)

        var id: Int {
            switch self {
            case .line(let line): line.id
            case .fold(let first, _): -first - 1
            }
        }
    }

    /// Lines kept on each side of a change.
    static let context = 3

    /// Folds every run of same lines longer than the context on both
    /// sides, unless the user opened it.
    static func rows(_ lines: [LineComparison.Line], unfolded: Set<Int> = []) -> [Row] {
        var rows: [Row] = []
        var index = 0
        while index < lines.count {
            guard lines[index].kind == .same else {
                rows.append(.line(lines[index]))
                index += 1
                continue
            }
            var end = index
            while end < lines.count, lines[end].kind == .same { end += 1 }
            let run = lines[index..<end]
            let head = index == 0 ? 0 : context
            let tail = end == lines.count ? 0 : context
            if run.count > head + tail + 1, !unfolded.contains(index) {
                rows += run.prefix(head).map(Row.line)
                rows.append(.fold(first: index, count: run.count - head - tail))
                rows += run.suffix(tail).map(Row.line)
            } else {
                rows += run.map(Row.line)
            }
            index = end
        }
        return rows
    }

    private var sideBySide: Bool { sizeClass == .regular && !typeSize.isAccessibilitySize }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if comparison.answer == .compared { summary }
            if comparison.answer == .tooLarge {
                Label(
                    "These versions are too large to compare line by line (over 1 MB). Open each to read it.",
                    systemImage: "doc.text.magnifyingglass"
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("compare.too-large")
            } else if comparison.answer == .notText {
                Label(
                    "One of these versions is not text, so there are no lines to compare. Open each to see it.",
                    systemImage: "doc.questionmark"
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("compare.not-text")
            } else if comparison.isIdentical {
                Label(
                    comparison.onlyLineEndings
                        ? "The two versions have the same text. They differ only in how their lines end."
                        : "The two versions have the same text.", systemImage: "equal.circle"
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("compare.identical")
            } else {
                if sideBySide {
                    HStack(spacing: 8) {
                        Text(verbatim: names.hub).frame(maxWidth: .infinity, alignment: .leading)
                        Text(verbatim: names.target).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                }
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Self.rows(comparison.lines, unfolded: unfolded)) { row in
                        switch row {
                        case .line(let line):
                            if sideBySide { pair(line) } else { single(line) }
                        case .fold(let first, let count):
                            Button {
                                unfolded.insert(first)
                            } label: {
                                Label {
                                    Text("^[\(count) line](inflect: true) the same")
                                } icon: {
                                    Image(systemName: "ellipsis")
                                }
                                .font(.footnote)
                                .frame(maxWidth: .infinity, minHeight: 32)
                            }
                            .buttonStyle(.borderless)
                            .accessibilityHint(Text("Shows them"))
                            .accessibilityIdentifier("compare.fold")
                        }
                    }
                }
                .background(.quaternary.opacity(0.35), in: .rect(cornerRadius: 10, style: .continuous))
                .clipShape(.rect(cornerRadius: 10, style: .continuous))
            }
            if comparison.coarse {
                Text(
                    "These versions differ a great deal. They were compared in blocks, so more lines may be marked than changed."
                )
                .font(.footnote)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("compare.coarse")
            }
            if comparison.truncated {
                Text("These files are long. Only the beginning of each was compared.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("compare.truncated")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("compare")
    }

    private var summary: some View {
        VStack(alignment: .leading, spacing: 2) {
            if comparison.onlyInHub > 0 {
                Label {
                    Text("^[\(comparison.onlyInHub) line](inflect: true) only in \(names.hub)")
                } icon: {
                    Image(systemName: "minus.circle")
                }
            }
            if comparison.onlyInTarget > 0 {
                Label {
                    Text("^[\(comparison.onlyInTarget) line](inflect: true) only in \(names.target)")
                } icon: {
                    Image(systemName: "plus.circle")
                }
            }
        }
        .font(.subheadline)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("compare.summary")
    }

    // MARK: One column

    private func single(_ line: LineComparison.Line) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(verbatim: sign(line.kind))
                .frame(width: 14)
                .foregroundStyle(.secondary)
            Text(verbatim: line.text.isEmpty ? " " : line.text)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.footnote.monospaced())
        .padding(.horizontal, 8)
        .padding(.vertical, 2)
        .background(tint(line.kind))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: spoken(line)))
        // Text to be read, not something to press: without the trait the
        // accessibility audit measures a line of a file as a button.
        .accessibilityAddTraits(.isStaticText)
        .accessibilityIdentifier(identifier(line.kind))
    }

    // MARK: Two columns

    private func pair(_ line: LineComparison.Line) -> some View {
        HStack(alignment: .top, spacing: 2) {
            cell(line.kind == .onlyInTarget ? nil : line.text, number: line.hubNumber, kind: line.kind)
            cell(line.kind == .onlyInHub ? nil : line.text, number: line.targetNumber, kind: line.kind)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: spoken(line)))
        // Text to be read, not something to press: without the trait the
        // accessibility audit measures a line of a file as a button.
        .accessibilityAddTraits(.isStaticText)
        .accessibilityIdentifier(identifier(line.kind))
    }

    private func cell(_ text: String?, number: Int?, kind: LineComparison.Kind) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(verbatim: number.map(String.init) ?? "")
                .frame(width: 34, alignment: .trailing)
                .foregroundStyle(.tertiary)
            Text(verbatim: text.map { $0.isEmpty ? " " : $0 } ?? " ")
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.footnote.monospaced())
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(text == nil ? AnyShapeStyle(.quaternary.opacity(0.5)) : AnyShapeStyle(tint(kind)))
    }

    // MARK: Words

    private func sign(_ kind: LineComparison.Kind) -> String {
        switch kind {
        case .same: " "
        case .onlyInHub: "−"
        case .onlyInTarget: "+"
        }
    }

    private func tint(_ kind: LineComparison.Kind) -> Color {
        switch kind {
        case .same: .clear
        case .onlyInHub: .orange.opacity(0.18)
        case .onlyInTarget: .teal.opacity(0.18)
        }
    }

    private func identifier(_ kind: LineComparison.Kind) -> String {
        switch kind {
        case .same: "compare.line.same"
        case .onlyInHub: "compare.line.hub"
        case .onlyInTarget: "compare.line.target"
        }
    }

    private func spoken(_ line: LineComparison.Line) -> String {
        let text = line.text.isEmpty ? String(localized: "An empty line") : line.text
        switch line.kind {
        case .same: return text
        case .onlyInHub: return String(localized: "Only in \(names.hub): \(text)")
        case .onlyInTarget: return String(localized: "Only in \(names.target): \(text)")
        }
    }
}

#if DEBUG
    #Preview {
        ScrollView {
            LineComparisonView(
                comparison: LineDiff.compare(
                    hub: "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven",
                    target: "one\ntwo\n3\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\ntwelve"),
                names: SideNames(hub: "NAS", target: "iPhone")
            )
            .padding()
        }
    }
#endif
