import FerryCore
import SwiftUI

/// Signing in to GitHub (SPEC §11.4): with a code approved in the browser
/// when this build can, or with a pasted token.
@MainActor
@Observable
final class GitHubSignInModel {
    private let core: any CoreClient
    private(set) var ways: GitHubSignInWays?
    private(set) var run: (any GitHubSignInRun)?
    private(set) var working = false
    private(set) var problem: Problem?
    private(set) var account: GitHubAccount?
    var token = ""

    init(core: any CoreClient) { self.core = core }

    var code: GitHubCode? { run?.code }
    /// Whether something would be lost if the sheet were swiped away: a
    /// token, or a code being typed on GitHub's page.
    var hasTyped: Bool { working || !token.isEmpty }

    func load() async {
        guard ways == nil else { return }
        do {
            ways = try await core.gitHubSignInInfo()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    /// Gets a code, then waits until it is approved.
    func askForCode() async {
        guard !working else { return }
        working = true
        problem = nil
        defer {
            working = false
            run = nil
        }
        do {
            let run = try await core.gitHubBeginSignIn()
            self.run = run
            account = try await run.wait()
        } catch {
            show(error)
        }
    }

    func useToken() async {
        let token = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !working, !token.isEmpty else { return }
        working = true
        problem = nil
        defer { working = false }
        do {
            account = try await core.gitHubSignIn(token: token)
            self.token = ""
        } catch {
            show(error)
        }
    }

    func cancel() { run?.cancel() }

    private func show(_ error: any Error) {
        let error = FerryError.from(error)
        if error.kind() != .cancelled { problem = Problem(error) }
    }
}

struct GitHubSignInView: View {
    @Environment(GitSession.self) private var git
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    var done: (GitHubAccount) -> Void = { _ in }
    @State private var model: GitHubSignInModel?
    @State private var copied = false

    var body: some View {
        NavigationStack {
            Form {
                if let model, let ways = model.ways {
                    if let code = model.code {
                        codeSection(code)
                    } else {
                        if ways.offersCode { startSection(model, ways) }
                        tokenSection(model, ways)
                    }
                }
                if let problem = model?.problem {
                    ProblemRow(problem: problem).accessibilityIdentifier("github.problem")
                }
            }
            .navigationTitle("Sign In to GitHub")
            .navigationBarTitleDisplayMode(.inline)
            .interactiveDismissDisabled(model?.hasTyped == true)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") {
                        model?.cancel()
                        dismiss()
                    }
                    .accessibilityIdentifier("github.cancel")
                }
            }
            .task {
                let model = model ?? GitHubSignInModel(core: git.core)
                self.model = model
                await model.load()
            }
            .onChange(of: model?.account) { _, account in
                guard let account else { return }
                git.signedIn(account)
                done(account)
                dismiss()
            }
            .onDisappear { model?.cancel() }
        }
    }

    private func startSection(_ model: GitHubSignInModel, _ ways: GitHubSignInWays) -> some View {
        Section {
            Button {
                Task { await model.askForCode() }
            } label: {
                Text("Sign In with a Code")
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 30)
            }
            .buttonStyle(.borderedProminent)
            .disabled(model.working)
            .accessibilityIdentifier("github.code.start")
            permissions(ways.codePermissions)
        } footer: {
            Text("Ferry shows a code. Type it on GitHub’s page in the browser, and you are signed in.")
        }
    }

    private func codeSection(_ code: GitHubCode) -> some View {
        Section {
            Text(verbatim: code.code)
                .font(.largeTitle.monospaced().weight(.semibold))
                .minimumScaleFactor(0.5)
                .lineLimit(1)
                .frame(maxWidth: .infinity)
                .textSelection(.enabled)
                .accessibilityLabel(Text(verbatim: code.code.map(String.init).joined(separator: " ")))
                .accessibilityIdentifier("github.code")
            Button {
                copy(code)
            } label: {
                Label(copied ? "Copied" : "Copy Code", systemImage: copied ? "checkmark" : "doc.on.doc")
            }
            .accessibilityIdentifier("github.code.copy")
            Button {
                copy(code)
                if let page = code.address { openURL(page) }
            } label: {
                Text("Copy and Open GitHub")
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 30)
            }
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("github.code.open")
            HStack(spacing: 10) {
                ProgressView()
                Text("Waiting for GitHub").foregroundStyle(.secondary)
            }
        } footer: {
            Text("Paste the code on GitHub’s page, then come back here.")
        }
    }

    private func tokenSection(_ model: GitHubSignInModel, _ ways: GitHubSignInWays) -> some View {
        @Bindable var model = model
        return Section {
            SecretField(title: "Token", text: $model.token, isToken: true, identifier: "github.token")
            Button {
                Task { await model.useToken() }
            } label: {
                HStack {
                    Text("Sign In with This Token")
                    if model.working, !model.token.isEmpty { ProgressView() }
                }
            }
            .disabled(model.working || model.token.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            .accessibilityIdentifier("github.token.use")
            if let page = ways.tokenPage {
                Link(destination: page) { Label("Make a Token on GitHub", systemImage: "arrow.up.right.square") }
            }
            permissions(ways.tokenPermissions)
        } header: {
            Text(ways.offersCode ? "Or use a token" : "Use a token")
        } footer: {
            Text("The token is kept in this device’s Keychain and sent only to GitHub.")
        }
    }

    private func permissions(_ list: [GitHubSignInWays.Permission]) -> some View {
        ForEach(list) { permission in
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: permission.name).font(.subheadline.weight(.medium))
                Text(verbatim: permission.reason).font(.footnote).foregroundStyle(.secondary)
            }
            .accessibilityElement(children: .combine)
        }
    }

    private func copy(_ code: GitHubCode) {
        UIPasteboard.general.string = code.code
        copied = true
    }
}
