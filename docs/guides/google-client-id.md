# Your own Google client ID

Ferry signs in to Google Drive with a client ID that **you** create and own (SPEC decision D-10). It takes about ten minutes, once.

> **State of this guide.** It is a draft. It follows the approach researched for the design proposal (rclone's documented method, and Google's rules for restricted scopes) and has **not** been walked through against Google's console or with Ferry, whose Drive support does not exist yet. The outline is dependable; the names of Google's screens change often and may not match. Open question V-03 in ROADMAP §3 covers the parts that only a device can settle. This guide is corrected when phase 1 first signs in.

## Why Ferry asks you to do this

Reading and writing an existing Drive needs a permission Google classes as *restricted*. An app that asks for it on behalf of the public must pass a yearly security assessment, which is out of proportion for a personal project, and which can be withdrawn: one of the apps Ferry learned from lost Google Drive for most of a year that way.

A client ID you own has none of those problems. Nobody can switch it off for you, and nothing is shared with other users of Ferry. The price is this one-time setup and a warning screen during sign-in that says the app is unverified. The app in question is yours.

| | Your own client ID | A shared one (not offered) |
|---|---|---|
| Setup | Ten minutes, once | None |
| Sign-in expiry | Never, once published | Every 7 days in testing mode |
| Can be revoked for everyone | No | Yes |
| Warning during sign-in | "Google hasn't verified this app" | None, after assessment |
| Users | Up to 100 | Unlimited |

## What you will create

One Google Cloud project holding a consent screen and one OAuth client per platform you use.

| Platform | Client type | Identified by |
|---|---|---|
| iPhone and iPad | iOS | Bundle ID `com.roadwaffle.ferry` |
| Android | Android | Package name `com.roadwaffle.ferry` and the fingerprint of the certificate that signed your copy of Ferry |

**A client ID is not a password**, but it is yours. Ferry keeps it in the Keychain or Keystore. It is never written to Ferry's database, logs or exports, and it must never be committed to this repository (SPEC §25).

## Steps

### 1. Create a project

1. Open the [Google Cloud console](https://console.cloud.google.com/) and sign in with the Google account whose Drive you want to reach.
2. Create a new project. Any name will do; "Ferry" is fine.

### 2. Enable the Drive API

1. In the project, open **APIs & Services**, then **Library**.
2. Find **Google Drive API** and enable it.

### 3. Configure the consent screen

1. Open **APIs & Services**, then the OAuth consent screen (Google has also called this area **Google Auth Platform**).
2. Choose **External** as the user type, unless you use a Google Workspace domain and want it limited to that domain.
3. Fill in an app name and your own email address where asked. Nobody else will see this screen.
4. Under scopes (or **Data access**), add the Drive scope: `https://www.googleapis.com/auth/drive`.

### 4. Publish it

This is the step that is easy to miss, and the one that matters.

1. On the consent screen's audience or publishing page, change the status from **Testing** to **In production**.
2. Google will say the app needs verification. **You do not need to submit it.** Leave it unverified.

Left in testing, your sign-in expires every 7 days. Published and unverified, it does not expire; sign-in shows a warning to click through, and the client is limited to 100 users, which for a personal client ID is 99 more than needed.

### 5. Create the client

1. Open **Credentials** (or **Clients**), and create an **OAuth client ID**.
2. For an iPhone or iPad: choose **iOS**, and enter the bundle ID `com.roadwaffle.ferry`.
3. For Android: choose **Android**, and enter the package name `com.roadwaffle.ferry` and the fingerprint of the signing certificate, in the form the console asks for. For a release downloaded from GitHub, the README publishes the certificate's fingerprints. Then open the client's advanced settings and enable the **custom URI scheme**.
4. Copy the client ID. It looks like a long number, a hyphen, a string of letters and digits, and `.apps.googleusercontent.com`.

### 6. Give it to Ferry

1. In Ferry, open **Settings**, then **Accounts**, then **Google client ID**, and paste it.
2. Add a Google Drive connection. A browser sheet opens.
3. Google shows **"Google hasn't verified this app"**. Choose **Advanced**, then continue to the app. This warning is about the client you just made.
4. Approve access to Drive.

## If it does not work

| Symptom | Likely cause |
|---|---|
| Sign-in works, then stops after a week | The consent screen is still in **Testing**. Publish it (step 4) |
| "Access blocked" or "invalid request" before the consent screen | The bundle ID or package name on the client does not match `com.roadwaffle.ferry`, or on Android the fingerprint is not the one that signed your copy |
| "Custom URI scheme is not enabled" on Android | Step 5.3: enable it in the client's advanced settings |
| The scope is refused | The Drive API is not enabled for the project (step 2) |

If the platform-specific client cannot be made to work, Ferry also accepts a **Desktop**-type client, with an optional client secret field. That route is a fallback and is untested on phones.

## What Ferry can do with it

Everything in your Drive that you could do yourself: list, read, write, rename, and move to Drive's trash. Ferry never deletes from Drive permanently; a file it removes goes to Drive's own trash, which Google empties after 30 days (SPEC §8.5).

To withdraw access, remove Ferry under **Third-party apps with account access** in your Google account, or delete the client in the Cloud console.
