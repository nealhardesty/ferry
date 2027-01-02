import XCTest

/// Repositories, end to end in the app over the stand-in core's sample
/// repositories (`-FerryPreviewScenario git`).
final class GitFlowTests: FlowTestCase {
    private func start(_ arguments: [String], scenario: String = "git") -> XCUIApplication {
        launch(
            ["-FerryPreviewCore", "YES", "-FerryPreviewScenario", scenario, "-FerryWelcome", "skip"] + arguments)
    }

    private func appears(
        _ app: XCUIApplication, _ identifier: String, file: StaticString = #filePath, line: UInt = #line
    ) {
        XCTAssertTrue(
            element(app, identifier).appears(), "\(identifier) did not appear",
            file: file, line: line)
    }

    private func type(_ app: XCUIApplication, _ identifier: String, _ text: String) {
        let field = reach(app, identifier, identifier)
        tapStill(field)
        waitForKeyboard(app)
        field.typeText(text)
    }

    /// One tap on a repository of the account clones it and opens it.
    func testCloningFromGitHub() {
        let app = start(["-FerrySheet", "add-connection"])
        reach(app, "connection.kind.git", "Git Repository").tap()
        attach(app, "git-add")
        reach(app, "git.add.repository.sam-example/timetable", "a repository on GitHub").tap()
        appears(app, "git.bar")
        appears(app, "item.README.md")
        attach(app, "git-cloned")
    }

    /// An address with a token: a wrong one says so and keeps the form.
    func testCloningFromAnAddressWithAToken() {
        let app = start(["-FerrySheet", "add-connection"])
        reach(app, "connection.kind.git", "Git Repository").tap()
        type(app, "git.add.address", "https://git.example.com/sam/private.git")
        type(app, "git.add.user", "sam")
        type(app, "git.add.token", "wrong")
        reach(app, "git.add.clone", "Clone").tap()
        appears(app, "git.add.problem")
        attach(app, "git-add-refused")
        waitFor(element(app, "git.add.token"), "value BEGINSWITH '•'", "the refused token was not kept")
        // The refused token is still there: one more character is another.
        type(app, "git.add.token", "x")
        reach(app, "git.add.clone", "Clone").tap()
        appears(app, "git.bar")
    }

    /// Cloned into a folder that is itself a place: it is listed in Browse,
    /// and its menu opens the repository and does not offer what the core
    /// refuses.
    func testARepositoryInsideAnotherPlaceIsListed() {
        let app = start(["-FerrySheet", "add-connection", "-FerryPreviewExtras", "YES"])
        reach(app, "connection.kind.git", "Git Repository").tap()
        reach(app, "git.add.location", "Keep It In").tap()
        let other = app.buttons["Work"].firstMatch
        waitHittable(other, "the other place")
        other.tap()
        reach(app, "git.add.repository.sam-example/timetable", "a repository on GitHub").tap()
        appears(app, "git.bar")
        if UIDevice.current.userInterfaceIdiom == .phone { goBack(app) }
        let row = reach(app, "home.location.timetable", "the repository in Browse")
        attach(app, "git-inside-another-place")
        row.press(forDuration: 1)
        let open = app.buttons["Open Repository"].firstMatch
        waitHittable(open, "Open Repository")
        XCTAssertFalse(app.buttons["Remove Location…"].exists, "it offers what the core refuses")
        attach(app, "git-inside-another-place-menu")
        tapStill(open)
        appears(app, "git.changes")
    }

    /// What stands above a folder's files and is read after them (a
    /// repository's bar, the line about a sync) comes in above the first
    /// one, in sight, and covers none (a fault Android had).
    private func comesInSight(
        _ identifier: String, above row: String, _ app: XCUIApplication, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let first = wait(app, row, "the first row", file: file, line: line)
        let late = element(app, identifier)
        XCTAssertFalse(late.exists, "\(identifier) was not late: nothing is proven", file: file, line: line)
        Patience.rest(0.5)
        let before = first.frame
        // It is held back until a finger comes down, here at the empty end
        // of the path.
        element(app, "folder.path").coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap()
        wait(app, identifier, "what comes late", file: file, line: line)
        waitHittable(late, "what came late", file: file, line: line)
        Patience.rest(1)
        attach(app, "late-\(identifier)")
        let bars = app.navigationBars.firstMatch.frame.maxY
        XCTAssertGreaterThanOrEqual(late.frame.minY, bars - 8, "it is out of sight", file: file, line: line)
        XCTAssertGreaterThanOrEqual(
            first.frame.minY, late.frame.maxY - 8, "it covers the first row", file: file, line: line)
        XCTAssertGreaterThan(first.frame.minY, before.minY, "the rows did not make room", file: file, line: line)
    }

