import FerryCore
import SwiftUI

/// What a person can do about a problem, offered as a button beside it
/// (SPEC §22.4): an error says what happened and offers the next step.
enum ProblemStep: Equatable, Sendable {
    case unlock(vaultId: Int64, name: String)
    case signIn(connectionId: Int64)
    /// A computer over SSH shows another fingerprint, or was never looked
    /// at: signing in again is not the answer (SPEC §8.12).
    case checkComputer(connectionId: Int64)
    /// A computer over SSH gives its files in another way than before.
    case otherWay(connectionId: Int64)
    /// The Settings app: iCloud, permissions.
    case openSettings
    case tryAgain

    var title: String {
        switch self {
        case .unlock(_, let name): String(localized: "Unlock “\(name)”…")
        case .signIn: String(localized: "Sign In…")
        case .checkComputer: String(localized: "Compare Fingerprints…")
        case .otherWay: String(localized: "Use the Other Way")
        case .openSettings: String(localized: "Open Settings")
        case .tryAgain: String(localized: "Try Again")
        }
    }

    /// What Ferry knows about where the problem happened.
    struct Scene: Equatable, Sendable {
        /// The vault the location is the inside of, when it is locked.
        var lockedVault: (id: Int64, name: String)?
        /// The connection the location is on.
        var connectionId: Int64?
        var canRetry = false

        static func == (one: Scene, other: Scene) -> Bool {
            one.lockedVault?.id == other.lockedVault?.id && one.connectionId == other.connectionId
                && one.canRetry == other.canRetry
        }
    }

    /// The one step that fits, or none: then the alert has only OK.
    ///
    /// | The error | The step |
    /// |---|---|
    /// | Locked, and the vault is known and locked | Unlock |
    /// | The sign-in was refused, and the connection is known | Sign In |
    /// | A computer's files come in another way now | Use the Other Way |
    /// | iCloud Drive is off | Open Settings |
    /// | Could work a second time, and the screen can repeat it | Try Again |
    static func step(for error: FerryError?, in scene: Scene) -> ProblemStep? {
        guard let error else { return scene.canRetry ? .tryAgain : nil }
        if error.kind() == .locked, let vault = scene.lockedVault {
            return .unlock(vaultId: vault.id, name: vault.name)
        }
        if SshCode.isHostKey(error.code), let connectionId = scene.connectionId {
            return .checkComputer(connectionId: connectionId)
        }
        if SshCode.isOtherWay(error.code), let connectionId = scene.connectionId {
            return .otherWay(connectionId: connectionId)
        }
        if error.kind() == .auth, let connectionId = scene.connectionId { return .signIn(connectionId: connectionId) }
        if error.code == CloudCode.unavailable { return .openSettings }
        guard scene.canRetry else { return nil }
        switch error.kind() {
        case .unreachable, .quota, .internal: return .tryAgain
        default: return error.detail().retryable ? .tryAgain : nil
        }
    }
}

extension Problem {
    /// The alert's title: what was being done when a screen says so, or
    /// what happened.
    var alertTitle: String { String(localized: title ?? headline) }

    /// The alert's words: what happened (when the title is the attempt),
    /// what to do next, and the code in a line of its own. The code is
    /// never the message: it is for a report.
    var alertMessage: String {
        var lines: [String] = []
        var sentence = title == nil ? "" : String(localized: headline)
        if let advice {
            sentence += (sentence.isEmpty ? "" : " ") + String(localized: advice)
        }
        if !sentence.isEmpty { lines.append(sentence) }
        if let code = error?.code { lines.append(String(localized: "Details: \(code)")) }
        return lines.joined(separator: "\n\n")
    }
}

/// The one way a failure with nowhere of its own on the screen is shown:
/// what happened, what to do next, and the next step as a button. Unlock
/// and Sign In are done here, over whatever is on screen (a sheet too),
/// and what failed is tried again when they succeed.
private struct ProblemAlert: ViewModifier {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(\.openURL) private var openURL
    @Binding var problem: Problem?
    @State private var doing: Doing?

    /// A step that needs a sheet, and what to repeat after it.
    private struct Doing: Identifiable {
        let id = UUID()
        var step: ProblemStep
        var retry: Problem.Retry?
    }

