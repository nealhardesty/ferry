# Handoff: ios-setup

The iOS screens that set Ferry up: connections, locations, vaults, Settings, the app lock,
Welcome, the handbook and Diagnostics' database section. Written 2026-12-22.

## Round 2 (2026-12-22): what changed

- **SMB with an account works.** The core fault this file used to open with
  (`account_in` called with its arguments in the wrong order) was mended in `6a8b001`;
  `SetupLiveTests.smbAndAVault` runs unwrapped and passes against the Samba container.
- **Google Drive signs in** (below).
- **Picked folders' bookmarks live in the core**; the app's private copy is gone (below).
- **Test on an edit form saves nothing** (`test_connection_edit`).
- **The certificate for the pinning sheet comes from the core** (`fetch_certificate`).
- **Browse can tell which locations only hold a vault's encrypted files** (below).

## What exists

Everything is under `apple/Ferry/`.

| Where | What |
|---|---|
| `Core/SetupCore.swift`, `VaultCore.swift`, `LiveCore+Setup/+Vaults`, `PreviewCore+Setup/+Vaults`, `PreviewSetup.swift` | The setup half of `CoreClient`, its real forwarding, and a stateful stand-in |
| `Features/Locations/SetupSession.swift` | One `@Observable` session: live lists of locations, connections and vaults, the settings store, the app lock, the sheet to show |
| `Features/Locations/SetupChrome.swift`, `SetupBridge.swift`, `SetupSheets.swift` | What is applied at the root: session, sheets, Welcome, the lock curtain, theme; Browse's `\.vaultGate` and `\.browseSetup`; "open this location in Browse" |
| `Features/Locations/PlacesView.swift`, `LocationDetailView.swift` | Manage locations: rename, space, the "in use" guard, re-pick a lost folder, add or create a vault there |
| `Features/Connections/` | Add Location (kind list), the SMB, S3 and WebDAV forms, test report, certificate sheet, Drive sign-in (`DriveSignInModel`, `DriveSetupView`, `DriveAccountSection`), connection detail and edit |
| `Features/Vaults/` | Create, add existing, unlock, detail (lock, rename, lock-after, Face ID, remove), list, password strength |
| `Features/Settings/` | Settings root, Appearance, Security, Files and Transfers, the typed `SettingsStore`, About, Diagnostics |
| `Features/Diagnostics/DatabaseSection.swift` | Database check, last start, log detail, the two exports (not built) |
| `Features/AppLock/` | The lock model, the lock screen, and a window above every sheet |
| `Features/Welcome/` | First run: hello, device name, first location, done |
| `Features/Handbook/` | 13 bundled Markdown pages, a renderer, search, `HandbookLink(.vaults)` |
| `Services/Setup/` | Face ID, the certificate as the pinning sheet shows it, Bonjour, folder access, the browser sign-in sheet (`WebSignIn`), the client-ID Keychain item |
| `Shared/Setup/` | `Problem`/`ProblemRow`, `SecretField`, labels and badges, `SetupPreview`, `VaultStorage` |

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

### Hiding the location that only holds a vault's encrypted files (for ios-browse)

Create Vault makes a folder named after the vault and a location on it called
"<name> (encrypted files)". That location is ciphertext; it does not belong in a list of places.
To leave it out:

```swift
// Under the root, live:
@Environment(SetupSession.self) private var setup
locations.filter { !setup.hiddenStorageLocations.contains($0.id) }

// Anywhere else (a model, the destination picker), from the core alone:
let hidden = await VaultStorage.hidden(core: core, vaults: try await core.vaults())
```

Both give a `Set<Int64>` of location IDs: **made by Create Vault, and still holding a vault.**
The rule is deliberately narrow:

- A location the user added themselves is never hidden, even with a vault at its top (the vault
  was put in a place that was theirs first; `vault.isStored(in: location.id)` tells you if you
  want a badge instead).
