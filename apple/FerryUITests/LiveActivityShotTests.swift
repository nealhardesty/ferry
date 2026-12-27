import XCTest

/// Pictures of the Live Activity on the Lock Screen and in the Dynamic
/// Island (SPEC §21.5), from the system itself. Not a test of anything: it
/// asserts only that the app came up, because what the system draws outside
/// the app is not the app's to query. It runs when pictures are asked for
/// (`make ios-test ONLY=FerryUITests/LiveActivityShotTests SHOTS=<folder>`)
/// and is skipped otherwise.
final class LiveActivityShotTests: FlowTestCase {
    private func show(_ state: String) throws {
        guard let folder = ProcessInfo.processInfo.environment["FERRY_SHOTS"], !folder.isEmpty else {
            throw XCTSkip("pictures of the Live Activity are taken only when SHOTS=<folder> is given")
        }
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerrySyncs", "list", "-FerryActivityDemo", state,
        ])
        wait(app, "syncs.list", "the list of syncs")
        // Out of the app: the island shows the activity.
        XCUIDevice.shared.press(.home)
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        _ = springboard.wait(for: .runningForeground, timeout: 10)
        settle()
        attach(app, "live-activity-\(state)-island")
        // The Lock Screen. The simulator has a lock button and no public
        // way to press it.
        let lock = NSSelectorFromString("pressLockButton")
        guard XCUIDevice.shared.responds(to: lock) else {
            throw XCTSkip("this Xcode has no way to lock the simulator from a test")
        }
        XCUIDevice.shared.perform(lock)
        settle()
        XCUIDevice.shared.press(.home)
        settle()
        attach(app, "live-activity-\(state)-lock-screen")
        // Back in, for whatever runs next.
        XCUIDevice.shared.press(.home)
        springboard.swipeUp()
        app.terminate()
    }

    func testPicturesOfARunningSync() throws { try show("copying") }
    func testPicturesOfASyncThatWaits() throws { try show("waiting") }
    func testPicturesOfAnActivityWhoseAppHasGoneQuiet() throws {
        try show("stale")
    }
}
