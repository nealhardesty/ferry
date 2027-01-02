# Your own Google client ID

Ferry signs in to Google Drive with a client ID that **you** create and own (SPEC decision D-10). The app walks you through it: **Add Location**, **Google Drive** opens a wizard in which every step is one button that opens the right page of Google's, with what to choose there in a line or two, and at the end Ferry takes the client ID itself and tests it. The short way is about three minutes. It is free.

This page says the same thing at more length, for doing it on a computer, and for when Google has moved something.

> **State of this guide.** Rewritten on 2026-12-27 with the wizard. Every address and every name of a button below was read from Google's documentation on that date. **None of it was done signed in to Google while this was written, and no sign-in has yet been completed with Ferry on a phone** (V-03 in ROADMAP §3). In particular, nobody has yet seen whether Personal mode grants the Drive permission Ferry asks for. Google renames its screens often. Where this guide and the console are different, the console is right; please report it on GitHub.

## Why Ferry asks you to do this

Reading and writing an existing Drive needs a permission Google classes as *restricted*. An app that asks for it on behalf of the public must be verified by Google and pass a yearly security assessment, which is out of proportion for a personal project, and which can be withdrawn: one of the apps Ferry learned from lost Google Drive for most of a year that way.

A client ID you own has none of those problems. Nobody can switch it off for you, and nothing is shared with other users of Ferry.

Ferry cannot do this part for you, and says so: Google offers no way for an app to create a client, and it refuses to show its sign-in inside an app's own web view, so the pages open in your browser and you press the buttons.

| | Your own client ID | A shared one (not offered) |
|---|---|---|
| Setup | About three minutes, once (longer for more than one account) | None |
| Sign-in expiry | Never in Personal mode, or once published | Every 7 days in testing mode |
| Can be revoked for everyone | No | Yes |
| Warning during sign-in | None in Personal mode; otherwise "Google hasn't verified this app" | None, after assessment |
| Users | Only you in Personal mode; otherwise up to 100 | Unlimited |

**A client ID is not a password**, but it is yours. Ferry keeps it in the Keychain or Keystore. It is never written to Ferry's database, logs, diagnostic report or exports, and it must never be committed to this repository (SPEC §25).

## Which way

| | Only my own Drive | More than one account |
|---|---|---|
| Who can sign in | The Google account that makes the client, and no other | Any account (up to 100) |
| Steps at Google | 2 | 6 |
| Anything to publish | No | Yes, or the sign-in expires every 7 days |
| Can be changed later | **No.** Make a second project for the other way | Yes |

The wizard starts on the first. Choose the second there if a second account's Drive is wanted (a partner's, a work account), or if Google does not offer you Personal mode.

## Only my own Drive: two steps

Google calls this **Personal mode**.

### 1. Make the client

Open <https://console.cloud.google.com/auth/overview/personal>, signed in with the Google account whose Drive you want.

1. Choose a project, or let Google make one.
2. **Application type**: **iOS**.
3. **Bundle ID**: `com.roadwaffle.ferry`. Leave **App Store ID** and **Team ID** empty.
4. Accept the terms and continue. Google shows the **client ID**, and offers it as a file (**Download plist**).