    func body(content: Content) -> some View {
        content
            .alert(
                Text(verbatim: problem?.alertTitle ?? ""),
                isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } }),
                presenting: problem
            ) { problem in
                if let step = step(for: problem) {
                    Button(step.title) { take(step, problem) }
                        .accessibilityIdentifier("problem.step")
                    Button("Cancel", role: .cancel) {}
                } else {
                    Button("OK", role: .cancel) {}
                }
            } message: { problem in
                Text(verbatim: problem.alertMessage)
            }
            .sheet(item: $doing, onDismiss: nil) { doing in
                if let setup {
                    sheet(doing, setup).environment(setup)
                }
            }
    }

    private func step(for problem: Problem) -> ProblemStep? {
        ProblemStep.step(for: problem.error, in: scene(of: problem))
    }

    private func scene(of problem: Problem) -> ProblemStep.Scene {
        var scene = ProblemStep.Scene(canRetry: problem.retry != nil)
        guard let setup, let id = problem.locationId, let location = setup.location(id) else { return scene }
        if let vaultId = location.vaultId, let vault = setup.vault(vaultId), !vault.unlocked {
            scene.lockedVault = (vaultId, vault.vault.name)
        }
        scene.connectionId = location.connectionId
        return scene
    }

    private func take(_ step: ProblemStep, _ problem: Problem) {
        switch step {
        case .tryAgain:
            if let retry = problem.retry { Task { await retry.run() } }
        case .openSettings:
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        case .otherWay(let connectionId):
            guard let setup else { return }
            Task {
                if let next = await OtherWay.take(connectionId, in: setup) {
                    self.problem = next
                } else if let retry = problem.retry {
                    await retry.run()
                }
            }
        case .unlock, .checkComputer:
            doing = Doing(step: step, retry: problem.retry)
        case .signIn(let connectionId):
            guard let setup, let connection = setup.connection(connectionId) else { return }
            if connection.accountId != nil {
                // Google: its own sign-in page, no sheet of Ferry's.
                Task {
                    let renewed = await ConnectionSignIn.google(connection, in: setup)
                    if renewed, let retry = problem.retry { await retry.run() }
                }
            } else {
                doing = Doing(step: step, retry: problem.retry)
            }
        }
    }

    @ViewBuilder
    private func sheet(_ doing: Doing, _ setup: SetupSession) -> some View {
        switch doing.step {
        case .unlock(let vaultId, _):
            UnlockVaultView(session: setup, vaultId: vaultId)
                .onDisappear {
                    guard setup.vault(vaultId)?.unlocked == true, let retry = doing.retry else { return }
                    Task { await retry.run() }
                }
        case .signIn(let connectionId):
            ConnectionSignInSheet(connectionId: connectionId) {
                if let retry = doing.retry { Task { await retry.run() } }
            }
        case .checkComputer(let connectionId):
            ConnectionEditSheet(
                connectionId: connectionId, checksComputer: true,
                onSaved: { if let retry = doing.retry { Task { await retry.run() } } })
        case .openSettings, .tryAgain, .otherWay:
            EmptyView()
        }
    }
}

extension View {
    /// Shows a problem as an alert, for a failure with nowhere of its own on
    /// the screen.
    func problemAlert(_ problem: Binding<Problem?>) -> some View {
        modifier(ProblemAlert(problem: problem))
    }
}

/// Signing in to a connection again, from wherever "Needs sign-in" is
/// shown (SPEC §8.10).
@MainActor
enum ConnectionSignIn {
    /// Signs in again from a menu, whose own buttons cannot show a sheet:
    /// Google's page for a Drive connection, the password form otherwise.
    static func start(_ connection: ConnectionRecord, in setup: SetupSession) {
        if connection.accountId != nil {
            Task { _ = await google(connection, in: setup) }
        } else {
            setup.present(.signIn(connectionId: connection.id))
        }
    }

    /// Google's own page for the account behind a Drive connection.
    /// True when the account is accepted again.
    static func google(_ connection: ConnectionRecord, in setup: SetupSession) async -> Bool {
        let model = DriveSignInModel(session: setup)
        await model.load()
        guard let account = model.accounts.first(where: { $0.id == connection.accountId }) else { return false }
        await model.signInAgain(account)
        return model.renewed != nil
    }
}

/// The password of a connection, asked again: the connection's own form,
/// which tests as it saves. A computer with another fingerprint is asked
/// for that first.
struct ConnectionSignInSheet: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    let connectionId: Int64
    var done: () -> Void = {}

    var body: some View {
        NavigationStack {
            if let record = setup.connection(connectionId) {
                ConnectionFormView(
                    model: ConnectionFormModel(session: setup, editing: record),
                    onSaved: { _, _ in
                        dismiss()
                        done()
                    }, checksComputer: record.needsFingerprint
                )
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                    }
                }
            } else {
                ContentUnavailableView("This connection is no longer there", systemImage: "questionmark.folder")
            }
        }
    }
}

/// "Sign In…" beside the words "Needs sign-in", wherever they are shown.
struct SignInButton: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    let connectionId: Int64
    /// In a menu the sheet is the app's own: the menu is gone by then.
    var inMenu = false
    @State private var asks = false
    @State private var working = false

    var body: some View {
        if let setup, let connection = setup.connection(connectionId), connection.state == .needsSignIn {
            Button {
                if inMenu {
                    ConnectionSignIn.start(connection, in: setup)
                } else if connection.accountId != nil {
                    working = true
                    Task {
                        _ = await ConnectionSignIn.google(connection, in: setup)
                        working = false
                    }
                } else {
                    asks = true
                }
            } label: {
                if connection.needsFingerprint {
                    Label("Compare Fingerprints…", systemImage: "checkmark.shield")
                } else {
                    Label("Sign In…", systemImage: "person.crop.circle.badge.checkmark")
                }
            }
            .disabled(working)
            .accessibilityIdentifier("connection.sign-in.\(connection.name)")
            .sheet(isPresented: $asks) {
                ConnectionSignInSheet(connectionId: connectionId).environment(setup)
            }
        }
    }
}
