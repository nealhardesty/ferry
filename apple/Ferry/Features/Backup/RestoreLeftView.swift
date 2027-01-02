import FerryCore
import SwiftUI

/// Settings › Backup › Left to Do (SPEC §13).
struct RestoreLeftView: View {
    var body: some View {
        RestoreLeftList { EmptyView() }
            .navigationTitle("Left to Do")
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// What is left to do after a restore, each with its button. What is done
/// goes from the list by itself.
struct RestoreLeftList<Top: View>: View {
    @Environment(SetupSession.self) private var setup
    @Environment(GitSession.self) private var git: GitSession?
    @ViewBuilder let top: () -> Top

    @State private var model = RestoreLeftModel()
    @State private var asking: RestoreTask?
    @State private var tokenFor: RestoredRepository?
    @State private var token = ""

    var body: some View {
        Form {
            top()
            if setup.restoreTasks.isEmpty {
                Section {
                    Label("Nothing is left to do.", systemImage: "checkmark.circle")
                        .accessibilityIdentifier("left.nothing")
                }
            }
            section("Folders on This Device", "Choose where each one is on this device.") {
                if case .folder = $0 { true } else { false }
            }
            section("Passwords and Sign-Ins", "These were not in the backup.") {
                switch $0 {
                case .connection, .account, .vault: true
                default: false
                }
            }
            section("Repositories", "Cloned again from their server.") {
                if case .repository = $0 { true } else { false }
            }
            section("Syncs", "The first run after this deletes nothing in either folder.") {
                if case .sync = $0 { true } else { false }
            }
        }
        .task { await setup.refreshRestoreTasks() }
        .problemAlert($model.problem)
        .sheet(item: $asking) { task in sheet(task).environment(setup) }
        .alert(
            "Token", isPresented: Binding(get: { tokenFor != nil }, set: { if !$0 { tokenFor = nil } }),
            presenting: tokenFor
        ) { repository in
            SecureField("Token", text: $token)
            Button("Clone") {
                let given = token
                token = ""
                Task { await model.clone(repository, token: given, in: setup) }
            }
            Button("Cancel", role: .cancel) { token = "" }
        } message: { repository in
            Text("The token that \(repository.name) was cloned with is not in the backup.")
        }
    }

    @ViewBuilder
    private func section(
        _ title: LocalizedStringResource, _ footer: LocalizedStringResource, _ belongs: (RestoreTask) -> Bool
    ) -> some View {
        let tasks = setup.restoreTasks.filter(belongs)
        if !tasks.isEmpty {
            Section {
                ForEach(tasks) { row($0) }
            } header: {
                Text(title)
            } footer: {
                Text(footer)
            }
        }
    }

    @ViewBuilder
    private func row(_ task: RestoreTask) -> some View {
        switch task {
        case .folder(let record):
            line(task, record.name, record.was, "folder.badge.questionmark") {
                button("Choose Folder…", record.name) { Task { await model.choose(record, in: setup) } }
            }
        case .connection(let record, let key):
            line(task, record.name, nil, "server.rack", leave: true) {
                button(key ? "Give Its Key…" : "Give Password…", record.name) { asking = task }
            }
        case .account(let record):
            line(task, record.displayName, record.login, "person.crop.circle", leave: true) {
                button("Sign In…", record.displayName) {
                    if record.kind == .google {
                        Task { await model.signIn(record, in: setup) }
                    } else {
                        asking = task
                    }
                }
            }
        case .vault(let status):
            line(task, status.vault.name, nil, "lock.shield", leave: true) {
                if setup.location(status.vault.storageLocationId)?.waitsToBePicked == true {
                    Text("Choose its folder first.").font(.footnote).foregroundStyle(.secondary)
                } else {
                    button("Unlock…", status.vault.name) { asking = task }
                }
            }
        case .repository(let repository):
            line(task, repository.name, repository.address, "arrow.triangle.branch", leave: true) {
                if model.cloning == repository.id {
                    HStack(spacing: 10) {
                        ProgressView()
                        Button("Stop") { model.stopCloning() }
                            .buttonStyle(.borderless)
                            .accessibilityIdentifier("left.stop.\(repository.name)")
                    }
                } else {
                    button("Clone", repository.name) {
                        if repository.userName != nil, !repository.hasToken {
                            tokenFor = repository
                        } else {
                            Task { await model.clone(repository, token: nil, in: setup) }
                        }
                    }
                    .disabled(model.cloning != nil)
                }
            }
        case .sync(let id, let name, let waits):
            line(task, name, nil, "arrow.triangle.2.circlepath", leave: true) {
                if waits {
                    Text("Choose its folder first.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("left.waits.\(name)")
                } else {
                    button("Turn On", name) { Task { await model.turnOn(id, in: setup) } }
                }
            }
        }
    }

    /// A row: the name, what it was, and under them its button, where large
    /// text has room for it.
    private func line<Action: View>(
        _ task: RestoreTask, _ name: String, _ detail: String?, _ symbol: String, leave: Bool = false,
        @ViewBuilder action: () -> Action
    ) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol)
                .foregroundStyle(.tint)
                .frame(width: 28)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: name)
                    if let detail, !detail.isEmpty {
                        Text(verbatim: detail)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                            .truncationMode(.middle)
                    }
                }
                .accessibilityElement(children: .combine)
                action()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("left.\(task.id)")
        .swipeActions {
            if leave {
                Button("Remove from List") { Task { await setup.leaveOut(task) } }.tint(.orange)
            }
        }
        .contextMenu {
            if leave {
                Button("Remove from List", systemImage: "minus.circle") { Task { await setup.leaveOut(task) } }
            }
        }
    }

    private func button(
        _ title: LocalizedStringResource, _ name: String, _ action: @escaping () -> Void
    ) -> some View {
        Button(action: action) { Text(title) }
            .buttonStyle(.bordered)
            .buttonBorderShape(.capsule)
            .controlSize(.small)
            .font(.subheadline.weight(.medium))
            .accessibilityLabel(Text("\(String(localized: title)) \(name)"))
            .accessibilityIdentifier("left.do.\(name)")
    }

    @ViewBuilder
    private func sheet(_ task: RestoreTask) -> some View {
        switch task {
        case .connection(let record, let key):
            if key {
                ConnectionEditSheet(connectionId: record.id)
            } else {
                ConnectionSignInSheet(connectionId: record.id)
            }
        case .vault(let status):
            UnlockVaultView(session: setup, vaultId: status.vault.id)
        case .account:
            if let git {
                GitHubSignInView { _ in Task { await setup.refreshRestoreTasks() } }.environment(git)
            }
        case .folder, .repository, .sync:
            EmptyView()
        }
    }
}

