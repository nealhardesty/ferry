import FerryCore
import SwiftUI

/// What Changes does: stage, unstage, discard and commit (SPEC §11.1).
@MainActor
@Observable
final class ChangesModel {
    let repositoryId: Int64
    private let git: GitSession
    /// Kept by the session, so that looking at the history does not lose it.
    var message: String {
        get { git.messages[repositoryId] ?? "" }
        set { git.messages[repositoryId] = newValue }
    }
    private(set) var working = false
    /// The files Discard asks about.
    var discarding: [GitFileChange] = []
    /// What was discarded and can be put back.
    private(set) var discarded: [GitDiscarded] = []

    init(repositoryId: Int64, git: GitSession) {
        self.repositoryId = repositoryId
        self.git = git
    }

    var status: GitStatus { git.status(repositoryId) }
    /// With nothing staged, the button commits everything.
    var commitsAll: Bool { status.staged.isEmpty }
    var hasConflicts: Bool { (status.staged + status.unstaged).contains { $0.kind == .conflicted } }
    var canCommit: Bool {
        !working && !status.isClean && !hasConflicts
            && !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    func stage(_ paths: [String]) async {
        await run("Could not stage") { try await $0.gitStage(id: self.repositoryId, paths: paths) }
    }

    func unstage(_ paths: [String]) async {
        await run("Could not unstage") { try await $0.gitUnstage(id: self.repositoryId, paths: paths) }
    }

    func discard(_ changes: [GitFileChange]) async {
        let paths = changes.flatMap { [$0.path] + [$0.oldPath].compactMap { $0 } }
        await run("Could not discard the changes") { try await $0.gitDiscard(id: self.repositoryId, paths: paths) }
        await readDiscarded()
    }

    func readDiscarded() async {
        discarded = (try? await git.core.gitDiscarded(id: repositoryId)) ?? []
    }

    func restore(_ kept: GitDiscarded) async {
        await run("Could not put the files back") { try await $0.gitRestore(id: self.repositoryId, discarded: kept.id) }
        await readDiscarded()
    }

    /// Commits what is staged, or everything when nothing is. The message
    /// is kept when it fails.
    func commit() async {
        guard canCommit else { return }
        let all = commitsAll ? status.unstaged.flatMap { [$0.path] + [$0.oldPath].compactMap { $0 } } : []
        let text = message.trimmingCharacters(in: .whitespacesAndNewlines)
        let done = await run("Could not commit", again: { [weak self] in await self?.commit() }) { core in
            if !all.isEmpty { try await core.gitStage(id: self.repositoryId, paths: all) }
            try await core.gitCommit(id: self.repositoryId, message: text)
        }
        if done {
            message = ""
            git.say(String(localized: "Committed"), for: repositoryId)
        }
    }

    @discardableResult
    private func run(
        _ title: LocalizedStringResource, again: (() async -> Void)? = nil,
        _ work: (any CoreClient) async throws -> Void
    ) async -> Bool {
        guard !working else { return false }
        working = true
        defer { working = false }
        return await git.attempt(title, on: repositoryId, again: again) { try await work(git.core) }
    }
}

/// Changes (SPEC §16.2): the message and Commit at the top, then what is
/// staged and what is not. A tap on a file shows what changed in it.
struct ChangesView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: ChangesModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        ChangesList(model: model, notice: git.notices[repositoryId])
            .task {
                await git.refresh(repositoryId)
                await model.readDiscarded()
            }
            .refreshable { await git.refresh(repositoryId) }
    }

    private func make() -> ChangesModel {
        let model = ChangesModel(repositoryId: repositoryId, git: git)
        holder.model = model
        return model
    }
}

private struct ChangesList: View {
    @Bindable var model: ChangesModel
    let notice: String?
    @Environment(\.dynamicTypeSize) private var typeSize
    @FocusState private var writing: Bool

