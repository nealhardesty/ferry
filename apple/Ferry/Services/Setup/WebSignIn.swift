import AuthenticationServices
import UIKit

/// Opens a sign-in page in the system's own browser sheet and waits for it
/// to come back on a custom scheme (SPEC §8.5).
///
/// The scheme is given at run time, so nothing about the user's Google
/// client is in the app's Info.plist or the repository (D-10, SPEC §25).
protocol WebSignIn: Sendable {
    /// The address the browser was sent back to. Throws
    /// `WebSignInError.cancelled` when the user closed the sheet.
    @MainActor func authenticate(url: URL, callbackScheme: String) async throws -> URL
}

enum WebSignInError: Error, Sendable, Equatable {
    case cancelled
    case failed(String)
}

/// The real one: `ASWebAuthenticationSession`. The sheet shares Safari's
/// cookies, so a Google account already signed in there is offered.
struct SystemWebSignIn: WebSignIn {
    @MainActor
    func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else {
            throw WebSignInError.failed("there is no window to show the sign-in sheet in")
        }
        let anchor = Anchor(window: scene.keyWindow ?? scene.windows.first ?? ASPresentationAnchor(windowScene: scene))
        // The session must be kept alive until it answers.
        let box = SessionBox()
        return try await withCheckedThrowingContinuation { continuation in
            let session = ASWebAuthenticationSession(url: url, callback: .customScheme(callbackScheme)) {
                callback, error in
                if let callback {
                    continuation.resume(returning: callback)
                } else if let error = error as? ASWebAuthenticationSessionError, error.code == .canceledLogin {
                    continuation.resume(throwing: WebSignInError.cancelled)
                } else {
                    continuation.resume(throwing: WebSignInError.failed(error?.localizedDescription ?? ""))
                }
                Task { @MainActor in box.session = nil }
            }
            session.presentationContextProvider = anchor
            box.session = session
            box.anchor = anchor
            if !session.start() {
                box.session = nil
                continuation.resume(throwing: WebSignInError.failed("the sign-in sheet could not be shown"))
            }
        }
    }

    @MainActor
    private final class SessionBox {
        var session: ASWebAuthenticationSession?
        var anchor: Anchor?
    }

    private final class Anchor: NSObject, ASWebAuthenticationPresentationContextProviding {
        private let window: ASPresentationAnchor

        @MainActor
        init(window: ASPresentationAnchor) {
            self.window = window
        }

        @MainActor
        func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor { window }
    }
}

#if DEBUG
    /// A stand-in for previews and tests: comes straight back as the browser
    /// would, with a code, a refusal, or the sheet closed.
    struct PreviewWebSignIn: WebSignIn {
        enum Outcome: Sendable {
            case approved
            case declined
            case closed
            /// Signed in, with the Drive box left unticked.
            case unticked
        }

        var outcome: Outcome = .approved

        @MainActor
        func authenticate(url: URL, callbackScheme: String) async throws -> URL {
            let query: String
            switch outcome {
            case .approved: query = "code=preview-code&state=preview"
            case .declined: query = "error=access_denied"
            case .closed: throw WebSignInError.cancelled
            case .unticked: query = "code=preview-code&state=preview&\(PreviewSetup.untickedRedirect)"
            }
            guard let back = URL(string: "\(callbackScheme):/oauth2redirect?\(query)") else {
                throw WebSignInError.failed("not an address")
            }
            return back
        }
    }
#endif
