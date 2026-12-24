# Connections and locations

*Where your files live, and how Ferry reaches them.*

Ferry uses two words for this, and they are worth a minute.

- A **connection** is a server or an account: one SMB server, one bucket, one WebDAV address.
- A **location** is a folder Ferry can open: a connection plus a starting folder. A folder on this device is a location with no connection. A vault is a location that wraps another one.

One connection can carry several locations, so a single NAS can appear as Films, Scans and Home.

## On My iPhone

Ferry's own folder is ready from the first launch. It also appears in the Files app under On My iPhone, and other apps can edit its files in place. Ferry can always reach it, which makes it the dependable home for anything you want kept on the device.

> **Note:** Deleting Ferry deletes this folder with it.

## Other folders on this device

Choose Add Location, then a folder in the system's picker. Ferry remembers the choice and asks again if iOS forgets it, which can happen after a restart or a system update.

- Folders on USB drives, and on shares mounted by the Files app, need picking again once the drive is unplugged. They suit one-off copies.
- You can take the access away at any time in the Settings app. Ferry then marks the location **Needs to be chosen again** and offers Choose the Folder Again. Nothing in the folder was changed.

A sync can also keep a folder that is **Private in Ferry**: a folder only Ferry can see, hidden from the Files app and from other apps. It is offered when you choose where a sync puts its files.

## iCloud Drive

With the device signed in to iCloud and iCloud Drive switched on, Add Location offers **iCloud Drive**: Ferry's own folder there, which also shows in the Files app and on your other devices. Any other iCloud folder is added as a folder on this device, through the picker. The iCloud Drive page has the rest.

## SMB: a NAS or a computer

| Setting | What goes in it |
|---|---|
| Home address | The server's name or IP address on your own network |
| Away address | Optional. A Tailscale name or address, tried when the home one does not answer |
| Share | Chosen from the list the server offers after sign-in |
| Name and password | Your account on the server. Or sign in as a guest |
| Domain | Leave empty for a home server |

Ferry speaks SMB 2 and 3 with its own client. SMB 1 is not supported. Signing is used whenever the server offers it, and encryption whenever the server supports it. Ferry can also look for servers on your network; iOS asks for the Local Network permission the first time.

With Tailscale installed, a server with both addresses works at home and away without touching anything. Ferry relies on the Tailscale app and gives tailnet addresses a little more patience, since relayed connections start slowly.

## S3 and compatible services

Endpoint, region, bucket, an optional prefix, an access key and a secret key. Path-style addressing is the default; switch to host-style where a service requires it. A custom endpoint covers MinIO, Backblaze B2, Wasabi and Cloudflare R2.

Two things to know about buckets:

- There are no real folders. A folder exists while something is inside it.
- A file's date is the moment it was uploaded. Ferry records the original date beside the file in the way rclone does, so the two tools agree.

## WebDAV, including Nextcloud

The address is the folder that becomes the top of the location, with a name and password if the server wants them. A password written into the address itself is refused.

> **Caution:** An address that starts with `http://` sends your password where others on the network can read it. Ferry warns before saving one.

### Home servers and certificates

Public services are checked against a list of trusted authorities built into Ferry. A home server often has a certificate it made for itself, which no authority vouches for. That is normal for a server at home. It is also exactly what an impostor on the network would look like, so Ferry does not decide for you.

When the test meets such a certificate, Ferry stops before sending anything, your password included, and shows **This server vouches for itself**, with who the certificate was issued to and its SHA-256 fingerprint.

1. Find the fingerprint the server itself shows, in its own settings.
2. Compare the two.
3. If they match, choose **Trust This Certificate**, and Ferry tests again with it. If they do not, choose **Don't Trust**.

From then on Ferry connects to that server only while it presents exactly that certificate. The connection's screen shows the certificate as pinned.

If the certificate later changes, Ferry stops again and says the server's certificate is not the one it trusts. If you renewed it yourself, edit the connection, choose **Forget This Certificate**, and test again to see the new one. If you did not, do not accept it.

> **Note:** In this build a certificate can be trusted this way for a WebDAV server only.

## Google Drive

Ferry asks for full access to your Drive, which Google only grants freely to an app's own owner. So you create your own Google client ID, once, and sign in with it. Nothing is shared with anyone else, and nothing expires weekly.

1. In the Google Cloud console, make a project and switch on the **Google Drive API**.
2. Set up the consent screen and publish it as **In production**. Left in testing, Google ends the sign-in every 7 days.
3. Create an **OAuth client ID** of type **iOS**, for the bundle ID `com.roadwaffle.ferry`.
4. In Ferry, choose **Add Location**, then **Google Drive**, paste the client ID and tap **Sign In to Google**.

Google's own page opens for the sign-in, and warns that the app is unverified. That is expected: the app is yours. Ferry never sees your Google password, and the client ID is kept in the Keychain.

If Google later stops accepting the sign-in, the connection says **Needs sign-in**. Open it in Settings and choose **Sign In Again**; its locations and syncs carry on where they were. **Sign Out** forgets the sign-in on this device and leaves your Drive untouched.

## Testing, editing and removing

Connections and locations are listed in Settings under Locations, where each can be tested, renamed, edited and removed.

- **Test Connection** reaches the server, signs in and lists the top folder, and says in a sentence what it found. A connection is added once its test passes; Save It Anyway, for Later keeps one whose server is not reachable right now.
- A connection that cannot be reached is shown as **Not answering**, not as failed. Ferry shows what was there last time and tries again when it can.
- A connection cannot be removed while a location is on it, and a location cannot be removed while a vault or a sync uses it. Ferry says what is in the way.
- **Removing a connection or a location never deletes a file.** It only makes Ferry forget the way there.

Passwords and keys are kept in the iOS Keychain, on this device only, and are never written to Ferry's database or its log.

## Locations Ferry keeps to itself

Two kinds of location exist only because something else needs them, and Browse leaves them out so that the list holds the places you added and nothing else.

| Left out | Why | Where it is still seen |
|---|---|---|
| The folder holding a vault's encrypted files, when Ferry made it for a new vault | Its contents are scrambled. The vault is the place to open | Locations in Settings; and in Browse too with **Show storage locations** on, in Settings under Files and Transfers |
| A folder inside a location that a sync uses as a side | It is already reached through the location it is in | Nowhere as a place of its own. The sync names it by its location and path, such as NAS › Photos/2024 |

A folder of the second kind goes when the sync that uses it is removed. Trying to rename or remove one as a place is refused, with **That folder belongs to a sync or a vault**. No file is touched by any of this.

## Bringing files in, and saving

A folder's menu has what adds to it.

- **New Folder** and **New File**.
- **Add from Files** brings in files and folders from any other app or place the Files picker reaches. **Add from Photos** brings in pictures and videos.
- **Paste** takes what was copied, in Ferry or in another app. Files can also be dragged in from another app.

Whatever arrives goes through Transfers like any copy, so a large one shows its progress and can be paused. If a name is already taken, Ferry asks once: **Keep Both**, which gives the arriving file a numbered name, **Replace**, or **Skip**, with a switch to apply the answer to the rest of the job.

Text, Markdown, HTML and source code open in Ferry's editor, on any location. Saving writes the file back where it lives, inside a vault as well.

- If the file changed somewhere else while you were editing, Ferry does not write over it. It asks: **Keep Both** saves your version beside theirs as a conflict copy, **Replace Their Version** writes yours over it, and **Discard My Changes** reloads theirs.
- If a save cannot be made, your changes stay on screen, with Try Again.
- If Ferry is closed with unsaved changes, it keeps what you had typed and offers it back the next time you open the file. Nothing is saved until you save.
