import FerryCore
import SwiftUI

/// The Google account behind a Drive connection (SPEC §8.5): who it is, how
/// full the Drive is, and signing in again or out.
struct DriveAccountSection: View {
    @State private var model: DriveSignInModel
    let accountId: Int64?
    @State private var info: DriveAccountInfo?
    @State private var confirmsSignOut = false

    init(session: SetupSession, accountId: Int64?) {
        _model = State(initialValue: DriveSignInModel(session: session))
        self.accountId = accountId
    }

    private var account: AccountRecord? { model.accounts.first { $0.id == accountId } }

    var body: some View {
        Section {
            if let account {
                LabeledContent("Account") {
                    Text(verbatim: info?.email ?? account.login ?? account.displayName)
                }
                .accessibilityIdentifier("drive.detail.account")
                if let info, let used = info.used {
                    LabeledContent("Storage") {
                        if let total = info.total {
                            Text(
                                "\(Int64(clamping: used).formatted(.byteCount(style: .file))) used of \(Int64(clamping: total).formatted(.byteCount(style: .file)))"
                            )
                        } else {
                            Text("\(Int64(clamping: used).formatted(.byteCount(style: .file))) used")
                        }
                    }
                }
                if account.state == .ok {
                    Button("Sign Out…", role: .destructive) { confirmsSignOut = true }
                        .accessibilityIdentifier("drive.detail.sign-out")
                } else {
                    Label(
                        "Google no longer accepts this sign-in.",
                        systemImage: "person.crop.circle.badge.exclamationmark"
                    )
                    .foregroundStyle(.red)
                    .accessibilityIdentifier("drive.detail.needs-sign-in")
                    Button {
                        Task {
                            await model.signInAgain(account)
                            await loadInfo()
                        }
                    } label: {
                        HStack {
                            Text("Sign In Again")
                            if model.isWorking {
                                Spacer()
                                ProgressView()
                            }
                        }
                    }
                    .disabled(model.isWorking)
                    .accessibilityIdentifier("drive.detail.sign-in-again")
                }
            } else {
                LabeledContent("Account") { Text("Not signed in") }
            }
            if let problem = model.problem {
                ProblemRow(problem: problem)
            }
        } header: {
            Text("Google account")
        } footer: {
            Text(
                "Signing out removes the sign-in from this device and tells Google. The connection and its locations stay, and work again when you sign in."
            )
        }
        .task {
            await model.load()
            await check()
            await loadInfo()
        }
        .confirmationDialog("Sign out of Google Drive?", isPresented: $confirmsSignOut, titleVisibility: .visible) {
            Button("Sign Out", role: .destructive) {
                Task {
                    if let account { await model.signOut(account) }
                    info = nil
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Nothing in your Drive is touched. Syncs that use it wait until you sign in again.")
        }
    }

    /// Asks Google whether the saved sign-in still works. Being offline is
    /// not a refusal, and changes nothing.
    private func check() async {
        guard let account, account.state == .ok else { return }
        await model.verify(account)
    }

    private func loadInfo() async {
        guard let account, account.state == .ok else { return }
        info = await model.info(for: account)
    }
}