/// What the buttons of the list do.
@MainActor
@Observable
final class RestoreLeftModel {
    private(set) var cloning: String?
    private var run: (any GitCloneRun)?
    var problem: Problem?

    func choose(_ location: LocationRecord, in setup: SetupSession) async {
        do {
            try await setup.chooseFolder(for: location)
        } catch {
            problem = Problem(FerryError.from(error), title: "Could not use that folder", in: nil)
        }
    }

    func signIn(_ account: AccountRecord, in setup: SetupSession) async {
        let model = DriveSignInModel(session: setup)
        await model.load()
        await model.signInAgain(account)
        problem = model.problem
        await setup.refreshRestoreTasks()
    }

    func turnOn(_ syncId: Int64, in setup: SetupSession) async {
        do {
            try await setup.core.setSyncEnabled(id: syncId, enabled: true)
        } catch {
            problem = Problem(FerryError.from(error), title: "Could not turn on the sync", in: nil)
        }
        await setup.refreshRestoreTasks()
    }

    func clone(_ repository: RestoredRepository, token: String?, in setup: SetupSession) async {
        guard cloning == nil else { return }
        cloning = repository.id
        defer {
            cloning = nil
            run = nil
        }
        do {
            let run: any GitCloneRun
            if let token {
                run = try await setup.core.gitClone(
                    GitCloneRequest(
                        address: repository.address, name: repository.name, parent: nil, shallow: false,
                        credentials: token.isEmpty ? .none : .token(user: repository.userName ?? "", token: token),
                        certificate: nil))
            } else {
                run = try await setup.core.cloneRestoredRepository(id: repository.id)
            }
            self.run = run
            _ = try await run.wait()
            await setup.refresh()
        } catch {
            let error = FerryError.from(error)
            if error.kind() != .cancelled {
                problem = Problem(error, title: "Could not clone “\(repository.name)”", in: nil)
            }
        }
        await setup.refreshRestoreTasks()
    }

    func stopCloning() { run?.cancel() }
}

#if DEBUG
    #Preview {
        SetupPreview { _ in NavigationStack { RestoreLeftView() } }
    }
#endif
