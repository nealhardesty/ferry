# Handoff: ios-unattended (phase 3, the app side)

Unattended sync in the iOS app. The core side is `docs/handoff/core-unattended.md`. **Nothing here
has run on a phone.** Everything was built and tested in simulators; the gate of the phase, a week
of nightly syncs with no manual run, starts with the first signed build.

## 1. What exists

| Item | Where (`apple/Ferry/…` unless said) | State |
|---|---|---|
| Background refresh and processing tasks | `Services/Background/{BackgroundTasks,BackgroundScheduler,WakeSession,BackgroundRunLog}.swift`, `App/AppRuntime.swift` | Built; unit-tested through a recording scheduler; never started by iOS |
| Background Runs history | `Features/Diagnostics/BackgroundRunsView.swift` (Settings › Diagnostics › Background Runs) | Built; interface-tested |
| System transfer session (S3, Drive) | `Services/Transfers/{TransferCoordinator,SystemTransferService}.swift` | Built; unit-tested with a fake session; S3 integration test with a **default-configuration** session. The background configuration is unproven |
| Continued processing + Live Activity | `Services/Activity/`, `apple/SharedActivity/`, `apple/FerryWidgets/` | Built; unit-tested through a recording presenter. §2 says what was seen in a simulator |
| Shortcuts actions | `Services/Intents/` | Built; each `perform()` unit-tested against the stand-in core. Never run from the Shortcuts app |
| Triggers and conditions | `Features/Syncs/{SyncWhenSections,SyncScheduleSection,NewSyncModel,NewSyncView}.swift`, `Services/Background/{WifiAccess,EnvironmentMonitor,FolderWatchers}.swift` | Built; unit- and interface-tested |
| Status and notifications | `Features/Syncs/{SyncsSession,SyncRow,SyncDetailView}.swift`, `Shared/Syncs/SyncWords.swift`, `Services/Notifications/`, `Features/Settings/NotificationSettingsView.swift` | Built; unit-tested through a recording notification centre. No notification has been posted by the system |
| Tailscale | `Services/Background/Tailnet.swift`, `Features/Browse/BrowseHomeView.swift`, `Features/Connections/ConnectionDetailView.swift` | Built; arithmetic unit-tested. `tailscale://` never opened on a device |
| Line comparison, live | `Core/LiveCore+Compare.swift`, `Core/CompareCore.swift`, `Features/Conflicts/LineComparisonView.swift` | Built on the core's `compareConflict`; mapping unit-tested |
| Log export | `Features/Diagnostics/LogSection.swift` | Built: detail setting, size, export to a file and share, clear, and a statement of what the log holds |
| Links | `Services/Notifications/FerryLink.swift` | `ferry://sync/<id>`, `ferry://sync/<id>/run` (asks), `ferry://open?location=&path=` |
| Handbook | `Features/Handbook/Pages/handbook-{background,notifications,shortcuts,tailscale}.md`, `handbook-nightly.md` rewritten; `docs/guides/nightly-sync-ios.md` | 18 pages |
| Release scripts | `scripts/ios/{release-check,inspect-ipa,release,lint}.sh`, `strings.py` | Check the widget extension and every new declaration |

Small things: the device's folder is "On My iPad" on an iPad everywhere (`Shared/Files/DeviceFolderName.swift`;
a stored location that carries the other kind's default name is renamed at launch; the handbook's
text is fitted when shown); `SetupCore.setAppPin` and `exportLog()` are gone; the stand-in's
self-test row no longer says "none provided" alone; the share inbox is filed at the end of every wake.

**Item 10, the Drive change feed: nothing to show.** The core does not say, per run, whether a
side was "checked for changes" or "listed in full". `RunRecord`, `PairReport` and the events carry
no such field. Nothing was added to the interface. Asked of the core in §7.

## 2. How to run and test

```
make ios-lint ios-build
make ios-test ONLY=FerryTests                       # all unit tests, about 12 minutes with the build
make ios-test ONLY=FerryUITests/UnattendedFlowTests # the four new interface tests
make stores-up                                      # SystemTransferLiveTests skips loudly without it
make ios-release-check
```

Debug launch arguments added (all compiled out of Release; `make ios-release-check` fails a
release binary that holds one):

| Argument | Does |
|---|---|
| `-FerryWake refresh\|processing\|shortcut\|notification` | Runs one wake at launch, exactly as the background task's handler would |
| `-FerryWifi <name>\|ask\|refuse` | The Wi-Fi name a simulator does not have; the permission not yet asked; refused |
| `-FerryTailscale on\|off` | A tailnet address reported, or none |
| `-FerryNotifications allowed\|ask\|denied\|record` | A notification centre that posts nothing and remembers everything |
| `-FerryPreviewStandings late` | Over the stand-in core: sync 1 overdue, sync 5 waiting for Tailscale, one sync due |
| `-FerrySettings notifications\|diagnostics\|background-runs` | Opens Settings there |

