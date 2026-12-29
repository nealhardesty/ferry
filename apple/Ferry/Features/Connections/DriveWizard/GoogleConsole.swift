import Foundation

/// Google's console pages the wizard opens (SPEC §8.5), in one table,
/// because they drift: Google renames its screens and moves its pages.
///
/// Each address is one that a page of Google's own documentation linked
/// to on the date below. None was opened signed in when this was written:
/// what the page shows once it loads is described from Google's help pages
/// and has not been seen (docs/handoff/ios-simpler.md). When Google moves
/// one, this table and `docs/guides/google-client-id.md` are the two
/// places to change.
enum GoogleConsole {
    /// When the addresses were last read from Google's documentation. They
    /// are spelt as that documentation spells them, host included: it
    /// uses `console.developers.google.com` for some and
    /// `console.cloud.google.com` for others.
    static let checked = "2026-12-27"

    enum Page: String, CaseIterable, Sendable {
        /// "Personal mode": the project's set-up and the client, made on
        /// one page, for the one Google account that owns them.
        case personal
        case newProject
        case enableDrive
        /// The consent screen's first visit ("Get started").
        case branding
        /// Data Access: the scopes.
        case scopes
        /// Audience: test users, and Publish app.
        case audience
        case newClient
        /// The list of clients, to find one made earlier.
        case clients

        var address: String {
            switch self {
            // support.google.com/cloud/answer/15549257 and /15544987
            case .personal: "https://console.cloud.google.com/auth/overview/personal"
            // developers.google.com/workspace/guides/create-project
            case .newProject: "https://console.cloud.google.com/projectcreate"
            // developers.google.com/workspace/drive/api/quickstart
            case .enableDrive: "https://console.cloud.google.com/flows/enableapi?apiid=drive.googleapis.com"
            // developers.google.com/workspace/guides/configure-oauth-consent
            case .branding: "https://console.developers.google.com/auth/branding"
            case .scopes: "https://console.developers.google.com/auth/scopes"
            case .audience: "https://console.developers.google.com/auth/audience"
            // codelabs.developers.google.com/codelabs/sign-in-with-google-ios
            case .newClient: "https://console.cloud.google.com/auth/clients/create"
            // developers.google.com/workspace/guides/create-credentials
            case .clients: "https://console.developers.google.com/auth/clients"
            }
        }

        var url: URL {
            // Every address above is a constant that parses.
            URL(string: address) ?? URL(filePath: "/")
        }
    }

    /// What the user pastes into Google's forms and does not type.
    static let bundleID = "com.roadwaffle.ferry"
    static let appName = "Ferry"
    static let scope = "https://www.googleapis.com/auth/drive"
}

/// Whose Drive the client is for, which decides how much there is to do.
enum DriveWizardRoute: String, CaseIterable, Sendable {
    /// One Google account, the one that makes the client: Google's
    /// Personal mode. Nothing to publish and nothing that expires.
    case justMe
    /// More than one account, or Personal mode is not offered: a project
    /// with a consent screen that is published.
    case several
}

/// Something to paste into one of Google's fields.
struct DriveWizardCopy: Identifiable, Hashable, Sendable {
    let label: LocalizedStringResource
    let value: String
    var id: String { value }

    static func == (one: DriveWizardCopy, other: DriveWizardCopy) -> Bool { one.value == other.value }
    func hash(into hasher: inout Hasher) { hasher.combine(value) }
}

/// One numbered step of the wizard: what to do on one page of Google's.
struct DriveWizardStep: Identifiable, Sendable {
    enum Kind: String, Sendable {
        case personalClient
        case project
        case driveAPI
        case consent
        case scope
        case publish
        case client
    }

    let kind: Kind
    var id: String { kind.rawValue }
    let title: LocalizedStringResource
    /// What to choose there, a line each.
    let lines: [LocalizedStringResource]
    /// Something that must not be missed, said where it matters.
    var caution: LocalizedStringResource?
    var copies: [DriveWizardCopy] = []
    let page: GoogleConsole.Page

    /// The steps on Google's side, in order. Handing the ID to Ferry and
    /// signing in follow them and are the screen's own.
    static func steps(for route: DriveWizardRoute) -> [DriveWizardStep] {
        let bundle = DriveWizardCopy(label: "Bundle ID", value: GoogleConsole.bundleID)
        let name = DriveWizardCopy(label: "Name", value: GoogleConsole.appName)
        let driveAPI = DriveWizardStep(
            kind: .driveAPI, title: "Switch on the Drive API",
            lines: [
                "Check that the project named at the top of Google's page is the one you are using for Ferry.",
                "Press Next, then Enable.",
            ],
            page: .enableDrive)
        switch route {
        case .justMe:
            return [
                DriveWizardStep(
                    kind: .personalClient, title: "Make the client",
                    lines: [
                        "Sign in with the Google account whose Drive you want in Ferry.",
                        "Choose a project, or let Google make one.",
                        "Application type: iOS.",
                        "Bundle ID: paste the one below. Leave App Store ID and Team ID empty.",
                        "Accept the terms and press Continue. Google then shows the client ID: copy it, or download the file it offers.",
                    ],
                    caution:
                        "Only the account that makes this client can sign in with it, and Google does not let that be changed later. For a second account's Drive, choose “More than one account” above.",
                    copies: [bundle], page: .personal),
                driveAPI,
            ]
        case .several:
            return [
                DriveWizardStep(
                    kind: .project, title: "Make a project",
                    lines: [
                        "Sign in with a Google account of yours. Any name will do for the project.",
                        "Press Create, and wait for Google to say it is made.",
                    ],
                    copies: [name], page: .newProject),
                driveAPI,
                DriveWizardStep(
                    kind: .consent, title: "Set up the sign-in screen",
                    lines: [
                        "Press Get started.",
                        "App name: anything. User support email: yours.",
                        "Audience: External.",
                        "Contact information: your address again.",
                        "Agree to Google's policy, then Continue and Create.",
                    ],
                    copies: [name], page: .branding),
                DriveWizardStep(
                    kind: .scope, title: "Name the permission",
                    lines: [
                        "Press Add or remove scopes.",
                        "Paste the address below under “Manually add scopes”, press Add to table, then Update, then Save.",
                        "Google lists it as restricted. That is expected: it is what reading and writing your own Drive is called.",
                    ],
                    copies: [DriveWizardCopy(label: "Scope", value: GoogleConsole.scope)], page: .scopes),
                DriveWizardStep(
                    kind: .publish, title: "Publish it",
                    lines: [
                        "Under Publishing status, press Publish app, then Confirm. The status becomes “In production”.",
                        "Google says the app needs verification. You do not need to submit it: leave it unverified.",
                        "If Google refuses to publish, its Branding page wants a home page and a privacy policy address first. Any page of yours will do.",
                    ],
                    caution:
                        "Do not skip this. Left in “Testing”, Google ends the sign-in after 7 days, every time, and Ferry has to ask you to sign in again each week. Published, it does not expire.",
                    page: .audience),
                DriveWizardStep(
                    kind: .client, title: "Make the client",
                    lines: [
                        "Application type: iOS. Any name.",
                        "Bundle ID: paste the one below. Leave App Store ID and Team ID empty.",
                        "Press Create. Google then shows the client ID: copy it, or press Download plist.",
                    ],
                    copies: [bundle], page: .newClient),
            ]
        }
    }
}