    func testABarThatComesLateIsInSightAndCoversNoFile() {
        for view in [["-FerryShow", "list"], ["-FerryIcons", "YES"], ["-FerryShow", "tree"]] {
            let app = start(["-FerryBrowse", "21:", "-FerryPreviewLate", "0.5"] + view)
            comesInSight("git.bar", above: "item.Sources", app)
        }
    }

    func testASyncsLineThatComesLateIsInSightAndCoversNoFile() {
        for view in [["-FerryShow", "list"], ["-FerryIcons", "YES"], ["-FerryShow", "tree"]] {
            let app = launch(
                [
                    "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:Notes",
                    "-FerryPreviewLate", "0.5",
                ] + view)
            comesInSight("folder.syncmark", above: "item.Empty", app)
        }
    }

    func testCancelingAClone() {
        let app = start(["-FerrySheet", "add-connection"])
        reach(app, "connection.kind.git", "Git Repository").tap()
        reach(app, "git.add.repository.example-org/charts", "a large repository").tap()
        appears(app, "git.add.progress")
        attach(app, "git-cloning")
        reach(app, "git.add.cancel", "Cancel").tap()
        appears(app, "git.add.address")
    }

    func testCommittingWhatIsStagedThenSyncing() {
        let app = start(["-FerryBrowse", "21:"])
        appears(app, "git.bar")
        attach(app, "git-folder")
        reach(app, "git.bar", "the branch").tap()
        attach(app, "git-repository")
        reach(app, "git.changes", "Changes").tap()
        reach(app, "git.stage.README.md", "Stage").tap()
        appears(app, "git.unstage.README.md")
        type(app, "git.commit.message", "Mention the week")
        reach(app, "git.commit", "Commit").tap()
        XCTAssertTrue(
            element(app, "git.unstage.README.md").goes(), "it was committed")
        attach(app, "git-changes")
        goBack(app)
        reach(app, "git.history", "History").tap()
        XCTAssertTrue(
            app.staticTexts["Mention the week"].firstMatch.appears()
                || app.buttons.matching(NSPredicate(format: "label CONTAINS 'Mention the week'")).firstMatch.exists)
        attach(app, "git-history")
        goBack(app)
        let sync = reach(app, "git.repository.sync", "Sync")
        tapStill(sync)
        waitFor(element(app, "git.standing"), "label CONTAINS 'Pushed'", "Sync did not say what it did")
    }

    /// From the conflict to a pull request: one button and one form.
    func testAConflictLeadsToANewBranchAndAPullRequest() {
        let app = start(["-FerryBrowse", "22:"])
        reach(app, "git.sync", "Sync").tap()
        appears(app, "git.conflict.push")
        attach(app, "git-conflict")
        reach(app, "git.conflict.push", "Push to a New Branch").tap()
        appears(app, "git.request.title")
        attach(app, "git-new-request")
        let open = reach(app, "git.request.create", "Open")
        waitFor(open, "enabled == true", "the form is filled in and can be sent")
        tapStill(open)
        appears(app, "git.request.detail")
        attach(app, "git-request-made")
    }

    func testSigningInWithATokenAndOut() {
        let app = start(["-FerrySettings", "git", "-FerryGitHubCode", "NO"], scenario: "populated")
        reach(app, "settings.github.sign-in", "Sign In to GitHub").tap()
        appears(app, "github.token")
        XCTAssertFalse(element(app, "github.code.start").exists, "no code is offered without a client ID")
        attach(app, "github-token")
        type(app, "github.token", "example")
        reach(app, "github.token.use", "Sign In with This Token").tap()
        appears(app, "settings.github.account")
        attach(app, "git-settings")
        reach(app, "settings.github.sign-out", "Sign Out").tap()
        reach(app, "settings.github.sign-out.confirm", "Sign Out, asked once").tap()
        appears(app, "settings.github.sign-in")
    }

    func testSigningInWithACode() {
        let app = start(["-FerrySettings", "git"], scenario: "populated")
        reach(app, "settings.github.sign-in", "Sign In to GitHub").tap()
        reach(app, "github.code.start", "Sign In with a Code").tap()
        appears(app, "github.code.copy")
        attach(app, "github-code")
        appears(app, "settings.github.account")
    }