### The gate, at `64d9148` (the last code commit), 2026-12-26

| Run | Result | Took |
|---|---|---|
| `make lint ios-lint ios-build ios-test`, iPhone 18 Pro, test stores up | 457 passed, 0 failed, 5 skipped | 77 min, of which testing 65.5 |
| `make ios-test ONLY=FerryUITests DEVICE="iPhone 18 Pro Max"` | 56 passed, 0 failed, 4 skipped | 70.5 min |
| `make ios-test ONLY=FerryUITests/UnattendedFlowTests DEVICE="iPad Pro 11-inch (M5)"` | 4 passed, 0 failed | 10 min |
| `make ios-build DEVICE=generic` | passes | |
| `make ios-release-check` | "The release build is fit to archive." | |

Before this work the same gate was 375 passed, 2 skipped, about 85 minutes: the interface suite
did not grow by ten minutes. Three of the skips are the picture tests of `LiveActivityShotTests`,
which run only with `SHOTS=`. Two earlier full runs failed and were fixed (§6): five interface
tests to the continued-processing crash, then one unit test to the order of standings.

### What was seen in a simulator, and what was not

- **Live Activity.** `make ios-test ONLY=FerryUITests/LiveActivityShotTests SHOTS=<a folder on the
  internal disk>` starts one through the system (`-FerryActivityDemo copying|waiting|stale|…`),
  leaves the app, locks the simulator and takes pictures. Seen on iPhone 18 Pro, iOS 27.3, on
  2026-12-26: the island's compact form (the sync symbol and "30%"), the Lock Screen card (name,
  "Copying 12 of 40 files", "12 of 40", the bar, Stop), the system's own first-time question
  "Allow Live Activities from Ferry?" under it, and an activity ended as "Done: 4 files". The
  pictures are in `apple/build/logs/phase3/` (not in git). **Not seen:** the expanded island, the
  stale state (a five-second lease had not been acted on by the system when the picture was
  taken), Stop being pressed, anything on a device.
- **The demo activity is for sync 1**, which in the sample data runs when Ferry opens: that run's
  end is told to the activity, which is how the "Done" picture came about. It is the real path,
  not the demo's.
- **lldb, `_simulateLaunchForTaskWithIdentifier:`** was tried once against the debug app in the
  simulator. `lldb -p` had not finished attaching after 60 seconds and was stopped; the expression
  never ran. **Not done.** The handler was run through `-FerryWake` and the button instead.
- The other new screens' pictures are in the same folder: the schedule, the networks, an overdue
  sync, Tailscale off, Background Runs and one wake, notification settings.

## 3. Testing on a real phone

### Day one

1. Install the build. Open Ferry once. In iOS Settings › General › Background App Refresh, check it
   is on, and on for Ferry.
2. Make or pick a sync whose two sides the phone can reach at night (a server on the home Wi-Fi, or
   S3). Run it once by hand and approve its first plan: a first run never happens unattended.
3. Open the sync › Edit. Under **When**, set *On a Schedule* to *Every Day at a Time*, 02:00. When
   the form offers it, allow notifications. Save. The row should say "Syncs in background".
4. Settings › Diagnostics › Background Runs. "Background App Refresh" should read On, and "Asked of
   iOS" should list two requests (refresh, processing) with "not before" near 02:00. Press *Run a
   Wake Now* once: an entry appears, saying what ran.
5. The dependable route (handbook › A nightly sync, or `docs/guides/nightly-sync-ios.md`): in
   Shortcuts › Automation, *Time of Day* 02:30, Run Immediately, action **Run What Is Due** (Ferry).
   For the week's gate, set this up on one phone and not on another, to learn what iOS does alone.
6. Leave the phone on power and on Wi-Fi overnight. Do not swipe Ferry out of the app switcher:
   iOS does not wake an app the person has force-quit.

### Each morning

