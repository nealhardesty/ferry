import FerryCore
import SwiftUI

/// Google Drive (SPEC §8.5, D-10): Ferry signs in with a Google client ID of
/// the user's own, so there is nothing shared to revoke and no weekly
/// expiry. This screen says what that means and takes the ID.
///
/// The sign-in itself is not in this build: the core does not export it yet
/// (ARCHITECTURE §9.7). The screen says so, keeps the ID in the Keychain for
/// when it is, and never puts it anywhere else (SPEC §25).
struct DriveSetupView: View {
    @Environment(SetupSession.self) private var setup
    @State private var clientID = ""
    @State private var saved = false
    @State private var problem: Problem?
    @State private var isSigningIn = false

    var body: some View {
        Form {
            Section {
                Label {
                    Text("Signing in to Google Drive arrives in a later build of Ferry.")
                        .font(.body.weight(.semibold))
                } icon: {
                    Image(systemName: "clock.badge")
                        .foregroundStyle(.secondary)
                }
                .accessibilityIdentifier("drive.not-built")
                Text(
                    "You can get ready now: make your client ID and keep it here. Ferry will use it the day sign-in is switched on."
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }

            Section {
                step(1, "In the Google Cloud console, make a project and switch on the Google Drive API.")
                step(
                    2,
                    "Set up the consent screen and publish it as In production. Left in testing, the sign-in expires every 7 days."
                )
                step(3, "Create an OAuth client ID of type iOS, for the bundle ID com.roadwaffle.ferry.")
                step(4, "Copy the client ID and paste it below.")
            } header: {
                Text("Your own client ID")
            } footer: {
                Text(
                    "Google shows an “unverified app” warning for a client of your own. That is expected: the app is yours, and nobody else can use it."
                )
            }

            Section {
                TextField(
                    text: $clientID, prompt: Text(verbatim: "1234567890-abc….apps.googleusercontent.com"),
                    axis: .vertical
                ) { Text("Client ID") }
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .font(.footnote.monospaced())
                .accessibilityIdentifier("drive.client-id")
                Button(saved ? "Kept in the Keychain" : "Keep in the Keychain") {
                    setup.services.clientIDs.setGoogleClientID(clientID.trimmingCharacters(in: .whitespacesAndNewlines))
                    saved = true
                }
                .disabled(saved || !Self.looksLikeClientID(clientID))
                .accessibilityIdentifier("drive.keep")
                if !clientID.isEmpty, !Self.looksLikeClientID(clientID) {
                    Text("A Google client ID ends in .apps.googleusercontent.com.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            } footer: {
                Text("Kept in this device's Keychain. It is never written to a file, a log or an export.")
            }

            Section {
                Button {
                    Task { await signIn() }
                } label: {
                    HStack {
                        Text("Sign In to Google")
                        if isSigningIn {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(!Self.looksLikeClientID(clientID) || isSigningIn)
                .accessibilityIdentifier("drive.sign-in")
                if let problem {
                    ProblemRow(problem: problem, symbol: "clock.badge")
                        .accessibilityIdentifier("drive.problem")
                }
            }

            Section {
                HandbookLink(.connections)
            }
        }
        .navigationTitle("Google Drive")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            if let kept = setup.services.clientIDs.googleClientID() {
                clientID = kept
                saved = true
            }
        }
        .onChange(of: clientID) { _, _ in
            if clientID != setup.services.clientIDs.googleClientID() { saved = false }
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

    private func signIn() async {
        isSigningIn = true
        defer { isSigningIn = false }
        do {
            _ = try await setup.core.signInToGoogle(clientId: clientID.trimmingCharacters(in: .whitespacesAndNewlines))
        } catch {
            let error = FerryError.from(error)
            problem =
                error.isNotBuilt
                ? Problem(
                    "Google Drive arrives in a later build.",
                    advice: "Your client ID is kept, and nothing was sent to Google.", error: error)
                : Problem(error)
        }
    }

    static func looksLikeClientID(_ text: String) -> Bool {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return value.hasSuffix(".apps.googleusercontent.com") && value.count > 30 && !value.contains(" ")
    }
}

#Preview {
    SetupPreview { _ in
        NavigationStack { DriveSetupView() }
    }
}