    /// Read one, and open a new one from a branch.
    func testReadingAndOpeningAPullRequest() {
        let app = start(["-FerryGit", "1:requests"])
        reach(app, "git.request.12", "a pull request").tap()
        appears(app, "git.request.detail")
        appears(app, "git.request.open-in-github")
        attach(app, "git-request")
        app.terminate()

        let branches = start(["-FerryGit", "1:branches"])
        reach(branches, "git.branch.new", "New Branch").tap()
        type(branches, "git.branch.name", "winter")
        reach(branches, "git.branch.create", "Create").tap()
        appears(branches, "git.branch.winter")
        attach(branches, "git-branches")
        goBack(branches)
        reach(branches, "git.requests", "Pull Requests").tap()
        reach(branches, "git.request.new", "New Pull Request").tap()
        type(branches, "git.request.title", " in winter")
        reach(branches, "git.request.create", "Open").tap()
        appears(branches, "git.request.detail")
    }

    /// A swipe closes the sheet unless a message is being written.
    func testASwipeKeepsACommitMessage() {
        let app = start(["-FerryGit", "1:changes"])
        type(app, "git.commit.message", "Half")
        let bar = app.navigationBars["Changes"].firstMatch
        let top = bar.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        top.press(
            forDuration: 0.05, thenDragTo: top.withOffset(CGVector(dx: 0, dy: 700)), withVelocity: .fast,
            thenHoldForDuration: 0)
        settle()
        XCTAssertEqual(element(app, "git.commit.message").value as? String, "Half")
    }

    /// What another tool left unfinished: said, and Sync is off.
    func testAnUnfinishedRebaseTurnsSyncOff() {
        let app = start(["-FerryGit", "3"])
        appears(app, "git.unusual")
        XCTAssertFalse(reach(app, "git.repository.sync", "Sync").isEnabled)
        attach(app, "git-unfinished")
    }

    /// Over the real core and the git server of `make git-stores-up`: an
    /// address with a user name and a token, the server's own certificate,
    /// a new file, and Sync.
    func testARealServerFromCloneToSync() async throws {
        let server = GitServerForTests()
        let isUp = await server.answers()
        try XCTSkipUnless(isUp, "SKIPPED: no git server on 127.0.0.1:19443. Run make git-stores-up.")
        let name = "ui-\(Int(Date().timeIntervalSince1970))"
        try await server.make(name)
        addTeardownBlock { try? await server.remove(name) }
        let app = launch(["-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySheet", "add-connection"])
        reach(app, "connection.kind.git", "Git Repository").tap()
        type(app, "git.add.address", "\(GitServerForTests.address)/\(GitServerForTests.user)/\(name).git")
        type(app, "git.add.user", GitServerForTests.user)
        type(app, "git.add.token", GitServerForTests.secret)
        reach(app, "git.add.clone", "Clone").tap()
        reach(app, "certificate.trust", "Trust This Certificate").tap()
        appears(app, "git.bar")
        appears(app, "item.README.md")
        attach(app, "git-live-cloned")
        newTextFile(app, named: "Tides", saying: "High at six.")
        waitFor(element(app, "git.bar"), "label CONTAINS '1 change'", "the new file was not counted")
        reach(app, "git.sync", "Sync").tap()
        // The first commit of all: git needs to know whose it is.
        let question = app.alerts.firstMatch
        XCTAssertTrue(question.appears(), "no name was asked for")
        attach(app, "git-identity")
        for (field, text) in [("Name", "Sam Example"), ("Email", "sam@example.invalid")] {
            let box = question.textFields[field].firstMatch
            tapStill(box)
            box.typeText(text)
        }
        question.buttons["Continue"].firstMatch.tap()
        waitFor(element(app, "git.bar"), "label CONTAINS 'Pushed'", "Sync did not say what it did")
        attach(app, "git-live-synced")
        let pushed = try await server.files(name)
        XCTAssertTrue(pushed.contains("Tides.txt"), "the server has \(pushed)")
    }