- When the vault is removed from Ferry the location shows again, so the encrypted files can be
  found and are not orphaned out of sight.
- It does not go by the name; renaming either location changes nothing.

The list is kept by the core as the app's own setting `app.vault_storage_locations` (a JSON array
of location IDs), so it survives restarts and Android can keep the same key. Vaults created
before this round are not in it: their storage locations still show. I did not touch Browse.

## Real against the core, and not

Real (LiveCore), exercised by `SetupLiveTests` on the simulator: connection test, save, shares, remove
for SMB (guest), WebDAV and S3; device location; vault create, write, lock, wrong password, unlock,
remove on a device folder, an SMB share and a WebDAV folder; settings read and write; database
report. Creating a vault took 1.8 s and unlocking 1.7 s in a debug simulator build.

Also real since round 2: SMB with an account; Test on an edit with the stored password; a picked
folder followed to a new path (`movedFolder`); the app container moving under "On My iPhone"
(`movedContainer`, two real cores started over a folder moved between them); a server with a
certificate of its own (`selfSignedCertificate`, see below).

### Google Drive (SPEC §8.5, D-10)

Add Location → Google Drive: the screen gives the four steps, takes the client ID and signs in.
`DriveSignInModel` calls `begin_drive_sign_in` (redirect `ReversedClientId`), opens the address in
`ASWebAuthenticationSession` with `callback: .customScheme(callback_scheme)`, and hands the
address it came back to to `complete_drive_sign_in`. Then it makes the connection
(`ConnectionDraft.accountId`) and a location at the top of the Drive, and the sheet closes.

- **No Info.plist entry and no URL scheme in the project.** The scheme is the reversed client ID,
  given to the session at run time. Nothing about anyone's client is in the repository.
- **The client ID** is typed by the user, handed to the core, and kept by the core in the Keychain
  with the account. The app's own Keychain copy (`google.client-id`) exists only between typing
  and a successful sign-in, so a failed try need not be typed again; it is deleted on success. It
  is never logged; previews and tests use `1234567890-abcdefghijklmnop.apps.googleusercontent.com`,
  which is the shape of an ID and nobody's.
- **Needs sign-in again:** Settings → the connection → "Google account" asks
  `drive_needs_sign_in` when opened (unreachable is not a refusal), shows "Google no longer accepts
  this sign-in", and **Sign In Again** runs the same flow with `account_id` and an empty client ID.
  Connections, locations and syncs are untouched. The Add screen lists known accounts with the
  same button.
- **Sign Out** calls `drive_sign_out`; if Google could not be told, it says so and says the
  sign-in was forgotten here anyway.
- Closing the browser sheet is not an error and says nothing; declining on Google's page says
  "Access was not given".

**Proven only against `PreviewCore`** (`SetupDriveTests`, 4 tests, and the UI flow
`SetupFlowTests.testSigningInToGoogleDrive` with a stand-in browser sheet that approves at once).
`SystemWebSignIn` (the real `ASWebAuthenticationSession`) has never been run: it needs a person.

**To try it for real**, on a simulator or a device, with the real core (no `-FerryPreviewCore`):

1. console.cloud.google.com → make a project → APIs & Services → enable **Google Drive API**.
2. OAuth consent screen: External; add your own address; **Publish app** ("In production").
   Left in "Testing", Google ends the sign-in after 7 days.
3. Credentials → Create credentials → OAuth client ID → Application type **iOS** → Bundle ID
   `com.roadwaffle.ferry`. Copy the client ID (`….apps.googleusercontent.com`).
4. In Ferry: Browse → Add Location → Google Drive → paste the ID → **Sign In to Google**. Approve
   on Google's page, past the "Google hasn't verified this app" warning (Advanced → Go to …).
5. Expect: the sheet closes and "Google Drive" opens in Browse. Settings → Places → the
   connection shows the account's address and storage.
6. To see needs-sign-in: remove Ferry's access at myaccount.google.com/permissions, then open the
   connection in Settings. Expect "Google no longer accepts this sign-in" and **Sign In Again**.

