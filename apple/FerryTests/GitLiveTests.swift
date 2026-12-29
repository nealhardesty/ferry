import FerryCore
import Foundation
import Testing

@testable import Ferry

/// The git test server of `make git-stores-up`: Gitea in a container, over
/// HTTPS with a certificate it made for itself. The user name and password
/// are the published test ones of `scripts/git/up.sh`; they open nothing
/// but that container.
final class GitTestServer: NSObject, URLSessionDelegate, Sendable {
    static let address = "https://127.0.0.1:19443"
    static let user = "ferry"
    static let secret = "ferry-test-secret"
    static let isUp = SetupStores.listening(on: 19443)

    /// Trusts this one server's own certificate.
    func urlSession(
        _ session: URLSession, didReceive challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        guard challenge.protectionSpace.host == "127.0.0.1", let trust = challenge.protectionSpace.serverTrust else {
            return (.performDefaultHandling, nil)
        }
        return (.useCredential, URLCredential(trust: trust))
    }

    @discardableResult
    func call(_ method: String, _ path: String, _ body: [String: String] = [:]) async throws -> Any? {
        let url = try #require(URL(string: "\(Self.address)/api/v1/\(path)"))
        var request = URLRequest(url: url)
        request.httpMethod = method
        let login = Data("\(Self.user):\(Self.secret)".utf8).base64EncodedString()
        request.setValue("Basic \(login)", forHTTPHeaderField: "Authorization")
        if !body.isEmpty {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try JSONEncoder().encode(body)
        }
        let session = URLSession(configuration: .ephemeral, delegate: self, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        let (data, response) = try await session.data(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        #expect((200..<300).contains(status), "\(method) \(path): \(status)")
        return try? JSONSerialization.jsonObject(with: data)
    }

    /// A repository with a README and nothing else, on `main`.
    func make(_ name: String) async throws {
        let url = try #require(URL(string: "\(Self.address)/api/v1/user/repos"))
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        let login = Data("\(Self.user):\(Self.secret)".utf8).base64EncodedString()
        request.setValue("Basic \(login)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = Data(
            #"{"name":"\#(name)","private":true,"auto_init":true,"default_branch":"main"}"#.utf8)
        let session = URLSession(configuration: .ephemeral, delegate: self, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        let (_, response) = try await session.data(for: request)
        #expect((response as? HTTPURLResponse)?.statusCode == 201)
    }

    func read(_ name: String, _ path: String, branch: String = "main") async throws -> String? {
        let answer = try await call("GET", "repos/\(Self.user)/\(name)/contents/\(path)?ref=\(branch)")
        guard let content = (answer as? [String: Any])?["content"] as? String,
            let data = Data(base64Encoded: content, options: .ignoreUnknownCharacters)
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Somebody else's commit.
    func write(_ name: String, _ path: String, _ text: String) async throws {
        let place = "repos/\(Self.user)/\(name)/contents/\(path)"
        let there = try await call("GET", place) as? [String: Any]
        let sha = try #require(there?["sha"] as? String)
        try await call(
            "PUT", place,
            [
                "content": Data(text.utf8).base64EncodedString(), "sha": sha, "message": "Somebody else",
                "branch": "main",
            ])
    }
}

/// The git screens' models over the real core and a real server: what
/// proves that `LiveCore+Git` means what the core means. Skipped, loudly,
/// when the container is not running.
@Suite("Git against the real core and a local server", .serialized)
@MainActor
struct GitLiveTests {
    @Test(
        "Clone past a certificate, change, stage, commit, sync, branch, and the way out of a conflict",
        .enabled(if: GitTestServer.isUp, "the git test server is not running: make git-stores-up"),
        .timeLimit(.minutes(3)))
    func wholeDay() async throws {
        let server = GitTestServer()
        let name = "app-\(UUID().uuidString.prefix(8).lowercased())"
        try await server.make(name)
        let core = LiveCore()
        try await core.start()
        let git = GitSession(core: core)
        do {
            try await use(server, name, git)
        } catch {
            await clean(server, name, git)
            throw error
        }
        await clean(server, name, git)
    }

    private func use(_ server: GitTestServer, _ name: String, _ git: GitSession) async throws {
        let core = git.core
        // The certificate is shown before anything is sent, then accepted.
        let form = AddRepositoryModel(core: core)
        form.address = "\(GitTestServer.address)/\(GitTestServer.user)/\(name).git"
        form.user = GitTestServer.user
        form.token = GitTestServer.secret
        await form.cloneAddress(signedIn: false)
        let shown = try #require(form.certificate, "\(String(describing: form.problem))")
        #expect(shown.fingerprint.count == 64)
        #expect(form.cloned == nil)
        // As the sheet does: it closes, then answers.
        form.certificate = nil
        await form.answer(accept: true)
        let cloned = try #require(form.cloned, "\(String(describing: form.problem))")
        #expect(cloned.branch == "main" && cloned.name == name)
        let id = cloned.id
        await git.reload()
        #expect(git.repository(id) != nil)
        await git.look(at: ItemPlace(locationId: cloned.locationId, path: ""))
        #expect(git.known(ItemPlace(locationId: cloned.locationId, path: ""))?.repositoryId == id)

        try await core.gitUpdate(
            id: id,
            GitRepositorySettings(
                autoSync: .off, authorName: "Sam Example", authorEmail: "sam@example.invalid", commitMessage: nil))
        #expect(try await core.gitIdentity(id: id).name == "Sam Example")

        let location = try #require(try await core.locations().first { $0.id == cloned.locationId })
        let folder = URL(filePath: location.path)
        let readme = folder.appending(path: "README.md")

        // Clean, then one changed and one new.
        #expect(try await core.gitStatus(id: id).isClean)
        try "ours\n".write(to: readme, atomically: true, encoding: .utf8)
        try "new\n".write(to: folder.appending(path: "Notes.md"), atomically: true, encoding: .utf8)
        var status = try await core.gitStatus(id: id)
        #expect(status.unstaged.first { $0.path == "README.md" }?.kind == .modified)
        #expect(status.unstaged.first { $0.path == "Notes.md" }?.kind == .added)
        guard case .lines(let hunks) = try await core.gitDiff(id: id, path: "README.md", in: .unstaged).content else {
            throw LiveProblem("README.md has no readable difference")
        }
        #expect(hunks.flatMap(\.lines).contains { $0.kind == .added && $0.text.contains("ours") })

        // Only what is staged is committed.
        try await core.gitStage(id: id, paths: ["README.md"])
        status = try await core.gitStatus(id: id)
        #expect(status.staged.map(\.path) == ["README.md"])
        let commit = try await core.gitCommit(id: id, message: "Say ours")
        #expect(commit.summary == "Say ours" && commit.author == "Sam Example")
        #expect(try await core.gitStatus(id: id).unstaged.map(\.path) == ["Notes.md"])
        #expect(try await core.gitCommitFiles(id: id, commit: commit.id).map(\.path) == ["README.md"])

        // Discarded, and put back.
        try await core.gitDiscard(id: id, paths: ["Notes.md"])
        #expect(!FileManager.default.fileExists(atPath: folder.appending(path: "Notes.md").path))
        let kept = try #require(try await core.gitDiscarded(id: id).first)
        try await core.gitRestore(id: id, discarded: kept.id)
        #expect(FileManager.default.fileExists(atPath: folder.appending(path: "Notes.md").path))

        // Sync commits the rest and pushes both.
        guard case .done(_, _, let pushed) = try await core.gitSync(id: id) else {
            throw LiveProblem("Sync did not finish")
        }
        #expect(pushed == 2)
        #expect(try await server.read(name, "README.md") == "ours\n")
        #expect(try await server.read(name, "Notes.md") == "new\n")
        let history = try await core.gitHistory(id: id, after: nil, limit: 20)
        #expect(history.commits.count == 3 && history.commits.allSatisfy(\.pushed))

        // Both sides change one line: nothing is pushed, nothing is lost.
        try await server.write(name, "README.md", "theirs\n")
        try "ours again\n".write(to: readme, atomically: true, encoding: .utf8)
        guard case .conflict(let conflict) = try await core.gitSync(id: id) else {
            throw LiveProblem("a conflict was not seen")
        }
        #expect(conflict.files == ["README.md"])
        #expect(try await server.read(name, "README.md") == "theirs\n")
        #expect(try String(contentsOf: readme, encoding: .utf8) == "ours again\n")
        await git.reload()
        #expect(git.repository(id)?.needsAttention == true)

        // The way out: a branch of its own.
        try await core.gitPushToNewBranch(id: id, name: "ours")
        #expect(try await server.read(name, "README.md", branch: "ours") == "ours again\n")
        await git.reload()
        #expect(git.repository(id)?.branch == "ours")
        #expect(git.repository(id)?.needsAttention == false)

        // Back to main, which takes the other commit.
        try await core.gitSwitchBranch(id: id, name: "main")
        guard case .done = try await core.gitSync(id: id) else { throw LiveProblem("main did not sync") }
        #expect(try String(contentsOf: readme, encoding: .utf8) == "theirs\n")
        #expect(Set(try await core.gitBranches(id: id).map(\.name)).isSuperset(of: ["main", "ours"]))
    }

    /// What the test made, on the server and on the device.
    private func clean(_ server: GitTestServer, _ name: String, _ git: GitSession) async {
        _ = try? await server.call("DELETE", "repos/\(GitTestServer.user)/\(name)")
        guard let all = try? await git.core.gitRepositories(), let mine = all.first(where: { $0.name == name })
        else { return }
        let location = try? await git.core.locations().first { $0.id == mine.locationId }
        try? await git.core.removeGitRepository(id: mine.id)
        try? await git.core.removeLocation(id: mine.locationId)
        if let location, location.path.hasSuffix("/" + name) {
            try? FileManager.default.removeItem(atPath: location.path)
        }
    }
}

private struct LiveProblem: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
