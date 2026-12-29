import FerryCore
import SwiftUI

/// The bar under the path of every folder in a repository (SPEC §11.1): the
/// branch and how things stand, which open the repository's screen, and
/// the one Sync button. Nothing in any other folder.
struct RepositoryBar: View {
    @Environment(GitSession.self) private var git: GitSession?
    @Environment(\.dynamicTypeSize) private var typeSize
    let place: ItemPlace
    /// The folder holds a `.git` of its own, on this device.
    var isWorkingCopy = false
    @State private var adding = false

    var body: some View {
        // A plain container, so the look at the folder happens in one that
        // turns out to be in no repository too.
        VStack(spacing: 0) {
            if let git, let id = git.known(place)?.repositoryId, let repository = git.repository(id) {
                bar(repository, git)
            } else if let git, git.loaded, isWorkingCopy, !adding {
                // Cloned by another app, or removed from Ferry before.
                ListBanner(
                    symbol: "arrow.triangle.branch", text: "This folder is a git repository", actionTitle: "Add",
                    action: { Task { await add(git) } }
                )
                .padding(.horizontal, 12)
                .accessibilityIdentifier("git.here")
            }
        }
        .task(id: place) { await git?.look(at: place) }
    }

    private func add(_ git: GitSession) async {
        adding = true
        defer { adding = false }
        do {
            _ = try await git.core.gitAdd(at: place)
            await git.reload()
            await git.look(at: place)
        } catch {
            git.tell(Problem(FerryError.from(error), title: "Could not add the repository", in: nil))
        }
    }

    private func bar(_ repository: GitRepository, _ git: GitSession) -> some View {
        let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 8))
        return layout {
            Button {
                git.open(repository.id)
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: repository.needsAttention ? "exclamationmark.triangle" : "arrow.triangle.branch")
                        .foregroundStyle(repository.needsAttention ? AnyShapeStyle(.orange) : AnyShapeStyle(.tint))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(verbatim: repository.branch)
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
                            .truncationMode(.middle)
                        Text(verbatim: git.notices[repository.id] ?? GitWords.standing(repository))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                            .lineLimit(typeSize.isAccessibilitySize ? 4 : 1)
                    }
                    Image(systemName: "chevron.forward")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.tertiary)
                        .accessibilityHidden(true)
                }
                .frame(minHeight: 44)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .combine)
            .accessibilityHint(Text("Opens changes, history and branches"))
            .accessibilityIdentifier("git.bar")
            if !typeSize.isAccessibilitySize { Spacer(minLength: 8) }
            GitSyncButton(repository: repository)
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Sync, or Stop while it is at work.
struct GitSyncButton: View {
    @Environment(GitSession.self) private var git
    let repository: GitRepository
    /// Across the whole of a form's row.
    var wide = false

    var body: some View {
        let busy = git.isSyncing(repository.id)
        Button {
            if busy { git.stop(repository.id) } else { Task { await git.sync(repository.id) } }
        } label: {
            HStack(spacing: 6) {
                if busy {
                    ProgressView().controlSize(.small)
                    Text("Stop")
                } else {
                    Image(systemName: "arrow.triangle.2.circlepath").accessibilityHidden(true)
                    Text("Sync")
                }
            }
            .font(wide ? .headline : .subheadline.weight(.semibold))
            .frame(maxWidth: wide ? .infinity : nil, minHeight: wide ? 30 : 24)
        }
        .buttonBorderShape(.capsule)
        .modifier(Prominence(prominent: wide && !busy))
        .frame(minHeight: 44)
        .contentShape(.rect)
        .disabled(repository.unusual != nil && !busy)
        .accessibilityIdentifier(wide ? "git.repository.sync" : "git.sync")
    }

    private struct Prominence: ViewModifier {
        let prominent: Bool

        func body(content: Content) -> some View {
            if prominent {
                content.buttonStyle(.borderedProminent)
            } else {
                content.buttonStyle(.bordered)
            }
        }
    }
}

/// Git's status of a row in Browse, where sync's is.
struct GitMarkView: View {
    @Environment(GitSession.self) private var git: GitSession?
    let item: BrowseItem

    var body: some View {
        if let mark = git?.mark(of: item) {
            Image(systemName: mark.symbol)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(mark == .conflicted ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                .accessibilityLabel(Text(mark.label))
                .accessibilityIdentifier("git.mark.\(item.name)")
        }
    }
}
