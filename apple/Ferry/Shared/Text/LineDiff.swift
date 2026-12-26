import Foundation

/// Two texts compared by line: what each has that the other does not, in
/// the order a reader meets them.
///
/// The stand-in core answers `CompareCore` with this, over its sample
/// files. It is the standard library's longest-common-subsequence
/// difference, so it is exact and not fast: fine for the notes and
/// configuration files a person compares by eye, and capped so that it is
/// never asked for more.
enum LineDiff {
    /// Lines of each version looked at, at most.
    static let lineLimit = 4000

    static func compare(hub: String, target: String) -> LineComparison {
        let hubAll = lines(of: hub)
        let targetAll = lines(of: target)
        let hubLines = Array(hubAll.prefix(lineLimit))
        let targetLines = Array(targetAll.prefix(lineLimit))
        let difference = targetLines.difference(from: hubLines)

        var removed = Set<Int>()
        var inserted = Set<Int>()
        for change in difference {
            switch change {
            case .remove(let offset, _, _): removed.insert(offset)
            case .insert(let offset, _, _): inserted.insert(offset)
            }
        }

        var out: [LineComparison.Line] = []
        out.reserveCapacity(hubLines.count + inserted.count)
        var h = 0
        var t = 0
        func add(_ kind: LineComparison.Kind, _ text: String) {
            out.append(
                LineComparison.Line(
                    id: out.count, kind: kind, hubNumber: kind == .onlyInTarget ? nil : h + 1,
                    targetNumber: kind == .onlyInHub ? nil : t + 1, text: text))
        }
        while h < hubLines.count || t < targetLines.count {
            if h < hubLines.count, removed.contains(h) {
                add(.onlyInHub, hubLines[h])
                h += 1
            } else if t < targetLines.count, inserted.contains(t) {
                add(.onlyInTarget, targetLines[t])
                t += 1
            } else if h < hubLines.count, t < targetLines.count {
                add(.same, hubLines[h])
                h += 1
                t += 1
            } else {
                // Unreachable for a well-formed difference; never loop.
                break
            }
        }
        return LineComparison(
            lines: out, truncated: hubAll.count > lineLimit || targetAll.count > lineLimit)
    }

    /// A text's lines, whichever line endings it uses. A last line with no
    /// ending is a line; an ending at the very end does not make an empty one.
    static func lines(of text: String) -> [String] {
        guard !text.isEmpty else { return [] }
        var lines = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
            .split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        if lines.last == "" { lines.removeLast() }
        return lines
    }
}
