# Handoff: ios-setup

The iOS screens that set Ferry up: connections, locations, vaults, Settings, the app lock,
Welcome, the handbook and Diagnostics' database section. Written 2026-12-22.

## Stop and read: a fault in the core

`core/crates/ferry-ffi/src/backends.rs:200` calls
`SmbCredentials::account_in(user, password, domain)`. The function
(`ferry-store/src/backend/smb/config.rs:53`) takes `(domain, user, password)`. Through the FFI,
therefore:

- every SMB sign-in **with an account** is refused (guest and anonymous work);
- the **password is sent to the server as the user name**, and comes back inside the error
  message (`…instead of signing in as <the password>`), which the test report shows under Details.

The app is not at fault and I did not touch the core. `SetupLiveTests.smbAndAVault` wraps this in
`withKnownIssue`; when the core is mended that test fails for having no fault, and the wrapper
comes out. Until then, do not ship SMB with accounts.

## What exists

Everything is under `apple/Ferry/`.

| Where | What |
|---|---|
| `Core/SetupCore.swift`, `VaultCore.swift`, `LiveCore+Setup/+Vaults`, `PreviewCore+Setup/+Vaults`, `PreviewSetup.swift` | The setup half of `CoreClient`, its real forwarding, and a stateful stand-in |
| `Features/Locations/SetupSession.swift` | One `@Observable` session: live lists of locations, connections and vaults, the settings store, the app lock, the sheet to show |
| `Features/Locations/SetupChrome.swift`, `SetupBridge.swift`, `SetupSheets.swift` | What is applied at the root: session, sheets, Welcome, the lock curtain, theme; Browse's `\.vaultGate` and `\.browseSetup`; "open this location in Browse" |
| `Features/Locations/PlacesView.swift`, `LocationDetailView.swift` | Manage locations: rename, space, the "in use" guard, re-pick a lost folder, add or create a vault there |
| `Features/Connections/` | Add Location (kind list), the SMB, S3 and WebDAV forms, test report, certificate sheet, Drive's client-ID screen, connection detail and edit |
| `Features/Vaults/` | Create, add existing, unlock, detail (lock, rename, lock-after, Face ID, remove), list, password strength |
| `Features/Settings/` | Settings root, Appearance, Security, Files and Transfers, the typed `SettingsStore`, About, Diagnostics |
| `Features/Diagnostics/DatabaseSection.swift` | Database check, last start, log detail, the two exports (not built) |
| `Features/AppLock/` | The lock model, the lock screen, and a window above every sheet |
| `Features/Welcome/` | First run: hello, device name, first location, done |
| `Features/Handbook/` | 13 bundled Markdown pages, a renderer, search, `HandbookLink(.vaults)` |
| `Services/Setup/` | Face ID, certificate fetch, Bonjour, folder bookmarks, the client-ID Keychain item |
| `Shared/Setup/` | `Problem`/`ProblemRow`, `SecretField`, labels and badges, `SetupPreview` |

Shared files I edited: `Features/Root/RootView.swift` (two modifiers), `Resources/Info.plist`
(`NSFaceIDUsageDescription`), `Services/KeychainSecretStore.swift` (see below),
`FerryUITests/SmokeTests.swift` (`-FerryWelcome skip`), `Resources/Localizable.xcstrings`
(regenerated).

## How to run it

```
make ios-build && make ios-test                      # everything
make ios-test ONLY=FerryTests/SetupLiveTests         # the real core against make stores-up
make ios-test ONLY=FerryUITests/SetupFlowTests       # the four flows
```

Launch arguments (debug builds; a person never sets them):

