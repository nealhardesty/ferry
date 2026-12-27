import FerryCore
import Foundation
import Observation

/// A client ID that arrived from outside the wizard: a
/// `ferry://google-client` link, a file opened in Ferry, something shared
/// to Ferry. It waits here until the wizard is on screen and takes it.
///
/// Arriving changes nothing (SPEC §21.3, "a link only navigates"): the
/// wizard shows the ID, masked, and signs in only when the person says so.
@MainActor
@Observable
final class DriveClientInbox {
    static let shared = DriveClientInbox()

    var pending: GoogleClientID?
}

/// The Set Up Google Drive wizard (SPEC §8.5, D-10): the steps on Google's
/// side, ticked as the person comes back from each; the client ID, taken
/// by whichever route it arrives; then the sign-in and a test listing, so
/// that it ends at "Drive connected" or at what exactly is wrong.
///
/// Nothing here can make the client for the person: Google offers no
/// call that creates one, and refuses to show its sign-in inside an app's
/// own web view. The wizard's work is to make each step one tap and
/// nothing typed.
@MainActor
@Observable
final class DriveWizardModel {
    let signIn: DriveSignInModel
    private let defaults: SetupDefaults

    private(set) var route: DriveWizardRoute
    private(set) var steps: [DriveWizardStep]
    /// The steps ticked, by kind.
    private(set) var done: Set<DriveWizardStep.Kind>
    /// The step that is open. `nil`: none; the hand-over is next.
    private(set) var current: DriveWizardStep.Kind?
    /// The step whose page was opened and has not been come back from.
    private(set) var away: DriveWizardStep.Kind?
    /// What the last attempt to take an ID from somewhere came to.
    private(set) var intake: Intake?

    enum Intake: Equatable, Sendable {
        /// Taken, and from where.
        case taken(Source)
        /// Looked, and no client ID was there.
        case nothing(Source)
    }

    enum Source: String, Sendable {
        case pasted, file, scanned, link, typed
    }

    init(session: SetupSession) {
        signIn = DriveSignInModel(session: session)
        defaults = session.services.defaults
        let route = defaults.driveWizardRoute.flatMap(DriveWizardRoute.init(rawValue:)) ?? .justMe
        let steps = DriveWizardStep.steps(for: route)
        let done = Set(defaults.driveWizardDone.compactMap(DriveWizardStep.Kind.init(rawValue:)))
        self.route = route
        self.steps = steps
        self.done = done
        // Someone who comes with an ID already has nothing to do at Google.
        current = steps.first { !done.contains($0.kind) }?.kind
        if signIn.recognised != nil { current = nil }
    }

    // MARK: The client ID

    /// The ID Ferry holds for the sign-in, when the text is one.
    var clientID: GoogleClientID? { signIn.recognised }

    /// Every step at Google ticked, or an ID in hand: the hand-over is
    /// what is left.
    var readyForID: Bool { clientID != nil || steps.allSatisfy { done.contains($0.kind) } }

    /// How many steps there are in all: Google's, the hand-over, the test.
    var stepCount: Int { steps.count + 2 }

    func number(of kind: DriveWizardStep.Kind) -> Int {
        (steps.firstIndex { $0.kind == kind } ?? 0) + 1
    }

    // MARK: Which way

    func choose(_ route: DriveWizardRoute) {
        guard route != self.route else { return }
        self.route = route
        steps = DriveWizardStep.steps(for: route)
        // A step both ways share, the Drive API, stays ticked.
        done = done.filter { kind in steps.contains { $0.kind == kind } }
        current = steps.first { !done.contains($0.kind) }?.kind
        keep()
    }

    // MARK: Steps

    func open(_ kind: DriveWizardStep.Kind) {
        current = current == kind ? nil : kind
    }

    /// The step's page is about to be opened in the browser.
    func leaving(for kind: DriveWizardStep.Kind) {
        away = kind
        current = kind
    }

    /// Ferry is in front again. A step whose page was opened is ticked,
    /// and the next one opens: the person need not say "done". A tick can
    /// be taken back (`setDone`).
    func cameBack() {
        guard let kind = away else { return }
        away = nil
        setDone(kind, true)
    }

    func setDone(_ kind: DriveWizardStep.Kind, _ ticked: Bool) {
        if ticked {
            done.insert(kind)
            if current == kind { current = steps.first { !done.contains($0.kind) }?.kind }
        } else {
            done.remove(kind)
            current = kind
        }
        keep()
    }

    /// Goes back to the step a fault points at.
    func revisit(_ kind: DriveWizardStep.Kind) {
        // The same thing has another name on the other way through.
        let wanted = steps.contains { $0.kind == kind } ? kind : (kind == .client ? .personalClient : nil)
        guard let wanted else { return }
        done.remove(wanted)
        current = wanted
        keep()
    }

    private func keep() {
        defaults.driveWizardRoute = route.rawValue
        defaults.driveWizardDone = done.map(\.rawValue).sorted()
    }

    // MARK: Taking the ID

    /// From the system's paste button, or anything that hands over text.
    @discardableResult
    func take(text: String, from source: Source = .pasted) -> Bool {
        take(GoogleClientID(in: text), from: source)
    }

    /// From a file: the property list Google offers, or any small text.
    @discardableResult
    func take(file data: Data) -> Bool {
        take(GoogleClientID(file: data), from: .file)
    }

    /// From a file by its address: one the file picker gave, which must be
    /// asked for before it can be read.
    @discardableResult
    func take(fileAt url: URL) -> Bool {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else {
            intake = .nothing(.file)
            return false
        }
        return take(file: data)
    }

    /// From a QR code.
    @discardableResult
    func take(scanned text: String) -> Bool {
        take(GoogleClientID(scanned: text), from: .scanned)
    }

    /// From a link or a file that arrived while the wizard was elsewhere.
    func takePending(from inbox: DriveClientInbox = .shared) {
        guard let found = inbox.pending else { return }
        inbox.pending = nil
        take(found, from: .link)
    }

    @discardableResult
    private func take(_ found: GoogleClientID?, from source: Source) -> Bool {
        guard let found else {
            intake = .nothing(source)
            return false
        }
        signIn.clientID = found.value
        signIn.keepClientID()
        intake = .taken(source)
        // With the ID in hand, Google's steps are behind the person.
        current = nil
        return true
    }

    /// Forgets the ID, to give another.
    func forgetClientID() {
        signIn.forgetClientID()
        intake = nil
    }

    // MARK: The end

    /// Drive is a location and its listing came back: the wizard is over,
    /// and its ticks are not kept for the next time.
    func finished() {
        defaults.driveWizardRoute = nil
        defaults.driveWizardDone = []
    }
}
