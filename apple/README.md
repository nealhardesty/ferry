# apple/

The iPhone and iPad app, in SwiftUI, over the Rust core. It holds the features of phase 2 (ROADMAP §2): setup, Browse, the viewers and the editor, Transfers, vaults, Syncs with conflicts and trash, Settings and the handbook. Nothing in it runs while the app is closed; that is phase 3.

```sh
make ios-run          # builds the core and the app, boots a simulator, launches
make ios-test         # unit tests and every interface test (SHOTS=<folder> keeps the pictures)
make ios-audit        # only the accessibility audit of the main screens
make ios-lint         # formatting, strings, and nothing that names a developer account
make ios-release-check  # the Release build, unsigned, and what a release must hold (SPEC §19.8)
make ios-status       # the builds App Store Connect holds (needs the API key; see Signing and release)
open apple/Ferry.xcodeproj   # after any of the above; it is generated
```

Building needs a Mac with Xcode 27 or later and an iOS 27 simulator runtime; `make doctor` says what is missing and `make setup` installs XcodeGen and librsvg.

## What is here

| Path | Holds | In git |
|---|---|---|
| `project.yml` | The Xcode project, as [XcodeGen](https://github.com/yonaskolb/XcodeGen) reads it. Its presence switches on the `ios-*` targets and the iOS job in CI | Yes |
| `Ferry.xcodeproj` | Generated from `project.yml` by `make ios-project` | No |
| `Config/Base.xcconfig`, `Debug.xcconfig`, `Release.xcconfig` | Build settings. Nothing is set in the project itself | Yes |
| `Config/Version.xcconfig` | The version and build number, written by `make version-sync` from `VERSION` | No |
| `Config/Signing.xcconfig` | Your team ID. `Signing.xcconfig.example` shows the form | No |
| `Config/ExportOptions.plist` | How an archive is exported for TestFlight | Yes |
| `Ferry/` | The app | Yes |
| `FerryTests/` | Unit tests (Swift Testing): the boundary with the core, and the app's own layer | Yes |
| `FerryUITests/` | Interface tests (XCTest), all on `FlowTestCase`, which holds the waits. Most run over the stand-in core; `VaultFlowTests`, `FirstRunTourTests`, `StoresFlowTests`, and one test each in `SyncsFlowTests`, `SetupFlowTests` and `IntegrationFlowTests` run over the real core. `AccessibilityAuditTests` runs the system audit on the main screens at the default and the largest text size | Yes |
| `FerryCore/` | A Swift package around the built core: the UniFFI-generated source and an XCFramework. Written by `make xcframework` | No |
| `.swift-format` | The formatter's settings, for `make ios-lint` and `make ios-fmt` | Yes |
| `build/` | Derived data, archives, test results | No |

Arriving later: `FerryShare/` (the share extension, phase 3) and `FerryWidgets/` (the Live Activity in phase 3, widgets in phase 6). Neither links the core (SPEC §19.1). `project.yml` marks where they go.

## Why the project is generated

Several people, and several agents, add files at the same time, and an Xcode project file is the worst thing in a repository to merge. `project.yml` names folders, not files: **add a Swift file to a folder and it is in the target; nothing else needs editing.** Build settings live in the `.xcconfig` files, where a diff can be read.

The cost is one rule: never change a setting in Xcode's interface, because the next `make ios-project` will undo it. Change `project.yml` or an `.xcconfig`.

## How the app is organised

```
Ferry/
  App/        FerryApp (the entry point), AppModel (the core's state and where the user is)
  Core/       CoreClient (what the app asks of the core), LiveCore (the real one),
              PreviewCore (the stand-in), EventHub (the one event subscription, fanned out),
              FerryError+Words (errors in words)
  Services/   What the app provides to the core (ARCHITECTURE §9.3):
              KeychainSecretStore, EnvironmentMonitor, the thumbnail maker,
              ICloud/ (Ferry's iCloud folder), Setup/ (picked folders, Face ID,
              server discovery, the web sign-in sheet)
  Features/   One folder per place or flow: Root, Welcome, Browse, Search,
              Viewers, Editor, Player, Transfers, Recents, Connections,
              Locations, Vaults, Syncs, Conflicts, SyncTrash, AppLock,
              Settings, Diagnostics, Handbook
  Shared/     Views and words used by more than one feature
  Resources/  Info.plist, entitlements, the privacy manifest, the asset
              catalogue and the string catalogue
```

The rules that keep it in one piece:

- **Views never touch the core directly.** They take `AppModel` from the environment and call `model.core`, which is a `CoreClient`. The real one is `LiveCore`; previews and tests pass `PreviewCore`:

  ```swift
  #Preview { AboutView().environment(AppModel(core: PreviewCore())) }
  ```

- **A new call to the core** is added in three places: the protocol `CoreClient`, `LiveCore` (which forwards to the generated `Core`), and `PreviewCore` (a canned answer).
- **The generated types are the types.** `BuildInfo`, `Event`, `FerryError` and the rest come from the `FerryCore` module and are used as they are. There is no second set of models to keep in step.
- **One event stream.** The core is subscribed to once, by `LiveCore`. A screen that wants events asks for `model.core.events()` and reads it with `for await`.
- **Long-running work** returns a handle to cancel and wait on, and reports progress as events. `SelfTestModel` in `DiagnosticsView.swift` is the pattern to copy.
- **Errors are shown in words** (SPEC §22.4): `error.headline`, `error.advice`, and `ErrorDetails(error:)` for the code. The library's own text never stands alone.
- **Every piece of text is in `Resources/Localizable.xcstrings`** (SPEC §22.9). Write the English in the source; `make ios-strings` brings the catalogue in step, and `make ios-strings-check` fails when it is not.
- **Every control has an accessibility label, and tests find things by `accessibilityIdentifier`**, named `screen.thing` (`about.version`, `settings.done`).
- **Swift 6, strict concurrency, warnings are errors.** `make ios-fmt` formats; `make ios-lint` checks.
- **Nothing for tests or previews is in a Release build.** The stand-in core, its sample data, every `#Preview`, the test seeds and the `-Ferry…` launch arguments are inside `#if DEBUG`; launch arguments are read through `LaunchArguments`, which answers nothing in Release. `make ios-release-check` reads the built binary and fails if any of it is there.
- **Interface tests wait for a condition, never for a time.** `FlowTestCase` has the waits (`tap` waits until the control can be tapped, `waitFor` for a value, `reach` scrolls a form and holds until it is still). A test over the real core starts from an empty app with `-FerryFreshStart YES`.

Two names from the core are spelled differently on purpose: `DeviceEnvironment`, because `Environment` is SwiftUI's, and `EventSubscription`, because `Subscription` is Combine's.

## Fixed settings

| Setting | Value |
|---|---|
| Bundle identifier | `com.roadwaffle.ferry` (D-13) |
| Share extension, widgets | `com.roadwaffle.ferry.share`, `com.roadwaffle.ferry.widgets` |
| App group | `group.com.roadwaffle.ferry` |
| iCloud container | `iCloud.com.roadwaffle.ferry` |
| Deployment target | iOS and iPadOS 27.0 (D-14) |
| Link scheme | `ferry` |
| Background task identifiers | `com.roadwaffle.ferry.refresh`, `.sync`, `.sync.now` |

The declarations each target must carry are SPEC §19.2; `Ferry/Resources/Info.plist` says, at its top, which are declared now and which arrive with their features. The screens are SPEC §16.

## Signing and release

A simulator build needs no team and no account. To run on your own iPhone, copy `Config/Signing.xcconfig.example` to `Config/Signing.xcconfig` and put your team ID in it; the file is ignored by git and `make ios-lint` refuses a team ID anywhere else.

A TestFlight build is `make ios-release`: archive, export, upload (ARCHITECTURE §12.2). Signing is Xcode's automatic signing, authorised by an App Store Connect API key, the same on a laptop and in CI. `scripts/ios/release.sh` lists what it needs at its top and names exactly what is missing when it stops. `UNSIGNED=1 make ios-archive` proves the release build with no credentials at all, and `make ios-validate` asks App Store Connect whether it would accept the package without uploading it.

After an upload, `make ios-status` lists the ten newest builds App Store Connect holds: version, build number, when it was uploaded, and how far Apple has processed it, with `expired` beside one that has run out its 90 days. It needs the same API key and prints nothing of it. The handbook's pages are in `Ferry/Features/Handbook/Pages/`; `docs/README.md` lists them.
