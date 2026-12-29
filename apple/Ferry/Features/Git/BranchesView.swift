import FerryCore
import SwiftUI

/// The branches of a repository: a tap switches, and New Branch makes one
/// from the current branch and switches to it (SPEC §11.1).
struct BranchesView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    @State private var branches: [GitBranch]?
    @State private var error: FerryError?
    @State private var switching: String?
    @State private var makes = false
    @State private var query = ""

    var body: some View {
        Group {
            if let branches {
                list(branches)
            } else if let error {
                ErrorState(title: "Could not read the branches", error: error) { Task { await load() } }
            } else {
                LoadingState()
            }
        }
        .navigationTitle("Branches")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("New Branch", systemImage: "plus") { makes = true }
                    .disabled(branches == nil)
                    .accessibilityIdentifier("git.branch.new")
            }
        }
        .sheet(isPresented: $makes) {
            NewBranchView(repositoryId: repositoryId, taken: names) { Task { await load() } }
        }
        .task { await load() }
    }

    private var names: Set<String> { Set((branches ?? []).map(\.name)) }

    private func list(_ all: [GitBranch]) -> some View {
        let shown = all.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
        return List {
            section("On this device", shown.filter { !$0.isRemote })
            section("On the remote", shown.filter(\.isRemote))
        }
        .searchable(text: $query, prompt: Text("Search branches"))
        .refreshable { await load() }
        .disabled(switching != nil)
        .accessibilityIdentifier("git.branches.list")
    }

    @ViewBuilder private func section(_ title: LocalizedStringResource, _ branches: [GitBranch]) -> some View {
        if !branches.isEmpty {
            Section {
                ForEach(branches) { branch in
                    Button {
                        if !branch.isCurrent { Task { await change(to: branch.name) } }
                    } label: {
                        HStack(spacing: 10) {
                            Text(verbatim: branch.name)
                                .fontWeight(branch.isCurrent ? .semibold : .regular)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 4)
                            if switching == branch.name {
                                ProgressView()
                            } else if branch.isCurrent {
                                Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
                            }
                        }
                        .frame(minHeight: 30)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(branch.isCurrent ? .isSelected : [])
                    .accessibilityIdentifier("git.branch.\(branch.name)")
                }
            } header: {
                Text(title)
            }
        }
    }

    private func load() async {
        do {
            branches = try await git.core.gitBranches(id: repositoryId)
            error = nil
        } catch {
            self.error = FerryError.from(error)
        }
    }

    private func change(to name: String) async {
        switching = name
        defer { switching = nil }
        await git.attempt("Could not switch to “\(name)”", on: repositoryId) {
            try await git.core.gitSwitchBranch(id: repositoryId, name: name)
        }
        await load()
    }
}

private struct NewBranchView: View {
    @Environment(GitSession.self) private var git
    @Environment(\.dismiss) private var dismiss
    let repositoryId: Int64
    let taken: Set<String>
    let made: () -> Void
    @State private var name = ""
    @State private var problem: Problem?
    @State private var working = false
    @FocusState private var focused: Bool

    private var wanted: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let refusal = GitWords.refusal(branch: wanted, taken: taken)
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused)
                        .submitLabel(.done)
                        .onSubmit { if !wanted.isEmpty, refusal == nil { Task { await make() } } }
                        .accessibilityIdentifier("git.branch.name")
                } footer: {
                    if let refusal {
                        Text(refusal)
                    } else {
                        Text("It starts from “\(git.repository(repositoryId)?.branch ?? "")”, with your changes.")
                    }
                }
                if let problem { ProblemRow(problem: problem) }
            }
            .navigationTitle("New Branch")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create") { Task { await make() } }
                        .disabled(wanted.isEmpty || refusal != nil || working)
                        .accessibilityIdentifier("git.branch.create")
                }
            }
            .onAppear { focused = true }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled(!name.isEmpty)
    }

    private func make() async {
        working = true
        defer { working = false }
        do {
            try await git.core.gitCreateBranch(id: repositoryId, name: wanted)
            await git.refresh(repositoryId)
            made()
            dismiss()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

#if DEBUG
    #Preview("Branches") {
        GitPreview { BranchesView(repositoryId: 1) }
    }
#endif