Things a first real run should watch for, since nothing here could check them: that iOS accepts
the reversed client ID as a callback scheme without an Info.plist entry (documented for
`ASWebAuthenticationSession`, untried here); that Google's iOS client type accepts the redirect
the core builds; and what the Drive backend reports for a Test.

### Picked folders (SPEC §19.6)

The core stores each picked folder's bookmark (`LocationDraft.bookmark`, `location_bookmark`).
At launch `SetupSession.reopenFolders()` reads each device location's bookmark, resolves it,
starts access (held for the life of the process), and tells the core what changed with
`update_location_bookmark`: a fresh bookmark for a stale one, a new path for a folder iOS moved.
A bookmark that will not resolve marks the location lost; picking the folder again updates **the
same location** (bookmark and path), where it used to add a second one.
`Application Support/folder-bookmarks.plist`, the app's old private copy, is deleted at launch.
There was no migration to do for real users: no build has shipped.

`SystemDeviceFolders` itself (real security-scoped bookmarks) is still unexercised: the simulator's
tests use `PreviewDeviceFolders`, whose bookmark is the path's bytes, over the real core.

### Certificates (SPEC §8.7)

Test runs first. When the report's failure is "certificate is not trusted" and nothing is pinned,
the form calls `fetch_certificate` and shows the fingerprint; accepting pins it and tests again.
The app no longer opens a connection of its own, and no longer needs to know whether the system
trusts the certificate: the core's own verdict decides. The match is on the failure's message
(`FerryError.isUntrustedCertificate`: kind `Permission`, message containing "certificate is not
trusted"), because the core gives that failure no code of its own. **A code such as
`store.tls.untrusted` would be sturdier**; if the wording in `ferry-store/src/backend/net/mod.rs`
changes, the sheet silently stops appearing and `selfSignedCertificate` fails.

`selfSignedCertificate` needs an https server with a self-made certificate on 127.0.0.1:18443 and
skips loudly without one. No container provides it; I ran it against:

```
openssl req -x509 -newkey rsa:2048 -nodes -keyout key.pem -out cert.pem -days 30 -subj /CN=ferry-test.local
python3 -c 'import http.server,ssl;h=http.server.HTTPServer(("127.0.0.1",18443),http.server.SimpleHTTPRequestHandler);c=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);c.load_cert_chain("cert.pem","key.pem");h.socket=c.wrap_socket(h.socket,server_side=True);h.serve_forever()'
```

A WebDAV container with TLS in `make stores-up` would make this permanent (not mine to add).

### Still seams that say "not built"

1. **Log export**: the button exists, the core has no call; it says so. (The configuration export became
   Settings › Backup: [ios-backup.md](ios-backup.md).)
2. **Ferry PIN** as the app lock's fallback: no core call for the salted hash. Device passcode only.
3. **iCloud Drive**: not offered; Welcome says it arrives later.
4. **Tailscale addresses** are not reported by the environment monitor; the away address is a
   plain field.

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
- Google Drive has never signed in to Google (see above).
- A pinned certificate was proven to get past the handshake, not to carry a WebDAV session: the
  test server is a plain file server.
- `api.md` asks the apps to call `set_utc_offset_minutes` and `run_due(true)` at launch. I did
  not: `LiveCore.start` is not mine and it belongs with syncs.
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
- `make stores-up` runs a second Samba on 11446 (SMB 2.1). A test that wants "a port nothing
  listens on" must not pick the next one up.
- An actor (`LiveCore`) cannot satisfy a synchronous protocol requirement: every `SetupCore`
  call is `async`, even the two the core exports as plain functions.
- `ASPresentationAnchor()` is deprecated in iOS 26: the anchor is found before the session starts.
- Two agents in one checkout cannot both build it. I built in a private `git worktree` with my files
  laid over HEAD and `IOS_BUILD_DIR` pointed elsewhere.
