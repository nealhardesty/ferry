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
            element(app, identifier).waitForExistence(timeout: Self.patience), "\(identifier) did not appear",
            file: file, line: line)
    }

    private func type(_ app: XCUIApplication, _ identifier: String, _ text: String) {
        let field = reach(app, identifier, identifier)
        field.tap()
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
        // The refused token is still there: one more character is another.
        type(app, "git.add.token", "x")
        reach(app, "git.add.clone", "Clone").tap()
        appears(app, "git.bar")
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
            element(app, "git.unstage.README.md").waitForNonExistence(timeout: Self.patience), "it was committed")
        attach(app, "git-changes")
        goBack(app)
        reach(app, "git.history", "History").tap()
        XCTAssertTrue(
            app.staticTexts["Mention the week"].firstMatch.waitForExistence(timeout: Self.patience)
                || app.buttons.matching(NSPredicate(format: "label CONTAINS 'Mention the week'")).firstMatch.exists)
        attach(app, "git-history")
        goBack(app)
        let sync = reach(app, "git.sync", "Sync")
        sync.tap()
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
        open.tap()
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
        XCTAssertFalse(reach(app, "git.sync", "Sync").isEnabled)
        attach(app, "git-unfinished")
    }
}
