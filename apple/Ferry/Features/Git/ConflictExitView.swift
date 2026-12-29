import FerryCore
import SwiftUI

/// The one way out when a sync finds that both sides changed the same
/// things (SPEC §11.2): the work goes to a new branch, and on GitHub a pull
/// request is offered from there. Nothing was pushed, nothing was lost.
struct ConflictExitView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    @State private var name = ""
    @State private var taken: Set<String> = []
    @State private var working = false

    static let advice: LocalizedStringResource = "Nothing was pushed and nothing was lost."

    static func headline(_ conflict: GitConflict) -> LocalizedStringResource {
        switch conflict.reason {
        case GitCode.rewritten: "The history on the server was replaced."
        case GitCode.conflictMerges: "Your commits cannot be put on top of the new ones."
        default: "You and the remote changed the same files."
        }
    }

    var body: some View {
        if let repository = git.repository(repositoryId) {
            if case .conflict(let conflict)? = repository.attention {
                form(repository, conflict)
            } else {
                ContentUnavailableView("Nothing Needs Attention", systemImage: "checkmark.circle")
            }
        }
    }

    private func form(_ repository: GitRepository, _ conflict: GitConflict) -> some View {
        let wanted = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let refusal = GitWords.refusal(branch: wanted, taken: taken)
        return Form {
            Section {
                ProblemRow(problem: Problem(Self.headline(conflict), advice: Self.advice))
                ForEach(conflict.files, id: \.self) { file in
                    Label {
                        Text(verbatim: file).fixedSize(horizontal: false, vertical: true)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                    }
                }
            }
            Section {
                TextField("Branch name", text: $name)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("git.conflict.branch")
                Button {
                    Task { await exit(repository, to: wanted) }
                } label: {
                    HStack {
                        if working { ProgressView().controlSize(.small) }
                        Text("Push to a New Branch")
                    }
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 30)
                }
                .buttonStyle(.borderedProminent)
                .disabled(wanted.isEmpty || refusal != nil || working)
                .accessibilityIdentifier("git.conflict.push")
            } header: {
                Text("Put your work on a new branch")
            } footer: {
                if let refusal {
                    Text(refusal)
                } else if repository.isOnGitHub {
                    Text("Then open a pull request, and bring the two together on GitHub.")
                } else {
                    Text("Then bring the two together where the repository is kept.")
                }
            }
        }
        .navigationTitle("Both Have Changed")
        .navigationBarTitleDisplayMode(.inline)
        .task { await suggest() }
    }

    /// Fills in a free name.
    private func suggest() async {
        taken = Set(((try? await git.core.gitBranches(id: repositoryId)) ?? []).map(\.name))
        guard name.isEmpty else { return }
        let set = (try? await git.core.settingJSON(key: SettingKey<String?>.deviceName.name)).flatMap {
            try? JSONDecoder().decode(String?.self, from: Data($0.utf8))
        }
        name = GitWords.exitBranch(device: set ?? UIDevice.current.name, date: Date(), taken: taken)
    }

    private func exit(_ repository: GitRepository, to branch: String) async {
        working = true
        defer { working = false }
        let done = await git.attempt("Could not push to a new branch", on: repository.id) {
            try await git.core.gitPushToNewBranch(id: repository.id, name: branch)
        }
        guard done else { return }
        git.say(String(localized: "Pushed to \(branch)"), for: repository.id)
        // Back to the repository, and on GitHub straight on to the form.
        git.sheet?.path = repository.isOnGitHub ? [.newPullRequest] : []
    }
}
