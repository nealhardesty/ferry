import XCTest

/// Unattended sync (phase 3), as far as a simulator can show it: the
/// schedule on a sync, the named networks and their permission, an overdue
/// sync saying why, the notification settings, and the history of
/// background runs. All over the stand-in core. What only a phone can show
/// (iOS waking Ferry at night) is in the handbook's morning check.
final class UnattendedFlowTests: FlowTestCase {
    private func preview(_ arguments: [String]) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip"] + arguments)
    }

    func testASyncGetsADailyScheduleAndItsNetworksAskForTheNameOnlyWhenTurnedOn() throws {
        let app = preview(["-FerrySyncs", "edit:1", "-FerryWifi", "ask", "-FerryNotifications", "ask"])

        // When: a schedule, every day at a time.
        reach(app, "syncedit.schedule", "the schedule's choice").tap()
        menuItem(app, "Every Day at a Time").tap()
        reach(app, "syncedit.schedule.time", "the time of day")
        let footer = reach(app, "syncedit.when-footer", "what the schedule means")
        XCTAssertTrue(footer.label.contains("iOS decides"), "the footer promises no hour: \(footer.label)")
        // A schedule is why Ferry would want to tell you: only now is the permission offered.
        reach(app, "notifications.ask", "the offer to allow notifications")
        attach(app, "sync-schedule")

        // Conditions: named networks. Nothing was asked until this screen.
        set(reach(app, "syncoptions.own-conditions", "the sync's own conditions"), on: true, "own conditions")
        reach(app, "syncoptions.wifi-names", "the networks' row").tap()
        wait(app, "wifi.editor", "the networks' screen")
        XCTAssertFalse(element(app, "wifi.add-current").exists, "no name is read before it is allowed")
        tap(app, "wifi.allow", "the button that asks to read the name")
        wait(app, "wifi.allowed", "the answer")
        tap(app, "wifi.add-current", "the network this device is on")
        wait(app, "wifi.remove.Harbour", "the network, named")
        attach(app, "sync-networks")
        app.navigationBars.buttons.firstMatch.tap()
        let row = reach(app, "syncoptions.wifi-names", "the networks' row")
        waitFor(row, "label CONTAINS 'Harbour'", "the row names the network")
        tap(app, "syncedit.save", "Save")
        waitGone(element(app, "syncedit.save"), "the form")
        // The list says what was chosen.
        let label = wait(app, "syncs.when.Notes", "the sync's label")
        XCTAssertEqual(label.label, "Syncs in background")
        wait(app, "syncs.nextrun.Notes", "when it next runs")
    }

    func testAnOverdueSyncSaysWhyAndOneWaitingForTailscaleOffersToOpenIt() throws {
        var app = preview(["-FerryPreviewStandings", "late", "-FerrySyncs", "1"])
        let advice = wait(app, "syncdetail.overdue", "why the sync is late")
        XCTAssertFalse(advice.label.isEmpty)
        reach(app, "syncdetail.run", "Sync Now")
        reach(app, "syncdetail.conditions", "when it runs")
        attach(app, "sync-overdue")

        app = preview(["-FerryPreviewStandings", "late", "-FerrySyncs", "5", "-FerryTailscale", "off"])
        let waiting = wait(app, "syncdetail.waiting", "what the sync waits for")
        XCTAssertTrue(waiting.label.contains("Tailscale"), waiting.label)
        reach(app, "tailscale.open", "the button that opens Tailscale")
        attach(app, "sync-tailscale-off")
    }

    func testBackgroundRunsRecordsAWakeWithWhatRanAndWhatIsAskedOfTheSystem() throws {
        let app = preview(["-FerryPreviewStandings", "late", "-FerrySettings", "background-runs"])
        wait(app, "wakes", "the history of background runs")
        wait(app, "wakes.refresh-status", "whether iOS may wake Ferry")
        wait(app, "wakes.empty", "an empty history")

        // Exactly what a background wake does, from a button.
        tap(app, "wakes.run", "Test Background Sync")
        let entry = wait(app, "wakes.entry", "the wake, recorded")
        wait(app, "wakes.summary", "the history's summary")
        attach(app, "background-runs")
        entry.tap()
        wait(app, "wakes.detail", "what the wake did")
        XCTAssertTrue(app.staticTexts["Notes"].waitForExistence(timeout: Self.patience), "the sync that ran is named")
        attach(app, "background-run")
    }

    func testNotificationsAreAskedForOnlyWhenWantedAndEachKindCanBeTurnedOff() throws {
        let app = preview(["-FerrySettings", "notifications", "-FerryNotifications", "ask"])
        wait(app, "settings.notifications.screen", "the notification settings")
        tap(app, "notifications.ask", "the offer to allow notifications")
        wait(app, "notifications.allowed", "the answer")
        let finished = reach(app, "settings.notify.finished", "the quiet-success choice")
        XCTAssertEqual(isOn(finished), false, "a quiet success says nothing unless asked")
        set(finished, on: true, "a background sync finished")
        let overdue = reach(app, "settings.notify.overdue", "the overdue choice")
        XCTAssertEqual(isOn(overdue), true)
        set(overdue, on: false, "a scheduled sync is overdue")
        attach(app, "notification-settings")
    }
}
