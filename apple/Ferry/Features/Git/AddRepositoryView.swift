import FerryCore
import SwiftUI

/// Add Location › Git Repository: one tap on a repository of the GitHub
/// account clones it; any other is an address with a user name and token.
struct AddRepositoryView: View {
    @Environment(GitSession.self) private var git
    @Environment(SetupSession.self) private var setup
    /// Called with the new location when a clone has finished.
    let onAdded: (Int64) -> Void
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: AddRepositoryModel?

        func model(_ core: any CoreClient) -> AddRepositoryModel {
            if let model { return model }
            let made = AddRepositoryModel(core: core)
            model = made
            return made
        }
    }

    var body: some View {
        AddRepositoryForm(model: holder.model(git.core), onAdded: onAdded)
    }
}

private struct AddRepositoryForm: View {
    @Environment(GitSession.self) private var git
    @Environment(SetupSession.self) private var setup
    @Bindable var model: AddRepositoryModel
    let onAdded: (Int64) -> Void
    @State private var signsIn = false

    /// Folders on this device a repository can go into: iOS keeps only
    /// these open to git.
    private var folders: [LocationRecord] {
        setup.storageLocations.filter { location in
            location.kind == .device && location.id != setup.ownFolderId
                && git.repository(inLocation: location.id) == nil
        }
    }

    var body: some View {
        Form {
            if let cloning = model.cloning {
                CloningSection(cloning: cloning, cancel: model.cancel)
            } else if let problem = model.problem {
                Section { ProblemRow(problem: problem).accessibilityIdentifier("git.add.problem") }
            }
            // The same section throughout, never one made anew: the system
            // takes a password field that goes for a sign-in that worked,
            // and offers to save the token (found 2026-12-29).
            if model.cloning == nil || !model.token.isEmpty {
                addressSection.disabled(model.cloning != nil)
            }
            if model.cloning == nil {
                options
                gitHub
            }
        }
        .navigationTitle("Git Repository")
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(model.cloning != nil)
        .interactiveDismissDisabled(model.hasTyped)
        .sheet(isPresented: $signsIn) { GitHubSignInView() }
        .sheet(item: $model.certificate) { certificate in
            CertificateSheet(certificate: certificate) { accept in Task { await model.answer(accept: accept) } }
        }
        .task(id: Search(login: git.account?.login, query: model.query)) {
            guard git.account != nil else { return }
            if model.listed { try? await Task.sleep(for: .milliseconds(300)) }
            if !Task.isCancelled { await model.list() }
        }
        .onChange(of: model.cloned?.id) { _, _ in
            guard let cloned = model.cloned else { return }
            Task {
                await git.reload()
                onAdded(cloned.locationId)
            }
        }
    }

    private struct Search: Equatable {
        var login: String?
        var query: String
    }

    private var addressSection: some View {
        Section {
            TextField("Address", text: $model.address, prompt: Text(verbatim: "https://example.com/name.git"))
                .keyboardType(.URL)
                .textContentType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("git.add.address")
            if model.normalized != nil {
                TextField("User name", text: $model.user)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("git.add.user")
                SecretField(title: "Token", text: $model.token, isToken: true, identifier: "git.add.token")
                Button {
                    Task { await model.cloneAddress(signedIn: git.account != nil) }
                } label: {
                    Text("Clone")
                        .font(.headline)
                        .frame(maxWidth: .infinity, minHeight: 30)
                }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("git.add.clone")
            }
        } header: {
            Text("From an address")
        } footer: {
            if let note = model.addressNote {
                Text(note)
            } else if model.normalized != nil {
                Text("Leave the user name and token empty for a repository anyone can read.")
            }
        }
    }

    private var options: some View {
        Section {
            Picker("Keep It In", selection: $model.locationId) {
                Text("\(SetupSession.ownFolderName) › Ferry › Repositories").tag(Int64?.none)
                ForEach(folders, id: \.id) { Text(verbatim: $0.name).tag(Int64?.some($0.id)) }
            }
            .pickerStyle(.navigationLink)
            .accessibilityIdentifier("git.add.location")
            Toggle("Recent History Only", isOn: $model.shallow)
                .accessibilityIdentifier("git.add.shallow")
        } header: {
            Text("Options")
        } footer: {
            Text("Recent history only is quicker for a large repository. You can get the rest later.")
        }
    }

    @ViewBuilder private var gitHub: some View {
        if git.account == nil {
            Section("From GitHub") {
                Button("Sign In to GitHub…") { signsIn = true }
                    .accessibilityIdentifier("git.add.sign-in")
            }
        } else {
            Section {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
                    TextField("Search your repositories", text: $model.query)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("git.add.search")
                }
                if let problem = model.listProblem {
                    ProblemRow(problem: problem)
                    if problem.error?.kind() == .auth {
                        Button("Sign In Again…") { signsIn = true }
                    } else {
                        Button("Try Again") { Task { await model.list() } }
                    }
                } else if !model.listed {
                    ProgressView().frame(maxWidth: .infinity)
                } else if model.repositories.isEmpty {
                    Text("No repository found").foregroundStyle(.secondary)
                }
                ForEach(model.repositories) { repository in
                    Button {
                        Task { await model.clone(repository) }
                    } label: {
                        GitHubRepositoryRow(repository: repository)
                    }
                    .buttonStyle(.plain)
                    .accessibilityHint(Text("Clones it to this device"))
                    .accessibilityIdentifier("git.add.repository.\(repository.fullName)")
                    .task { await model.more(after: repository) }
                }
                if model.next != nil { ProgressView().frame(maxWidth: .infinity) }
            } header: {
                Text("From GitHub")
            } footer: {
                Text("Tap one to clone it.")
            }
        }
    }
}

private struct GitHubRepositoryRow: View {
    let repository: GitHubRepository

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: repository.isPrivate ? "lock" : "arrow.triangle.branch")
                .foregroundStyle(.secondary)
                .accessibilityLabel(repository.isPrivate ? Text("Private") : Text(verbatim: ""))
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: repository.fullName).fixedSize(horizontal: false, vertical: true)
                if let summary = repository.summary, !summary.isEmpty {
                    Text(verbatim: summary).font(.footnote).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 8)
            if let size = repository.sizeKB {
                Text(verbatim: FileFormat.size(size * 1024)).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .frame(minHeight: 44)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The clone under way, with Cancel.
private struct CloningSection: View {
    let cloning: AddRepositoryModel.Cloning
    let cancel: () -> Void

    var body: some View {
        Section {
            VStack(alignment: .leading, spacing: 10) {
                Text("Cloning “\(cloning.name)”").font(.headline)
                ProgressView(value: cloning.progress?.fraction)
                    .progressViewStyle(.linear)
                Text(verbatim: cloning.progress.map { FileFormat.size($0.bytes) } ?? " ")
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            .padding(.vertical, 6)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("git.add.progress")
            Button("Cancel", role: .cancel, action: cancel)
                .disabled(cloning.stopping)
                .accessibilityIdentifier("git.add.cancel")
        } footer: {
            Text("Keep Ferry open until it is done.")
        }
    }
}