- `-FerryPreviewCore YES` (ios-browse's): the stand-in core. With it, my device services are
  stand-ins too: no Face ID prompt, no network, no Keychain.
- `-FerryPreviewScenario fresh|first-location|populated`: what the stand-in starts with.
- `-FerryWelcome show|skip`: Welcome regardless. **Any UI test over the real core on a fresh
  simulator needs `-FerryWelcome skip`**, or Welcome covers the app.
- `-FerrySheet add-connection|add-folder|create-vault[:loc]|add-vault[:loc]|places|unlock:<vault>|vault:<vault>`.

- `-FerrySettings places|vaults|security|appearance|files|handbook|vault:<id>|connection:<id>|location:<id>`:
  Settings, open on that screen.

Mind the shell when passing these to `simctl launch`: zsh does not split an unquoted variable, so
`A="-FerryPreviewCore YES"; … $A` arrives as one argument and the real core starts instead.

## For other screens

- `@Environment(SetupSession.self) private var setup` anywhere under the root: `setup.locations`,
  `.connections`, `.vaults` are live; `setup.present(.createVault(locationId: nil))` puts up a sheet;
  `setup.openRequest = locationId` opens that location in Browse.
- A vault is two locations: `vault.vault.storageLocationId` (ciphertext) and `vault.vault.locationId`
  (the inside, kind `.vault`). `setup.storageLocations` leaves the insides out.
- Create Vault makes a folder named after the vault and a location on it called
  "<name> (encrypted files)". That second location shows in Browse's list; hiding storage
  locations that hold a vault from Browse home would be tidier and is Browse's call.

## Real against the core, and not

Real (LiveCore), exercised by `SetupLiveTests` on the simulator: connection test, save, shares, remove
for SMB (guest), WebDAV and S3; device location; vault create, write, lock, wrong password, unlock,
remove on a device folder, an SMB share and a WebDAV folder; settings read and write; database
report. Creating a vault took 1.8 s and unlocking 1.7 s in a debug simulator build.

Works only as far as the app can go, with a seam that says "not built" honestly:

1. **Google Drive**: no sign-in call in the core. The screen explains D-10, keeps the user's client ID
   in the Keychain, and says sign-in arrives later. No URL scheme was added.
2. **Log export, configuration export**: buttons exist, the core has no call; they say so.
3. **Ferry PIN** as the app lock's fallback: no core call for the salted hash. Device passcode only.
4. **iCloud Drive**: not offered; Welcome says it arrives later.
5. **Syncs**: `LocationUse` counts are shown; nothing else.

Core gaps that shaped the app:

6. **A location's path cannot be changed**, and device paths are absolute. iOS changes the app
   container's path on update or restore, so "On My iPhone" and any vault in it may point at a path
   that no longer exists after a TestFlight update. **Not handled.** Needs a core call
   (`set_location_path`, or resolve Documents-relative paths at open). I have not verified on a
   device what the core does today.
7. **No bookmark resolution through the FFI**, and `LocationRecord` does not return the bookmark.
   The app keeps its own copy (`Application Support/folder-bookmarks.plist`), opens every picked
   folder at launch and holds access for the life of the process. A folder iOS reports at a new
   path is added as a new location (the detail screen explains).
8. **No certificate fetch**: done in the app with `URLSession` for the pinning prompt (SPEC §8.7).
9. **Tailscale addresses** are not reported by the environment monitor; the away address is a
   plain field.
10. A stored secret cannot be tested with an edited draft, so Test on an edit form with the password
    left alone saves first, then tests.

## Decisions worth knowing

- **Kept vault passwords are behind the owner's presence.** `KeychainSecretStore` stores
  `vault.<id>.password` with `.userPresence` access control (`WhenPasscodeSetThisDeviceOnly`); the
  core's ordinary `get` then raises the Face ID sheet, and a dismissal comes back as `Cancelled`.
  **Not exercised**: the simulator has no enrolled biometry, so "Unlock with Face ID" is hidden
  there. It needs a pass on a device before it is trusted.
- "Unlock without asking" (`unattended`) is not offered in this build.
- The lock screen is a separate `UIWindow` above alerts, so sheets and the keyboard are covered.
  The privacy screen shows whenever the scene is inactive and the lock is on.
- The app lock over the stand-in core always succeeds; on the simulator's real core it falls to
  "no passcode", which has its own exit.

## Not done

- No run on a physical device: Face ID, the Keychain access control, Bonjour's permission prompt and
  the folder picker's bookmarks are untested outside the simulator.
- The WebDAV certificate prompt was tested only against the stand-in inspector (the container
  speaks plain http).
- No VoiceOver pass by ear; labels, combined elements and identifiers are there, Dynamic Type was
  looked at only at the default size.
- Settings' sync, sharing, Git and update groups are absent with their features.
- `SymbolBadge` uses a fixed point size rather than `@ScaledMetric`.

## Surprises

- `Text + Text` is deprecated in iOS 26 and warnings are errors: interpolate instead.
- `#expect(x.contains(where: \.flag))` does not compile ("call can throw"): the macro passes the key
  path to a rethrowing call. Take the Boolean first.
- A SwiftUI `Form` makes rows lazily: XCUITest cannot find a row below the fold until it is
  scrolled to, and a `Toggle` is flipped by tapping its trailing edge, not its centre.
- Two agents in one checkout cannot both build it. I built in a private `git worktree` with my files
  laid over HEAD and `IOS_BUILD_DIR` pointed elsewhere.
