# Your own Google client ID

Ferry signs in to Google Drive with a client ID that **you** create and own (SPEC decision D-10). It takes about ten minutes, once.

> **State of this guide.** Corrected on 2026-12-22 against Google's documentation and the owner's first pass through the console; step 6 was brought in step with the app's screens on 2026-12-24. The storage code behind it exists and is tested without Google (ARCHITECTURE §7.5), and the app's sign-in screens exist. **No sign-in has yet been completed with Ferry on a phone**, so the parts only a device can settle are still open (V-03 in ROADMAP §3), and Google renames its screens often. Where this guide and the console disagree, the console is right; please open an issue.

## Why Ferry asks you to do this

Reading and writing an existing Drive needs a permission Google classes as *restricted*. An app that asks for it on behalf of the public must pass a yearly security assessment, which is out of proportion for a personal project, and which can be withdrawn: one of the apps Ferry learned from lost Google Drive for most of a year that way.

A client ID you own has none of those problems. Nobody can switch it off for you, and nothing is shared with other users of Ferry. The price is this one-time setup and a warning screen during sign-in that says the app is unverified. The app in question is yours.

| | Your own client ID | A shared one (not offered) |
|---|---|---|
| Setup | Ten minutes, once | None |
| Sign-in expiry | Never, once published | Every 7 days in testing mode |
| Can be revoked for everyone | No | Yes |
| Warning during sign-in | "Google hasn't verified this app" | None, after assessment |
| Users | Up to 100 (or only you, in Personal mode) | Unlimited |

## What you will create

One Google Cloud project holding a consent screen and one OAuth client per platform you use. Use a fresh project for Ferry: the audience choice in step 3 covers every client in the project, and one of its options cannot be undone.

| Platform | Client type | Identified by |
|---|---|---|
| iPhone and iPad | iOS | Bundle ID `com.roadwaffle.ferry` |
| Android | Android | Package name `com.roadwaffle.ferry` and the fingerprint of the certificate that signed your copy of Ferry |
| The command line (developers only) | Desktop | Nothing; see [A client for the command line](#a-client-for-the-command-line) |

**A client ID is not a password**, but it is yours. Ferry keeps it in the Keychain or Keystore. It is never written to Ferry's database, logs or exports, and it must never be committed to this repository (SPEC §25).

## Steps

### 1. Create a project

1. Open the [Google Cloud console](https://console.cloud.google.com/) and sign in with the Google account whose Drive you want to reach.
2. Create a new project. Any name will do; "Ferry" is fine.

### 2. Enable the Drive API

1. In the project, open **APIs & Services**, then **Library**.
2. Find **Google Drive API** and enable it.

### 3. Configure the consent screen

Google calls this area **Google Auth Platform**. It has several pages: **Branding**, **Audience**, **Clients**, **Data Access** and **Verification Center**. The first visit runs a short setup that asks for the first two.

1. **App name and support email.** Any name; your own address. Nobody else will see this screen.
2. **Audience.** Choose one:

   | Audience | Choose it when | What follows |
   |---|---|---|
   | **Personal** | Only you, with the Google account that owns this project, will ever sign in | Nothing to publish or verify, no warning screen, no weekly expiry. **It cannot be changed later**, and any other account is refused (`client_user_mismatch`). Google may offer it during setup or at `console.cloud.google.com/auth/overview/personal`; if you are not offered it, use External |
   | **External** | A second account will sign in (a partner's, a work account), or Personal is not offered | Step 4 is required |
   | **Internal** | You use a Google Workspace domain and want it limited to that domain | Nothing to publish; only accounts in the domain can sign in |

3. **Data Access.** Add the scope `https://www.googleapis.com/auth/drive`. Google lists it as *restricted*. That is expected.

Personal mode is new, and this guide's account of it comes from Google's help pages, not from a sign-in with Ferry. If it misbehaves, make a new project and choose External.

### 4. Publish it (External only)

This is the step that is easy to miss, and the one that matters.

1. Open **Branding** and fill in an **application home page** and a **privacy policy** address. Google refuses to publish without them. They are shown to nobody but you; a page you control is enough, and the address of Ferry's repository will do for both.
2. Open **Audience** and change the publishing status from **Testing** to **In production**.
3. Google will say the app needs verification. **You do not need to submit it.** Leave it unverified.

Left in testing, your sign-in expires every 7 days. Published and unverified, it does not expire; sign-in shows a warning to click through, and the client is limited to 100 users over its lifetime, which for a personal client ID is 99 more than needed.

### 5. Create the client

1. Open **Clients** (older consoles: **Credentials**), and create an **OAuth client ID**.
2. For an iPhone or iPad: choose **iOS**, and enter the bundle ID `com.roadwaffle.ferry`.
3. For Android: choose **Android**, and enter the package name `com.roadwaffle.ferry` and the fingerprint of the signing certificate, in the form the console asks for. For a release downloaded from GitHub, the README publishes the certificate's fingerprints. Then open the client's advanced settings and enable the **custom URI scheme**.
4. Copy the client ID. It looks like a long number, a hyphen, a string of letters and digits, and `.apps.googleusercontent.com`.

### 6. Give it to Ferry

1. In Ferry, choose **Add Location**, then **Google Drive**, and paste the client ID into the **Client ID** field. Ferry refuses anything that does not end in `.apps.googleusercontent.com`.
2. Tap **Sign In to Google**. A browser sheet opens with Google's own page.
3. Google shows **"Google hasn't verified this app"** (not in Personal mode). Choose **Advanced**, then continue to the app. This warning is about the client you just made.
4. Approve access to Drive. If the page shows a tick box beside the Drive permission, **tick it**: Google lets you continue without it, and Ferry then has a sign-in that can do nothing and will say so.
5. Back in Ferry the account is listed as signed in. Choose **Add Its Drive as a Location** if Ferry has not already done so.

The same screen lists signed-in accounts afterwards. If Google later stops accepting the sign-in, the connection says **Needs sign-in**: open it under Settings, Locations, and choose **Sign In Again**. **Sign Out** forgets the sign-in on this device and leaves the Drive untouched.

## If it does not work

| Symptom | Likely cause |
|---|---|
| Sign-in works, then stops after a week | The consent screen is still in **Testing**. Publish it (step 4) |
| "Access blocked" or "invalid request" before the consent screen | The bundle ID or package name on the client does not match `com.roadwaffle.ferry`, or on Android the fingerprint is not the one that signed your copy |
| "Custom URI scheme is not enabled" on Android | Step 5.3: enable it in the client's advanced settings |
| The scope is refused | The Drive API is not enabled for the project (step 2) |
| "Ferry was not given access to Drive" after signing in | The Drive box on the consent page was left unticked. Sign in again and tick it |
| `client_user_mismatch` | The project is in Personal mode and you signed in with a different account from the one that owns it |
| Publish is greyed out or refused | Branding lacks a home page or privacy policy address (step 4.1) |
| Sign-in stopped working after months of not using Ferry | Google drops a sign-in unused for six months. Sign in again |

The core can also sign in with a **Desktop**-type client and its optional client secret, which is how the command-line tool does it (below). The app has no field for a client secret and offers only the iOS-type client today.

## A client for the command line

*For people working on Ferry. Skip this if you only use the app.*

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
