# Google Drive on Android

Merged into `android-wide` as one commit. Rules: SPEC §8.5 (On Android). Open: V-03, V-47, V-48 in ROADMAP §3.

**Nothing here has met Google, and nobody has seen these screens running.** What is proven: unit tests over the real core, and the core's own tests, against an imitation of Google.

## What exists

| Where | What |
|---|---|
| `runtime/DriveSignIns.kt` | The sign-in, from a client ID to a listed location. Lives with the process |
| `runtime/DriveReturnActivity.kt` | Where the browser comes back to. Ignores all but the answer to the sign-in under way |
| `runtime/GoogleClientId.kt`, `DriveClientInbox.kt`, `AppSignature.kt`, `DriveFault.kt` | Recognising an ID; IDs from links and shares; who signed this copy; what went wrong |
| `ui/drive/` | The wizard, its steps and console addresses (`DriveSteps.kt`), the account screen |
| `ferry-ffi/src/drive.rs` | `keep` on the draft, `resume_drive_sign_in`, and the stand-in for debug builds |

## Trying it without Google

`make android-drive-walk DEVICE=<emulator>` installs the debug build afresh and goes through all of it: the wizard, a refusal, a forged answer, Ferry ended behind the browser, a sync, Drive's trash, access taken away. Pictures land in `android/build/drive-walk/`. With `FORM=unfolded` it does so beside the sidebar. **It has never run yet, in either form.**

It needs a debug APK (`APK=<file>` saves building one), an emulator with Chrome, and no release copy of Ferry beside it: both would answer `ferry://google-client`. It sets the size of the screen itself and resets it at the end; on the folding emulator that is the unfolded screen. It does not tap the notification of a refused sign-in, but the row in Settings, which opens the same screen.

By hand: run the stand-in (`cargo run --manifest-path core/Cargo.toml -p ferry-store --features drive --example drive_stand_in`), then

```
adb -s <emulator> reverse tcp:18765 tcp:18765
adb -s <emulator> shell "run-as com.roadwaffle.ferry.debug sh -c 'mkdir -p files/support; printf http://127.0.0.1:18765 >files/support/drive-stand-in'"
```

and restart Ferry. Any made-up ID of the right shape signs in. Remove the file to go back. A release build does not have this: `make android-verify` fails if it does.

## For the owner: what is left to try

Done on 2026-12-29: an Android client for the release's package name and SHA-1, with the custom scheme on, in the project of the iPhone's client; the project is published. So Google registered the pair, and one project took both clients. The sign-in itself has **not** been tried.

With a **release build** (a debug build has another package name and key, and that client is not for it):

1. Add Location, Google Drive. Under Whose Drive choose **I have set up Drive on an iPhone or iPad**. Its SHA-1 should be the one that was registered.
2. **Paste the Client ID** of the Android client, then **Sign In to Google and Test**.
3. Google says it "hasn't verified this app": **Advanced**, then continue. If there is a tick box beside Drive, tick it.
4. It should end at **Drive connected**. If not, note the exact words on Google's page and the "Error 400: ..." line. A change to a client can take a few hours.
5. Then: browse a folder, open a Google document, a sync with Drive on one side, Sign Out and Sign In Again.

An iPhone that signed in before the project was published signs in once more too: that sign-in still ends after its 7 days.

If the pair is ever refused as already in use, look at every project of yours that names the package, a Firebase one included.

## Where the secrets are

Sealed by the Keystore in `no_backup/secrets`. Each file's name is the base64url of the secret's: `account.N.token`, `account.N.client`, `drive.sign-in` while a sign-in is under way, `app.google-client` for an ID that has not been used yet. Removing the Drive removes them.

## With the sidebar

- The wizard and the account screen are cards in a wide window: both routes are in `isTask()` in `ui/wide/Shell.kt`. Left out of it they compile and open in place of the folder.
- `driveScreens` takes a `Navigator`, and `composable` is the one of `ui.wide`. With navigation's own the screens have no close button.
- `DriveArrivals` gets the card's own stack, `shell.task.controller`. With the place's stack it would not notice an account card that is open. `ConnectionRoute` shows the account screen for a Drive, so it counts as one.
- In `MainActivity.kt`, `DriveClientInbox.take` comes before `Inbox.of`, or a shared client ID would also be saved as a text file.

Look at on a wide window: the browser coming back while the card is open; a tap beside the card during a sign-in, which ends it, as leaving does; folding with the wizard open; finishing from a card that New Sync opened, which should go back to New Sync.

## For the owner to decide: other people's phones (V-48)

Google registers a package name and SHA-1 [in one project only](https://support.google.com/firebase/answer/6401008), worldwide. Once the owner has registered the release's pair, nobody else can. Read on 2026-12-29; none was tried.

| Way | For | Against |
|---|---|---|
| **An iOS-type client on Android too.** Its address scheme would be the bundle ID | Anyone can make one; the owner's iPhone client would do | Not what Google means by it: [policy](https://developers.google.com/identity/protocols/oauth2/policies) wants the type that fits the platform. One project [says it works](https://github.com/native-shell/nsh-oauth2/issues/11). Google could stop it. Not offered anywhere in Ferry |
| **A Desktop client with a loopback address** | Anyone can make one; [Google keeps loopback for desktop apps](https://developers.google.com/identity/protocols/oauth2/resources/loopback-migration) | Also not the type for a phone; loopback is blocked for Android clients. Ferry must listen on a port while the browser is in front |
| **Ferry's own client, verified** | No setup for anybody | The full `drive` scope is restricted: verification and a yearly security assessment, by an outside assessor and paid for. Google can withdraw it for all (D-10) |
| **Ferry's own client, unverified** | No setup | 100 users over its lifetime, a warning at each sign-in, one switch for all |
| **`drive.file` only, with Ferry's own client** | No assessment | Sees only files Ferry made: not an existing Drive |
| **Each person signs their own copy** | Within the rules | They must build and sign Ferry themselves, and lose updates from GitHub |

Google's own Play services sign-in needs the same registration, so it changes nothing.

## Not built, and what surprised

- No QR scanner: it needs the camera permission. The phone's camera opens the link instead.
- A Google document or a shortcut offers Open in Browser, Rename, Delete and Favorites. The core's queue refuses to carry one, within one Drive too (`uncarriable`).
- The iPhone app says neither "Drive's trash" when deleting nor opens Google documents. Android does; SPEC §8.5 asks for the link.
- Google cannot check the SHA-1 in a browser sign-in. A wrong one shows only as a client that cannot be registered, not as a failed sign-in.