    var body: some View {
        let status = model.status
        List {
            if status.isClean {
                ContentUnavailableView {
                    Label("No Changes", systemImage: "checkmark.circle")
                } description: {
                    Text("Files you change in this repository are listed here.")
                }
                .listRowBackground(Color.clear)
                .accessibilityIdentifier("git.changes.none")
            } else {
                Section {
                    TextField("Message", text: $model.message, axis: .vertical)
                        .lineLimit(1...6)
                        .focused($writing)
                        .accessibilityIdentifier("git.commit.message")
                    Button {
                        writing = false
                        Task { await model.commit() }
                    } label: {
                        Text(model.commitsAll ? "Commit All" : "Commit Staged")
                            .font(.headline)
                            .frame(maxWidth: .infinity, minHeight: 30)
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(!model.canCommit)
                    .accessibilityIdentifier("git.commit")
                } footer: {
                    if model.hasConflicts {
                        Text("Files are in conflict. Resolve them in the tool that started the merge.")
                    }
                }
                if !status.staged.isEmpty {
                    section("Staged", status.staged, staged: true)
                }
                if !status.unstaged.isEmpty {
                    section(status.staged.isEmpty ? "Files" : "Not Staged", status.unstaged, staged: false)
                }
            }
            if !model.discarded.isEmpty {
                Section("Recently Discarded") {
                    ForEach(model.discarded) { kept in
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: kept.files.map(FileNames.name(of:)).joined(separator: ", "))
                                    .lineLimit(3)
                                Text(verbatim: FileFormat.day(kept.timeMs))
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                            .accessibilityElement(children: .combine)
                            Spacer(minLength: 8)
                            Button("Put Back") { Task { await model.restore(kept) } }
                                .buttonStyle(.borderless)
                                .frame(minHeight: 44)
                                .disabled(model.working)
                                .accessibilityIdentifier("git.restore")
                        }
                    }
                }
            }
        }
        .interactiveDismissDisabled(!model.message.isEmpty)
        .navigationTitle("Changes")
        .navigationBarTitleDisplayMode(.inline)
        .overlay(alignment: .bottom) {
            if let notice, status.isClean {
                Text(verbatim: notice)
                    .font(.subheadline)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    .background(.regularMaterial, in: .capsule)
                    .padding(.bottom, 16)
            }
        }
        .confirmationDialog(
            question,
            isPresented: Binding(get: { !model.discarding.isEmpty }, set: { if !$0 { model.discarding = [] } }),
            titleVisibility: .visible, presenting: model.discarding.isEmpty ? nil : model.discarding
        ) { changes in
            Button("Discard Changes", role: .destructive) { Task { await model.discard(changes) } }
                .accessibilityIdentifier("git.discard.confirm")
            Button("Cancel", role: .cancel) {}
        } message: { changes in
            if changes.contains(where: { $0.kind == .added }) {
                Text("New files are deleted. Recently Discarded can put them back for a while.")
            } else {
                Text("Files go back to the last commit. Recently Discarded can put your changes back for a while.")
            }
        }
        .accessibilityIdentifier("git.changes.list")
    }

    private var question: Text {
        if model.discarding.count == 1, let only = model.discarding.first {
            return Text("Discard the changes to “\(FileNames.name(of: only.path))”?")
        }
        return Text("Discard the changes to \(model.discarding.count) files?")
    }

    private func section(_ title: LocalizedStringResource, _ changes: [GitFileChange], staged: Bool) -> some View {
        Section {
            ForEach(changes) { change in
                HStack(spacing: 4) {
                    Button {
                        Task {
                            if staged { await model.unstage([change.path]) } else { await model.stage([change.path]) }
                        }
                    } label: {
                        Image(systemName: staged ? "checkmark.circle.fill" : "circle")
                            .font(.title3)
                            .foregroundStyle(staged ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                            .tapArea()
                    }
                    .buttonStyle(.borderless)
                    .disabled(change.kind == .conflicted || model.working)
                    .accessibilityLabel(staged ? Text("Unstage \(change.path)") : Text("Stage \(change.path)"))
                    .accessibilityIdentifier(staged ? "git.unstage.\(change.path)" : "git.stage.\(change.path)")
                    NavigationLink(value: GitRoute.diff(change, staged ? .staged : .unstaged)) {
                        FileChangeRow(change: change)
                    }
                    .accessibilityIdentifier("git.file.\(change.path)")
                }
                .listRowInsets(EdgeInsets(top: 4, leading: 8, bottom: 4, trailing: 16))
                .swipeActions {
                    Button("Discard…") { model.discarding = [change] }
                        .tint(.red)
                }
                .contextMenu {
                    Button {
                        model.discarding = [change]
                    } label: {
                        Label("Discard…", systemImage: "arrow.uturn.backward")
                    }
                }
                .linkRow()
            }
        } header: {
            let layout =
                typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 0)) : AnyLayout(HStackLayout())
            layout {
                Text(title)
                if !typeSize.isAccessibilitySize { Spacer() }
                Button(staged ? "Unstage All" : "Stage All") {
                    let paths = changes.filter { $0.kind != .conflicted }.map(\.path)
                    Task { if staged { await model.unstage(paths) } else { await model.stage(paths) } }
                }
                .font(.subheadline)
                .frame(minHeight: 44)
                .contentShape(.rect)
                .disabled(model.working)
                .accessibilityIdentifier(staged ? "git.unstage-all" : "git.stage-all")
            }
            .textCase(nil)
        }
    }
}

/// One changed file: its name, the folder it is in, and what happened to it.
struct FileChangeRow: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    let change: GitFileChange

    var body: some View {
        HStack(spacing: 10) {
            // The largest sizes need the whole width for the name; the line
            // below it says the same in words.
            if !typeSize.isAccessibilitySize {
                Image(systemName: GitWords.symbol(change.kind))
                    .foregroundStyle(change.kind == .conflicted ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: FileNames.name(of: change.path))
                    .fixedSize(horizontal: false, vertical: true)
                Text(verbatim: detail)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if typeSize.isAccessibilitySize { counts }
            }
            if !typeSize.isAccessibilitySize {
                Spacer(minLength: 4)
                counts
            }
        }
        .frame(minHeight: 44)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var counts: some View {
        if let added = change.added, let removed = change.removed, added + removed > 0 {
            Text(verbatim: "+\(added) −\(removed)")
                .font(.footnote.monospacedDigit())
                .foregroundStyle(.secondary)
                .accessibilityLabel(Text("\(added) lines added, \(removed) removed"))
        }
    }

    private var detail: String {
        var parts = [String(localized: GitWords.kind(change.kind))]
        if let old = change.oldPath { parts.append(String(localized: "was \(old)")) }
        let folder = FileNames.parent(of: change.path)
        if !folder.isEmpty { parts.append(folder) }
        return parts.joined(separator: " · ")
    }
}

#if DEBUG
    #Preview("Changes") {
        GitPreview { ChangesView(repositoryId: 1) }
    }
#endif
