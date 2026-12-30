import FerryCore
import Foundation

/// What went wrong with a Google sign-in, told apart as far as Google
/// tells it apart (SPEC §8.5).
///
/// Google answers in two ways, and only one of them reaches Ferry:
///
/// - **To Ferry**: an `error=` on the address the browser comes back to, a
///   refusal when the code is exchanged, and Drive's own answer to the
///   first listing. Each carries one of Google's error names, which the
///   core passes on inside the error's message; they are found here by
///   name. (The core has no code of its own for each yet; asked for in
///   docs/handoff/ios-simpler.md.)
/// - **To the person only**: a page in the browser sheet that says
///   "Access blocked". Ferry never sees it: the sheet is closed and that
///   is all Ferry is told. `DriveBrowserRefusal` lists what those pages
///   say, so the wizard can ask which one it was.
enum DriveSignInFault: Equatable, Sendable {
    /// Google does not know the client: mistyped, cut short, or deleted.
    case unknownClient
    /// A client that exists and is not an iOS one for Ferry's bundle ID.
    case wrongClientType
    /// Personal mode, and another account than its owner signed in.
    case notTheOwner
    /// The consent screen is limited to an organisation.
    case organisationOnly
    /// A Workspace administrator does not allow the permission.
    case adminPolicy
    /// The sign-in was given and has since been withdrawn or has expired.
    case expired
    /// The project has not switched on the Drive API.
    case driveAPIOff
    /// Drive was left unticked on Google's page.
    case driveNotGranted

    /// Google's own names for each, as they appear in what it sends.
    private static let names: [(DriveSignInFault, [String])] = [
        (.driveAPIOff, ["accessnotconfigured", "service_disabled", "has not been used in project"]),
        (.notTheOwner, ["client_user_mismatch"]),
        (.organisationOnly, ["org_internal"]),
        (.adminPolicy, ["admin_policy_enforced"]),
        (.unknownClient, ["invalid_client", "deleted_client"]),
        (.wrongClientType, ["redirect_uri_mismatch", "unauthorized_client", "invalid_request"]),
        (.expired, ["invalid_grant"]),
        (
            .driveNotGranted,
            [
                // The core's own words, for which it has no code: Google
                // says yes to the sign-in and leaves Drive out of it.
                "access to google drive was not granted",
                "insufficientpermissions", "access_token_scope_insufficient", "insufficient_scope",
            ]
        ),
    ]

    /// The fault an error names, if it names one.
    init?(_ error: FerryError) {
        let detail = error.detail()
        let said = ((detail.message ?? "") + " " + detail.code).lowercased()
        guard let found = Self.names.first(where: { $0.1.contains { said.contains($0) } })?.0 else { return nil }
        self = found
    }

    /// Which of the wizard's steps to go back to.
    var step: DriveWizardStep.Kind? {
        switch self {
        case .driveAPIOff: .driveAPI
        case .wrongClientType, .unknownClient: .client
        case .expired: .publish
        case .notTheOwner, .organisationOnly, .adminPolicy, .driveNotGranted: nil
        }
    }

    /// The fault in words, with the error it was read from under Details.
    func problem(error: FerryError? = nil) -> Problem {
        var problem = words
        problem.error = error
        return problem
    }

    private var words: Problem {
        switch self {
        case .unknownClient:
            Problem(
                "Google does not know this client ID.",
                advice:
                    "Copy it again from Google's page, whole. If the client was made long ago, look whether it is still listed: Google deletes a client that has gone unused for six months."
            )
        case .wrongClientType:
            Problem(
                "This client is not an iOS client for Ferry.",
                advice:
                    "The client must be of type iOS, with the bundle ID com.roadwaffle.ferry. A Web or Desktop client is refused. Make another client of the right type and give Ferry its ID."
            )
        case .notTheOwner:
            Problem(
                "This client only works for the Google account that made it.",
                advice:
                    "Sign in with that account. For another account's Drive, follow the “More than one account” steps with a new project."
            )
        case .organisationOnly:
            Problem(
                "This client only lets in accounts of one organization.",
                advice:
                    "Its audience is set to Internal. Sign in with an account of that organization, or set the audience to External in a new project."
            )
        case .adminPolicy:
            Problem(
                "Your organization's administrator does not allow this.",
                advice:
                    "A Google Workspace administrator has to allow the app to reach Drive. A personal Google account has no such limit."
            )
        case .expired:
            Problem(
                "Google no longer accepts this sign-in.",
                advice:
                    "Sign in again. If this happens every week, the sign-in screen is still in “Testing”: publish it, and it stops."
            )
        case .driveAPIOff:
            Problem(
                "You are signed in, but the Drive API is not switched on for your project.",
                advice:
                    "Open the step “Switch on the Drive API”, enable it for the project this client is in, wait a minute, then test again."
            )
        case .driveNotGranted:
            Problem(
                "Ferry was not given access to Drive.",
                advice:
                    "Google's page has a tick box beside the Drive permission. Sign in again and tick it."
            )
        }
    }
}

/// What Google's own pages say when they refuse a sign-in before Ferry
/// hears anything, and what each means. Shown when the browser sheet was
/// closed with no answer, so that the person can match what they saw.
struct DriveBrowserRefusal: Identifiable, Sendable {
    let id: String
    /// What the page says, in Google's words as far as they are known.
    let says: LocalizedStringResource
    let means: LocalizedStringResource
    var step: DriveWizardStep.Kind?

    static let all: [DriveBrowserRefusal] = [
        DriveBrowserRefusal(
            id: "testing",
            says: "“Access blocked: … has not completed the Google verification process”",
            means:
                "The sign-in screen is still in “Testing” and this account is not one of its test users. Publish it, or add the account under Test users.",
            step: .publish),
        DriveBrowserRefusal(
            id: "type",
            says: "“Error 400: redirect_uri_mismatch” or “invalid_request”",
            means:
                "The client is not of type iOS, or its bundle ID is not com.roadwaffle.ferry. Make a new client with both right.",
            step: .client),
        DriveBrowserRefusal(
            id: "unknown",
            says: "“Error 401: invalid_client” or “deleted_client”",
            means: "Google does not know this client ID. Copy it again, whole, from the list of clients.",
            step: .client),
        DriveBrowserRefusal(
            id: "owner",
            says: "“client_user_mismatch”",
            means:
                "The client was made in Personal mode by another Google account. Sign in with the account that made it."
        ),
        DriveBrowserRefusal(
            id: "unverified",
            says: "“Google hasn’t verified this app”",
            means:
                "Not a refusal. The app it speaks of is the client you just made. Choose Advanced, then continue to it."
        ),
    ]
}