Open Ferry › Settings › Diagnostics › Background Runs. For last night there should be at least one
entry. Read off, and keep (the screen's *Share This History as Text* gives it all at once):

- what woke Ferry (*Background processing*, *Background refresh*, *Shortcuts*) and at what time;
- how long it was given, and whether iOS cut it short;
- for each sync: ran (files, result) or waited (the reason);
- "Asked of iOS": the next request and its "not before".

Then the sync's row: it should read *Up to date* with last night's time. **Overdue** in the
morning with no entry in Background Runs means iOS gave Ferry no time; with an entry that says
"waited", the reason is in the entry. A notification "… is overdue" should have arrived at the
moment it became so.

Also worth one look on the first morning: Settings › Diagnostics › Log › Export, and that the
exported text holds no file name outside *Detailed*.

## 4. What the first signed archive needs

Three App IDs, each explicit, all in the one team. Xcode's automatic signing with
`-allowProvisioningUpdates` should register the new one and its capabilities, as it did for the
share extension (V-30 was that question; the widget extension asks it again).

| Target | Bundle identifier | Capabilities |
|---|---|---|
| Ferry | `com.roadwaffle.ferry` | App Groups (`group.com.roadwaffle.ferry`); iCloud (Documents, container `iCloud.com.roadwaffle.ferry`); Keychain Sharing; **Access Wi-Fi Information (new)** |
| FerryShare | `com.roadwaffle.ferry.share` | App Groups |
| FerryWidgets **(new)** | `com.roadwaffle.ferry.widgets` | App Groups |

- **Not wanted:** Push Notifications (Live Activities are updated by the app, locally; there is no
  `aps-environment` anywhere and `release-check` fails a build that has one), Time Sensitive
  Notifications, Background Modes as a portal capability (fetch and processing are Info.plist keys
  only), Location as a capability (a usage description only).
- **Background modes** in the app's Info.plist: `fetch`, `processing`.
  `BGTaskSchedulerPermittedIdentifiers`: `com.roadwaffle.ferry.refresh`, `com.roadwaffle.ferry.sync`,
  `com.roadwaffle.ferry.sync.now.*`.
- `make ios-inspect` (through `inspect-ipa.sh`) now refuses a package without the widget extension,
  signed as the app is, in the app group, at the app's version, and without Access Wi-Fi
  Information in the app's signature. **None of that has been run against a signed package.**
- Live Activities need `NSSupportsLiveActivities` (declared) and nothing in the portal.
- App Review will ask about location: the answer is SPEC §19.3 (the Wi-Fi name, for one condition,
  asked only on that screen).

## 5. Unproven, plainly

Existing rows these belong to: V-07 (how often iOS grants the tasks), V-08 (how long a Shortcuts
action runs), V-09 (the Wi-Fi name in the background), V-30 (signing an extension), V-32 (the
background transfer session).

New questions, for which ROADMAP §3 has no row yet (the supervisor's to add):

1. Does a continued processing task keep a Sync Now going after leaving the app, and does iOS show
   its own progress display beside Ferry's Live Activity?
2. Does `tailscale://` open the Tailscale app?
3. Do file presenters on Ferry's own folders report changes made by the Files app and by other
   apps, promptly, while Ferry is open?
4. Does a notification's Run Now button get enough background time to run a small sync (25 seconds
   are asked of the core)?
5. Does a Live Activity started by a Shortcuts action in the background appear at all? (iOS allows
   an activity to start from the foreground, or from an App Intent that says so.)

## 6. What surprised

- **Submitting a continued processing request under an unregistered identifier ends the app.** The
  first full run of the gate lost five interface tests to it: every Run Now over the real core
  crashed in `BGTaskScheduler` (`_handleSubmissionWithoutRegistrationForTaskRequest`). A handler
  registered under the permitted pattern, `….sync.now.*`, is not a registration for
  `….sync.now.12`. `ContinuedRuns` now registers a handler for each sync's whole identifier the
  first time it is asked for (`ff9e2f5`). No unit test could have met it: the scheduler is the
  system's. What the system does with the request after that is still question 1 of §5.
- **Answers about standings arrive in any order.** One unit test failed once in a full run: a
  standing read before a run ended was shown after one read later, so the sync said "needs
  approval" after it had run. `SyncsSession.refreshStandings` now shows only the answer to the
  latest question, and a "run started" event for a run whose end was already heard is ignored.
- Swift 6.4.4 crashes compiling `NSFilePresenter.accommodatePresentedSubitemDeletion` in its async
  form. `xcodebuild` says only "the following command failed". The completion-handler form is used.
- An app type named `RunOutcome` shadowed the core's and broke a conformance elsewhere.
- macOS `sed` has no `\b`; a rename with it silently does nothing.
- SPEC §5.4 holds for Shortcuts too: Run Sync obeys the sync's conditions. A first draft of the
  handbook said otherwise; the core was read and the page corrected.
- `compareText` on two strings never answers "not text" or "too large": those are answers about
  files, from `compareConflict` and `compareFiles`.

The continued-processing one and the three after the standings one are in SPEC §27.

## 7. Asked of others

- **Core:** say per pair of a run whether each side was read from its change feed or listed in
  full, so item 10 has something to show. Say which of a connection's two addresses is in use, for
  the mark in Browse (SPEC §8.8 asks for it; the app shows how a connection uses the tailnet, not
  which address answered).
- **Supervisor:** ROADMAP rows for the five questions of §5; mark phase 3's app items; the signed
  build, with the registrations of §4.
