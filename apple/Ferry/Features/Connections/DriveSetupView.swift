import FerryCore
import SwiftUI

/// Google Drive (SPEC §8.5, D-10): Ferry signs in with a Google client ID of
/// the user's own, so there is nothing shared to revoke and no weekly
/// expiry. This screen says how to make one, takes it, and signs in.
struct DriveSetupView: View {
    @State private var model: DriveSignInModel
    /// Called when Drive has been added as a location.
    var onAdded: (LocationRecord) -> Void

    init(session: SetupSession, onAdded: @escaping (LocationRecord) -> Void = { _ in }) {
        _model = State(initialValue: DriveSignInModel(session: session))
        self.onAdded = onAdded
    }

    var body: some View {
        @Bindable var model = model
        Form {
            if !model.accounts.isEmpty {
                Section {
                    ForEach(model.accounts, id: \.id) { account in
                        DriveAccountRow(model: model, account: account)
                    }
                } header: {
                    Text("Signed-in accounts")
                }
            }

            Section {
                step(1, "In the Google Cloud console, make a project and switch on the Google Drive API.")
                step(
                    2,
                    "Set up the consent screen and publish it as In production. Left in testing, the sign-in expires every 7 days."
                )
                step(3, "Create an OAuth client ID of type iOS, for the bundle ID com.roadwaffle.ferry.")
                step(4, "Copy the client ID, paste it below, and sign in.")
            } header: {
                Text("Your own client ID")
            } footer: {
                Text(
                    "Ferry has no Google client of its own, so nobody else's mistake can cut you off. Google shows an “unverified app” warning for a client of your own. That is expected: the app is yours."
                )
            }

            Section {
                TextField(
                    text: $model.clientID, prompt: Text(verbatim: "1234567890-abc….apps.googleusercontent.com"),
                    axis: .vertical
                ) { Text("Client ID") }
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .font(.footnote.monospaced())
                .accessibilityIdentifier("drive.client-id")
                if !model.clientID.isEmpty, !model.looksValid {
                    Text("A Google client ID ends in .apps.googleusercontent.com.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("drive.client-id.hint")
                }
                Button {
                    Task { await model.signIn() }
                } label: {
                    HStack {
                        Label("Sign In to Google", systemImage: "person.crop.circle.badge.checkmark")
                        if model.isWorking {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(!model.canSignIn)
                .accessibilityIdentifier("drive.sign-in")
            } footer: {
                Text(
                    "Google's own page opens for the sign-in; Ferry never sees your Google password. The client ID is kept in this device's Keychain and nowhere else."
                )
            }

            if let problem = model.problem {
                Section {
                    ProblemRow(problem: problem)
                        .accessibilityIdentifier("drive.problem")
                }
            }

            Section {
                HandbookLink(.connections)
            }
        }
        .navigationTitle("Google Drive")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .onDisappear { model.keepClientID() }
        .onChange(of: model.location) { _, location in
            if let location { onAdded(location) }
        }
    }

    private func step(_ number: Int, _ text: LocalizedStringResource) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(verbatim: "\(number)")
                .font(.subheadline.weight(.bold).monospacedDigit())
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(text)
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Step \(number): \(Text(text))"))
    }
}

/// One Google account: who it is, whether its sign-in still works, and what
/// can be done about it.
struct DriveAccountRow: View {
    let model: DriveSignInModel
    let account: AccountRecord

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Image(systemName: "person.crop.circle")
                    .font(.title2)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: account.login ?? account.displayName)
                    HStack(spacing: 4) {
                        Image(
                            systemName: account.state == .ok
                                ? "checkmark.circle.fill" : "person.crop.circle.badge.exclamationmark"
                        )
                        .accessibilityHidden(true)
                        Text(account.state == .ok ? "Signed in" : "Needs sign-in")
                    }
                    .font(.subheadline)
                    .foregroundStyle(account.state == .ok ? .green : .red)
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("drive.account.\(account.id)")

            if account.state != .ok {
                Button("Sign In Again") {
                    Task { await model.signInAgain(account) }
                }
                .accessibilityIdentifier("drive.account.sign-in-again")
            } else if model.connection(for: account) == nil {
                Button("Add Its Drive as a Location") {
                    Task { await model.use(account) }
                }
                .accessibilityIdentifier("drive.account.use")
            }
        }
        .buttonStyle(.borderless)
        .disabled(model.isWorking)
        .padding(.vertical, 2)
    }
}

#if DEBUG
    #Preview {
        SetupPreview { session in
            NavigationStack { DriveSetupView(session: session) }
        }
    }
#endif
