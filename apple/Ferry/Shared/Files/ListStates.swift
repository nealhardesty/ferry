import FerryCore
import SwiftUI

/// The states every list handles (SPEC §16.4), as views any list can use.

/// Nothing is cached and the answer has not come yet: the one place a
/// blank spinner is allowed.
struct LoadingState: View {
    var title: LocalizedStringResource = "Loading"

    var body: some View {
        VStack(spacing: 12) {
            ProgressView()
                .controlSize(.large)
            Text(title)
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("list.loading")
    }
}

/// What failed, what to do next, the code under Details, and a way to try
/// again (SPEC §16.4, "Error"; §22.4).
struct ErrorState: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    /// What was being done, in words: "Could not open Photos".
    let title: LocalizedStringResource
    let error: FerryError
    /// Where it happened, for a next step on the location's connection.
    var locationId: Int64?
    /// Opens a terminal there, for a computer that gives no files.
    var openTerminal: (() -> Void)?
    var retry: (() -> Void)?
    @State private var choosesOneShare = false
    @State private var comparesComputer = false

    /// The computer over SSH that shows another key than before.
    private var unproven: Int64? {
        guard SshCode.isHostKey(error.code), let locationId else { return nil }
        return setup?.location(locationId)?.connectionId
    }

    /// The computer over SSH whose files come in another way now.
    private var changed: Int64? {
        guard SshCode.isOtherWay(error.code), let locationId else { return nil }
        return setup?.location(locationId)?.connectionId
    }

    /// The connection to name one share in, when the server does not list
    /// them (SPEC §8.11).
    private var unlisted: Int64? {
        guard error.wantsOneShare, let locationId else { return nil }
        return setup?.location(locationId)?.connectionId
    }

    var body: some View {
        // For the button and for the sheet it opens.
        let unlisted = unlisted
        let unpicked = error.code == BackupCode.notPicked && setup != nil ? locationId : nil
        ContentUnavailableView {
            Label {
                Text(givesTerminalOnly ? "No Files Here" : title)
            } icon: {
                Image(systemName: givesTerminalOnly ? "terminal" : symbol)
            }
        } description: {
            Text(error.headline)
            Text(error.advice)
            ErrorDetails(error: error)
                .padding(.top, 4)
        } actions: {
            if unlisted != nil {
                Button("Choose One Share") { choosesOneShare = true }
                    .buttonStyle(.borderedProminent)
            }
            if let unpicked {
                ChooseFolderButton(locationId: unpicked, identifier: "list.choose-folder") { retry?() }
                    .buttonStyle(.borderedProminent)
            } else if unproven != nil {
                Button("Compare Fingerprints…") { comparesComputer = true }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("list.compare")
            } else if let changed {
                OtherWayButton(connectionId: changed) { retry?() }
                    .buttonStyle(.borderedProminent)
                if let retry {
                    Button("Try Again", action: retry)
                        .accessibilityIdentifier("list.retry")
                }
            } else if let openTerminal, givesTerminalOnly {
                Button("Open Terminal", action: openTerminal)
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("list.terminal")
                if let retry {
                    Button("Try Again", action: retry)
                        .accessibilityIdentifier("list.retry")
                }
            } else if let retry {
                Button("Try Again", action: retry)
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("list.retry")
            }
        }
        // Without this the name below is also the name of every button.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("list.error")
        .comparesFingerprints($comparesComputer, connectionId: unproven) { retry?() }
        .sheet(isPresented: $choosesOneShare, onDismiss: retry) {
            if let unlisted, let setup {
                ConnectionEditSheet(connectionId: unlisted, oneShare: true)
                    .environment(setup)
            }
        }
    }

    /// Nothing went wrong: a computer that was added for its terminal.
    private var givesTerminalOnly: Bool { openTerminal != nil && error.code == SshCode.noFiles }

    private var symbol: String {
        switch error.kind() {
        case _ where error.code == BackupCode.notPicked: "folder.badge.questionmark"
        case .unreachable: "wifi.exclamationmark"
        case .auth: "person.crop.circle.badge.exclamationmark"
        case .permission: "hand.raised"
        case .notFound: "questionmark.folder"
        default: "exclamationmark.triangle"
        }
    }
}

/// A line across the top of a list that says why it is not fresh: the
/// reason an offline folder is shown from the cache (SPEC §16.4).
struct ListBanner: View {
    let symbol: String
    let text: LocalizedStringResource
    var detail: LocalizedStringResource?
    var actionTitle: LocalizedStringResource?
    var action: (() -> Void)?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(text)
                    .font(.subheadline.weight(.medium))
                if let detail {
                    Text(detail)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 8)
            if let actionTitle, let action {
                Button(action: action) { Text(actionTitle) }
                    .font(.subheadline.weight(.medium))
                    .buttonStyle(.borderless)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.thinMaterial, in: .rect(cornerRadius: 14, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

extension FerryError {
    /// Why a folder is being shown from the cache, as a banner says it
    /// (SPEC §16.4, "Offline": no network, Tailscale off, server not
    /// answering).
    var offlineReason: LocalizedStringResource {
        switch kind() {
        case _ where SshCode.isOtherWay(code):
            "This computer no longer gives its files as before. Showing what was here last time."
        case .unreachable: "The server is not answering. Showing what was here last time."
        case .auth where SshCode.isHostKey(code):
            "The computer shows another fingerprint. Showing what was here last time."
        case .auth: "The sign-in was not accepted. Showing what was here last time."
        case .locked: "This is locked. Showing what was here last time."
        default: "This could not be refreshed. Showing what was here last time."
        }
    }
}

extension View {
    /// The sheet that shows both fingerprints of a computer over SSH, over
    /// the screen that met the other one.
    func comparesFingerprints(
        _ shown: Binding<Bool>, connectionId: Int64?, done: @escaping () -> Void
    ) -> some View {
        modifier(FingerprintSheet(shown: shown, connectionId: connectionId, done: done))
    }
}

private struct FingerprintSheet: ViewModifier {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Binding var shown: Bool
    let connectionId: Int64?
    let done: () -> Void

    func body(content: Content) -> some View {
        content.sheet(isPresented: $shown) {
            if let connectionId, let setup {
                ConnectionEditSheet(connectionId: connectionId, checksComputer: true, onSaved: done)
                    .environment(setup)
            }
        }
    }
}
