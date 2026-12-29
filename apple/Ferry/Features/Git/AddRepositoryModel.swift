import FerryCore
import Observation
import SwiftUI

/// Adding a repository (SPEC §11.1): the list on GitHub, or an address with
/// a user name and token, and the clone itself.
@MainActor
@Observable
final class AddRepositoryModel {
    /// A clone under way.
    struct Cloning: Equatable {
        var name: String
        var progress: GitCloneProgress?
        var stopping = false
    }

    private let core: any CoreClient

    // The list on GitHub.
    var query = ""
    private(set) var repositories: [GitHubRepository] = []
    private(set) var next: UInt32?
    private(set) var listed = false
    private(set) var listProblem: Problem?
    private var listing = 0

    // An address.
    var address = ""
    var user = ""
    var token = ""

    // Options.
    /// The location to clone into; `nil` is Ferry's own folder.
    var locationId: Int64?
    var shallow = false

    private(set) var cloning: Cloning?
    var problem: Problem?
    /// A server's own certificate, for the person to look at.
    var certificate: PresentedCertificate?
    /// What to clone once the certificate is accepted, with it filled in.
    /// The sheet empties `certificate` as it closes, before it answers.
    private var waiting: GitCloneRequest?
    private var run: (any GitCloneRun)?
    private(set) var cloned: GitRepository?

    init(core: any CoreClient) { self.core = core }

    /// Whether something would be lost if the sheet were swiped away.
    var hasTyped: Bool { cloning != nil || !(address + user + token).isEmpty }

    // MARK: The list on GitHub

    func list() async {
        listing += 1
        let ticket = listing
        do {
            let page = try await core.gitHubRepositories(
                query: query.trimmingCharacters(in: .whitespacesAndNewlines), page: 0)
            guard ticket == listing else { return }
            repositories = page.repositories
            next = page.next
            listProblem = nil
        } catch {
            guard ticket == listing else { return }
            let error = FerryError.from(error)
            guard error.kind() != .cancelled else { return }
            repositories = []
            next = nil
            listProblem = Problem(error)
        }
        listed = true
    }

    func more(after repository: GitHubRepository) async {
        guard let next, repositories.last == repository else { return }
        self.next = nil
        let ticket = listing
        guard
            let page = try? await core.gitHubRepositories(
                query: query.trimmingCharacters(in: .whitespacesAndNewlines), page: next),
            ticket == listing
        else { return }
        let known = Set(repositories.map(\.id))
        repositories += page.repositories.filter { !known.contains($0.id) }
        self.next = page.next
    }

    // MARK: An address

    var normalized: String? { GitAddress.normalized(address) }

    /// What is wrong with the address, once there is enough of one to say.
    var addressNote: LocalizedStringResource? {
        if GitAddress.isSSH(address) { return "Ferry uses the address that starts with https." }
        if address.contains("://"), normalized == nil, address.count > 10 {
            return "Use an address that starts with https, with no user name in it."
        }
        return nil
    }

    // MARK: Cloning

    func clone(_ repository: GitHubRepository) async {
        await clone(
            GitCloneRequest(
                address: repository.address, name: repository.name, parent: parent, shallow: shallow,
                credentials: .gitHub, certificate: nil))
    }

    func cloneAddress(signedIn: Bool) async {
        guard let normalized else { return }
        let credentials: GitCredentials =
            if let token = token.nilWhenBlank {
                .token(user: user.nilWhenBlank ?? "", token: token)
            } else if signedIn, GitAddress.isGitHub(normalized) {
                .gitHub
            } else {
                .none
            }
        await clone(
            GitCloneRequest(
                address: normalized, name: GitAddress.folderName(normalized), parent: parent, shallow: shallow,
                credentials: credentials, certificate: nil))
    }

    private var parent: ItemPlace? { locationId.map { ItemPlace(locationId: $0, path: "") } }

    func clone(_ request: GitCloneRequest) async {
        guard cloning == nil else { return }
        problem = nil
        cloning = Cloning(name: request.name)
        defer {
            cloning = nil
            run = nil
        }
        do {
            let run = try await core.gitClone(request)
            self.run = run
            // Canceled while the clone was being set up.
            if cloning?.stopping == true { run.cancel() }
            let follow = Task { [weak self] in
                for await progress in run.progress() { self?.cloning?.progress = progress }
            }
            defer { follow.cancel() }
            let made = try await run.wait()
            // Emptied before the form goes: the system offers to save what
            // is in a password field that leaves the screen.
            token = ""
            cloned = made
        } catch {
            let error = FerryError.from(error)
            guard error.kind() != .cancelled else { return }
            if error.isUntrustedCertificate, request.certificate == nil,
                let host = URL(string: request.address)?.host(),
                let fetched = try? await core.fetchCertificate(url: request.address)
            {
                waiting = request
                waiting?.certificate = fetched.fingerprint
                certificate = PresentedCertificate(host: host, fetched: fetched)
                return
            }
            problem = Problem(error)
        }
    }

    func cancel() {
        cloning?.stopping = true
        run?.cancel()
    }

    /// The person looked at the certificate.
    func answer(accept: Bool) async {
        guard let request = waiting else { return }
        certificate = nil
        waiting = nil
        guard accept else {
            problem = Problem(
                "The server's certificate was not accepted.",
                advice: "Nothing was sent to it. Compare the fingerprint with the one the server shows, then try again."
            )
            return
        }
        await clone(request)
    }
}