For an Android phone, make the client as in [Ferry on Android](#ferry-on-android) instead.

### 2. Switch on the Drive API

Open [the Drive API's page in the console](https://console.cloud.google.com/flows/enableapi?apiid=drive.googleapis.com). Check that the project named at the top is the one from step 1, press **Next**, then **Enable**.

Then go to [Give it to Ferry](#give-it-to-ferry).

## More than one account: six steps

Use a fresh project for Ferry: the audience covers every client in the project.

### 1. Make a project

Open <https://console.cloud.google.com/projectcreate>. Any name will do; "Ferry" is fine. **Create**.

### 2. Switch on the Drive API

Open [the Drive API's page in the console](https://console.cloud.google.com/flows/enableapi?apiid=drive.googleapis.com). Check that the project named at the top is the new one, press **Next**, then **Enable**.

### 3. Set up the sign-in screen

Open <https://console.developers.google.com/auth/branding> and press **Get started**.

1. **App name**: Ferry. **User support email**: your own address. Nobody else will see this screen.
2. **Audience**: **External**. (**Internal** exists for a Google Workspace domain and limits sign-in to that domain; nothing then needs publishing.)
3. **Contact information**: your own address.
4. Agree, **Continue**, **Create**.

### 4. Add the Drive permission

Open <https://console.developers.google.com/auth/scopes>. **Add or remove scopes**, add `https://www.googleapis.com/auth/drive`, **Update**, **Save**. Google lists it as *restricted*. That is expected.

### 5. Publish it

This is the step that is easy to miss, and the one that matters. **Left in "Testing", the sign-in expires every 7 days**, and only accounts listed under Test users can sign in at all.

Open <https://console.developers.google.com/auth/audience> and press **Publish app**, so that the status reads **In production**. Google will say the app needs verification. **You do not need to submit it.** Leave it unverified: the sign-in then does not expire, shows a warning to click through, and the client is limited to 100 users over its lifetime.

**Publish app** cannot be pressed until the Branding page has an **application home page** and a **privacy policy** address, and saving those needs their domain under **Authorized domains** (seen on 2026-12-29). They are shown to nobody but you; the address of Ferry's repository will do for both, with `github.com` as the domain.

A sign-in made while the project was still in Testing ends after its 7 days all the same: sign in **once more** after publishing.

### 6. Make the client

Open <https://console.cloud.google.com/auth/clients/create>.

1. **Application type**: **iOS**. Any name.
2. **Bundle ID**: `com.roadwaffle.ferry`. Leave **App Store ID** and **Team ID** empty.
3. **Create**. Google shows the **client ID**, and offers it as a file (**Download plist**).

For an Android phone, make the client as in [Ferry on Android](#ferry-on-android) instead.

## Ferry on Android

> **State of this part.** Written on 2026-12-29 from Google's documentation. No sign-in from Ferry on Android has met Google yet (V-03, V-47 in ROADMAP §3).

Google wants a client of its own for each kind of device. **A client ID made for an iPhone is not for an Android phone**, and the wizard does not take one. The project is the same one: if you have set up Drive on an iPhone or iPad, only the two steps below are left.

### 1. Make the Android client

On the page of the way you chose (**Make the client** above; for a project that is there already, <https://console.cloud.google.com/auth/clients/create>):

1. **Application type**: **Android**.
2. **Package name**: `com.roadwaffle.ferry`.
3. **SHA-1 certificate fingerprint**: the one Ferry's wizard shows, with a Copy button. It is read from the copy of Ferry on your phone. The README publishes the *SHA-256* of the same certificate, which is another number and not the one Google's page takes.
4. Create it. Google shows the **client ID**.

A copy of Ferry you built yourself is signed with another key, and a debug build has another package name too. The wizard says so, and shows the values of the copy that is running.

### 2. Let the browser come back to Ferry

Open <https://console.developers.google.com/auth/clients>, open the client, and under **Advanced settings** switch on **Enable custom URI scheme**. Google asks once more, and calls it not recommended for Android clients: confirm. (It would rather have apps sign in through Google Play services; Ferry uses your browser, which needs this.) **Save**. It is off in every new Android client, and there is no switch for it while the client is being made (seen on 2026-12-29); without it Google refuses the sign-in with "Custom URI scheme is not enabled for your Android client". Google says a change can take from five minutes to a few hours.

### If Google says they are already in use

Google takes one pair of package name and fingerprint **in one project only, in the whole world**. Every phone with the same release of Ferry has the same pair. So for each release certificate one person can register it, and nobody else.

- If it was you, find the project that has it (a Firebase project counts), and use its Android client or delete it.
- If it was somebody else, Ferry cannot connect to Google Drive on that phone for now. How other people's phones are to get Google Drive is not decided (V-48 in ROADMAP §3).

## Give it to Ferry

A client ID looks like a long number, a hyphen, a string of letters and digits, and `.apps.googleusercontent.com`. Nobody should have to type one. Ferry takes it by whichever of these is nearest, and recognizes it inside whatever comes with it:

| You have | Do this |
|---|---|
| The ID copied on the phone | In the wizard, **Paste**. A whole copied line is fine; so is the "iOS URL scheme" (`com.googleusercontent.apps.…`), which is the same ID backwards |
| The file Google offers (**Download plist**) on the phone | In the wizard, **Choose the File…**; or in the Files app, share it and choose **Ferry** or **Save to Ferry**: the wizard opens with the ID in it |
| The ID on a computer | Open [`google-client-link.html`](google-client-link.html) from this folder in a browser and paste the ID. It draws a QR code and a link. In the wizard, **Scan a QR Code**; or point the iPhone's Camera at the code and tap the link; or send yourself the link and tap it on the phone |
| Nothing else works | Type it into the **Client ID** field |

On Android there is no **Scan a QR Code** in Ferry, which would need the camera: point the phone's own camera at the code, or use the link.

The page is one file that loads nothing and sends nothing; it works with the network off. The link it makes is `ferry://google-client?id=<your client ID>`. Opening one only opens the wizard with the ID shown: nothing is saved or signed in until you say so.

Ferry shows the ID with its middle hidden and the project number whole, so that you can tell it is the right one with someone looking over your shoulder.

## Sign in and test

1. Tap **Sign In to Google and Test**. A browser sheet opens with Google's own page.
2. Outside Personal mode Google shows **"Google hasn't verified this app"**. Choose Advanced, then continue to the app. This warning is about the client you just made.
3. Approve access to Drive. If the page shows a tick box beside the Drive permission, **tick it**: Google lets you continue without it, and Ferry then has a sign-in that can do nothing and will say so.
4. Ferry adds the Drive as a location and lists its top folder. **Drive connected**, with how many things it saw, is the end.

If something is wrong, Ferry says which thing as far as Google tells it, and offers to go back to the step that mends it. When Google refuses on its own page, Ferry is told only that the sheet was closed; the wizard then lists what those pages say and what each means.

The same screen lists signed-in accounts afterwards. If Google later stops accepting the sign-in, the connection says **Needs sign-in**: open it under Settings, Locations, and choose **Sign In Again**. **Sign Out…** removes the sign-in from this device and leaves the Drive untouched.

## If it does not work

| What you see | Cause | Mend |
|---|---|---|
| Sign-in works, then stops after a week | The sign-in screen is still in **Testing** | Publish it (step 5 of the long way), then sign in once more |
| "Access blocked: … has not completed the Google verification process" | In **Testing**, and this account is not a test user | Publish it, or add the account under Audience, **Test users** |
| "Error 400: redirect_uri_mismatch" or "invalid_request" before the consent page | The client is not of type iOS, or its bundle ID is not `com.roadwaffle.ferry`; on Android, the fingerprint is not the one that signed your copy | Make a new client with both right |
| "Error 401: invalid_client" or "deleted_client" | Google does not know the ID: cut short, or the client was deleted. Google deletes a client unused for six months | Copy it again, whole; or restore the client within 30 days |
| `client_user_mismatch` | Personal mode, and another account than its owner signed in | Sign in with the account that made it |
| `org_internal` | The audience is Internal | Sign in with an account of that organization |
| "Custom URI scheme is not enabled for your Android client" | The switch in the client's advanced settings is off, or was switched on too recently | [Switch it on](#2-let-the-browser-come-back-to-ferry); wait up to a few hours |
| The package name and fingerprint are already in use, on Android | One project in the world can hold them | [If Google says they are already in use](#if-google-says-they-are-already-in-use) |
| "You are signed in, but the Drive API is not switched on" | The project has not enabled the Drive API | The step "Switch on the Drive API"; wait a minute; test again |
| "Ferry was not given access to Drive" | The Drive box on the consent page was left unticked | Sign in again and tick it |
| Publish is grayed out or refused | Branding lacks a home page, a privacy policy address, or their domain under Authorized domains | Step 5 of the long way |
| Sign-in stopped working after months of not using Ferry | Google drops a sign-in unused for six months | Sign in again |

The wording of Google's pages in the second, third and fourth rows is as other people have reported it, not as Google documents it.

The core can also sign in with a **Desktop**-type client and its optional client secret, which is how the command-line tool does it (below). The app has no field for a client secret: it takes an iOS-type client on an iPhone or iPad and an Android-type client on an Android phone.

## A client for the command line

*For `ferry` in a terminal and for people working on Ferry. Skip this if you only use the app.*

For `ferry drive login` do steps 1 and 2, and then give what you copied once, for this one command: `FERRY_GOOGLE_CLIENT_ID=… FERRY_GOOGLE_CLIENT_SECRET=… ferry drive login`. Ferry keeps both with the sign-in. The rest is for the tests.

`make test-drive` runs the Drive tests against Google itself, and `make drive-login` signs a test account in for it from a terminal: it opens your browser and waits on `127.0.0.1` for Google's answer. Google allows that loopback address **only for Desktop-type clients**, so the iOS client above cannot be used and a second client is needed.

1. In the same project, open **Clients**, create an **OAuth client ID** and choose **Desktop app**. Any name.
2. Copy its client ID, and its client secret if the console shows one. (For a Desktop client Google documents the secret as optional and says it is not treated as a secret. Ferry sends it only if you supply it.)
3. Put them in `~/.config/ferry/dev.env`, which is outside the repository:

   ```
   FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID=…apps.googleusercontent.com
   FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET=…
   ```

4. Run `make drive-login` and sign in with **a Google account kept for testing**, never one whose files matter. In Personal mode that must be the account that owns the project; with an External audience still in Testing, add the test account under **Audience**, **Test users**, and expect to sign in again every 7 days.
5. Run `make test-drive`.

The refresh token is kept in `~/.config/ferry/test-drive.token`, readable only by you. Delete that file, or remove the app under **Third-party apps with account access**, to sign out. Neither value is ever printed, and neither may be committed (SPEC §25).

`make test-drive` creates one folder at the top of the test account's My Drive, named `ferry-test-drive-<time>`, works only inside it, and moves it to Drive's trash when it finishes. It uploads about 25 MB. With the client ID or the sign-in missing it tests nothing and says which is missing.

## What Ferry can do with it

Everything in your Drive that you could do yourself: list, read, write, rename, and move to Drive's trash. Ferry never deletes from Drive permanently; a file it removes goes to Drive's own trash, which Google empties after 30 days (SPEC §8.5).

To withdraw access, remove Ferry under **Third-party apps with account access** in your Google account, or delete the client in the Cloud console.
