import FerryCore
import SwiftUI

/// What changed in one file, made for a phone: lines wrap, one number each,
/// and a + or − sign beside the tint, so that nothing is said by color
/// alone (SPEC §22.7).
struct DiffView: View {
    @Environment(GitSession.self) private var git
    @Environment(\.dismiss) private var dismiss
    let repositoryId: Int64
    let change: GitFileChange
    let scope: GitDiffScope

    @State private var diff: GitDiff?
    @State private var error: FerryError?
    @State private var asksToDiscard = false

    /// Whether the file can be staged, unstaged or discarded from here.
    private var isWork: Bool { scope == .unstaged || scope == .staged }

    var body: some View {
        Group {
            if let diff {
                content(diff.content)
            } else if let error {
                ErrorState(title: "Could not show the changes", error: error) { Task { await load() } }
            } else {
                LoadingState()
            }
        }
        .navigationTitle(Text(verbatim: FileNames.name(of: change.path)))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if isWork, change.kind != .conflicted {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Discard…", systemImage: "arrow.uturn.backward") { asksToDiscard = true }
                        .accessibilityIdentifier("git.diff.discard")
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button(scope == .staged ? "Unstage" : "Stage") { Task { await move() } }
                        .accessibilityIdentifier("git.diff.stage")
                }
            }
        }
        .confirmationDialog(
            "Discard the changes to “\(FileNames.name(of: change.path))”?", isPresented: $asksToDiscard,
            titleVisibility: .visible
        ) {
            Button("Discard Changes", role: .destructive) {
                Task {
                    let paths = [change.path] + [change.oldPath].compactMap { $0 }
                    let done = await git.attempt("Could not discard the changes", on: repositoryId) {
                        try await git.core.gitDiscard(id: repositoryId, paths: paths)
                    }
                    if done { dismiss() }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            if change.kind == .added {
                Text(
                    "The file is new, so it is deleted. Recently Discarded, under Changes, can put it back for a while."
                )
            } else {
                Text(
                    "The file goes back to the last commit. Recently Discarded, under Changes, can put your changes back for a while."
                )
            }
        }
        .task { await load() }
    }

    @ViewBuilder private func content(_ content: GitDiff.Content) -> some View {
        switch content {
        case .lines(let hunks) where hunks.allSatisfy(\.lines.isEmpty):
            ContentUnavailableView(
                "No Lines Changed", systemImage: "equal.circle",
                description: Text("The file is empty, or only its name changed."))
        case .lines(let hunks):
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(hunks.enumerated()), id: \.offset) { index, hunk in
                        header(hunk, first: index == 0)
                        ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                            DiffLine(line: line)
                        }
                    }
                }
                .padding(.vertical, 8)
            }
            .accessibilityIdentifier("git.diff")
        case .binary:
            ContentUnavailableView(
                "Not a Text File", systemImage: "doc", description: Text("Its changes cannot be shown as lines."))
        case .tooLarge:
            ContentUnavailableView(
                "Too Large to Show", systemImage: "doc.text.magnifyingglass",
                description: Text("Open the file in Browse to read it."))
        }
    }

    private func header(_ hunk: GitHunk, first: Bool) -> some View {
        let line = hunk.lines.first.flatMap { $0.new ?? $0.old } ?? 1
        return VStack(alignment: .leading, spacing: 4) {
            if !first { Divider() }
            Text(hunk.heading.map { "Line \(line) · \($0)" } ?? "Line \(line)")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .accessibilityAddTraits(.isHeader)
        }
    }

    private func load() async {
        error = nil
        do {
            diff = try await git.core.gitDiff(id: repositoryId, path: change.path, in: scope)
        } catch {
            self.error = FerryError.from(error)
        }
    }

    private func move() async {
        let done = await git.attempt("Could not change what is staged", on: repositoryId) {
            if scope == .staged {
                try await git.core.gitUnstage(id: repositoryId, paths: [change.path])
            } else {
                try await git.core.gitStage(id: repositoryId, paths: [change.path])
            }
        }
        if done { dismiss() }
    }
}

private struct DiffLine: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .footnote) private var gutter: CGFloat = 34
    let line: GitLine

    private var sign: String {
        switch line.kind {
        case .same: " "
        case .added: "+"
        case .removed: "−"
        }
    }

    private var ground: Color {
        switch line.kind {
        case .same: .clear
        case .added: .green.opacity(0.16)
        case .removed: .red.opacity(0.16)
        }
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            // At the largest sizes the numbers would leave no room for text.
            if !typeSize.isAccessibilitySize {
                Text(verbatim: (line.new ?? line.old).map(String.init) ?? "")
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .frame(minWidth: gutter, alignment: .trailing)
            }
            Text(verbatim: sign).fontWeight(.bold)
            Text(verbatim: line.text.isEmpty ? " " : line.text)
                .frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
        }
        .font(.footnote.monospaced())
        .padding(.horizontal, 8)
        .padding(.vertical, 1)
        .background(ground)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    private var spoken: Text {
        // A line with nothing on it would be an element with nothing to say.
        let blank = line.text.allSatisfy(\.isWhitespace)
        let text = blank ? String(localized: "blank line") : line.text
        return switch line.kind {
        case .same: Text(verbatim: text)
        case .added: Text("Added: \(text)")
        case .removed: Text("Removed: \(text)")
        }
    }
}

#if DEBUG
    #Preview("A file's changes") {
        GitPreview {
            DiffView(
                repositoryId: 1, change: GitFileChange(path: "README.md", oldPath: nil, kind: .modified),
                scope: .unstaged)
        }
    }
#endif