    /// Files another app saved while Ferry changed the folder: said on the
    /// repository's screen until OK, with where each is now.
    func testWhatAnotherAppSavedIsSaidUntilItIsDismissed() {
        let app = start(["-FerryGit", "1", "-FerryGitGivenBack", "several"])
        let message = wait(app, "git.given-back", "the message")
        waitFor(message, "label CONTAINS 'saved 3 files'", "it does not say how many")
        reach(app, "git.given-back.files", "Show Files").tap()
        let beside = reach(app, "git.given-back.file.Notes/notes.md", "the file beside a newer one")
        waitFor(beside, "label CONTAINS 'Now “notes (kept by Ferry).md”'", "it does not say where the file is")
        attach(app, "git-given-back-files")
        reach(app, "git.given-back.files", "Hide Files").tap()
        waitGone(beside, "the list of files")

        // Looked at, and still there on the way back.
        reach(app, "git.given-back.changes", "See Changes").tap()
        appears(app, "git.commit.message")
        goBack(app)
        appears(app, "git.given-back")

        reach(app, "git.given-back.ok", "OK").tap()
        waitGone(element(app, "git.given-back"), "the message")
        // Above the message: at the largest text it is out of sight by now.
        for _ in 0..<4 where !element(app, "git.standing").appears(within: 2) { app.swipeDown(velocity: .fast) }
        XCTAssertTrue(element(app, "git.standing").appears(), "the repository's own state is not shown")
    }

    func testAFileWhoseNameWasNotKeptIsShownByItsNewOne() {
        let app = start(["-FerryGit", "1", "-FerryGitGivenBack", "mixed"])
        waitFor(
            wait(app, "git.given-back", "the message"), "label CONTAINS 'saved 3 files'", "it does not say how many")
        reach(app, "git.given-back.files", "Show Files").tap()
        let nameless = reach(app, "git.given-back.file.File kept by Ferry", "the file with no name of its own")
        waitFor(nameless, "label == 'File kept by Ferry'", "it shows more than the new name")
        attach(app, "git-given-back-mixed")

        let alone = start(["-FerryGit", "1", "-FerryGitGivenBack", "nameless"])
        let message = wait(alone, "git.given-back", "the message")
        waitFor(message, "label CONTAINS 'it is now “File kept by Ferry”'", "it does not say the new name")
        XCTAssertFalse(element(alone, "git.given-back.files").exists, "one file has a list")
        attach(alone, "git-given-back-nameless")
        reach(alone, "git.given-back.ok", "OK").tap()
        waitGone(element(alone, "git.given-back"), "the message")
    }

    func testOneFileBesideANewerOneSaysItsNewName() {
        let app = start(["-FerryGit", "1", "-FerryGitGivenBack", "beside"])
        let message = wait(app, "git.given-back", "the message")
        waitFor(message, "label CONTAINS 'saved “notes.md”'", "it does not name the file")
        waitFor(message, "label CONTAINS 'is now “notes (kept by Ferry).md”'", "it does not say the new name")
        XCTAssertFalse(element(app, "git.given-back.files").exists, "one file has a list")
        attach(app, "git-given-back-one")
    }
}

/// The git test server, as much of it as the flow above needs. Its user
/// name and password are the published test ones of `scripts/git/up.sh`.
private final class GitServerForTests: NSObject, URLSessionDelegate, Sendable {
    static let address = "https://127.0.0.1:19443"
    static let user = "ferry"
    static let secret = "ferry-test-secret"

    /// Trusts this one server's own certificate.
    func urlSession(
        _ session: URLSession, didReceive challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        guard challenge.protectionSpace.host == "127.0.0.1", let trust = challenge.protectionSpace.serverTrust else {
            return (.performDefaultHandling, nil)
        }
        return (.useCredential, URLCredential(trust: trust))
    }

    private func call(_ method: String, _ path: String, _ body: String? = nil) async throws -> Data {
        let url = try XCTUnwrap(URL(string: "\(Self.address)/api/v1/\(path)"))
        var request = URLRequest(url: url, timeoutInterval: 20)
        request.httpMethod = method
        let login = Data("\(Self.user):\(Self.secret)".utf8).base64EncodedString()
        request.setValue("Basic \(login)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = body.map { Data($0.utf8) }
        let session = URLSession(configuration: .ephemeral, delegate: self, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        let (data, response) = try await session.data(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard (200..<300).contains(status) else { throw URLError(.badServerResponse) }
        return data
    }

    func answers() async -> Bool { (try? await call("GET", "version")) != nil }

    func make(_ name: String) async throws {
        _ = try await call(
            "POST", "user/repos",
            #"{"name":"\#(name)","private":true,"auto_init":true,"default_branch":"main"}"#)
    }

    func files(_ name: String) async throws -> [String] {
        let data = try await call("GET", "repos/\(Self.user)/\(name)/contents")
        let entries = try JSONSerialization.jsonObject(with: data) as? [[String: Any]] ?? []
        return entries.compactMap { $0["name"] as? String }
    }

    func remove(_ name: String) async throws { _ = try await call("DELETE", "repos/\(Self.user)/\(name)") }
}
