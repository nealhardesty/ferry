import SwiftUI

/// Git cannot commit without a name and an email (SPEC §11.1). A GitHub
/// account gives both; without one they are asked for at the first commit,
/// once, and what was begun then goes on.
struct IdentityAsk {
    /// What waits for the answer.
    var goOn: () async -> Void
}

/// The question, over the app or over the Repository sheet.
struct IdentityQuestion: ViewModifier {
    @Environment(GitSession.self) private var git
    /// Only one of the two places asks.
    let active: Bool
    @State private var name = ""
    @State private var email = ""

    func body(content: Content) -> some View {
        content.alert(
            "Your Name for Commits",
            isPresented: Binding(
                get: { active && git.identityAsk != nil }, set: { if !$0 { git.identityAsk = nil } }),
            presenting: git.identityAsk
        ) { ask in
            TextField("Name", text: $name)
                .textContentType(.name)
                .accessibilityIdentifier("git.identity.name")
            TextField("Email", text: $email)
                .textContentType(.emailAddress)
                .keyboardType(.emailAddress)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("git.identity.email")
            Button("Continue") { Task { await git.answer(ask, name: name, email: email) } }
                .keyboardShortcut(.defaultAction)
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text(
                "Everyone who can read the repository sees the name and email of each commit. You can change them in Settings."
            )
        }
    }
}
