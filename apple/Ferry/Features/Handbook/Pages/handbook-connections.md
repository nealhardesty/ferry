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

A sync can also keep a folder that is **Hidden from Other Apps**: only Ferry can see these files, and they are not in the Files app. It is an exception, under More Choices on This Device, when you choose where a sync puts its files. Through version 0.4.0 it was called Private in Ferry.

## Where are my files?

“On this device” is not one place. A folder a sync fills can be in any of these, and only some of them can be seen outside Ferry.

| The folder is | In the Files app | Other apps |
|---|---|---|
| **In Ferry**: On My iPhone, or a folder inside it | Yes: Browse, On My iPhone, Ferry | Can open and save there |
| **In Ferry's iCloud folder** | Yes: iCloud Drive, Ferry | Can open it; it also reaches your other devices |
| **Hidden from other apps** | **No** | **Cannot see it at all** |
| **Another folder** you picked | Where it always was | As before |
| **Inside a vault** | Only its encrypted files, if its storage is in Ferry | Cannot read them |

- If a synced folder is “not there” in Files or in another app, it is most likely **hidden from other apps**. Ferry says so wherever the folder is: on its row, at the top of the folder, in Get Info and on the sync's screen, with a crossed-out eye and the words *Hidden from other apps · not in Files*. Its location's name ends in *(Hidden from Other Apps)*, or *(Private in Ferry)* if it was made in 0.4.0 or before.
- **Show in Files (Move to On My iPhone)** brings a hidden folder into view in one step. It is in the location's menu in Browse, on its screen in Settings and on the sync's screen. The folder moves to On My iPhone, Ferry; nothing is copied, its syncs carry on as they were, and Ferry says where it now is. It waits while a sync of that folder is running. **Hide from Other Apps** is the way back.
- A sync's own screen says under each of its places where that place is and who can see it. So does **Get Info** on any folder or file.
- **Show in Files**, in a folder's menu, on a long press and in Get Info, opens the Files app at Ferry's folder. It is offered only for folders the Files app shows.
- When New Sync asks for the second folder, **A New Folder in Ferry** makes one that the Files app and other apps can see. Choose it unless you want the files hidden.
- A sync that says **Waiting for you: nothing has been copied yet** has put nothing anywhere. Review it, and it runs.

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

Ferry walks you through it. Choose **Add Location**, then **Google Drive**. It takes about three minutes and costs nothing.

1. **Pick whose Drive.** *Only my own* is the short way: two steps at Google, nothing to publish, nothing that expires. Only the Google account that makes the client can then sign in, and Google does not let that be changed. *More than one account* is six steps.
2. **Do the steps.** Each has one button that opens the right page of Google's in your browser, and says what to choose there. What has to be typed has a Copy button. A step is ticked when you come back to Ferry.
3. **Hand over the client ID.** **Paste** takes it from whatever you copied. **Choose the File…** takes the file Google offers; so does sharing that file to Ferry from the Files app. **Scan a QR Code** takes it from a computer's screen: Ferry’s repository has a page that draws the code, `docs/guides/google-client-link.html`. Ferry shows the ID with its middle hidden.
4. **Sign In to Google and Test.** Google's own page opens. Ferry then lists your Drive, and says **Drive connected**, or says exactly what is wrong and which step mends it.

> **Caution:** On the longer way, the step **Publish it** matters. Left in “Testing”, Google ends the sign-in every 7 days.

Ferry cannot make the client for you: Google offers apps no way to do that, and does not let its sign-in be shown inside another app. Outside the short way, Google's page warns that the app is unverified. That is expected: the app is yours. Ferry never sees your Google password, and the client ID is kept in the Keychain.

If Google later stops accepting the sign-in, the connection says **Needs sign-in**. Open it in Settings and choose **Sign In Again**; its locations and syncs carry on where they were. **Sign Out** forgets the sign-in on this device and leaves your Drive untouched.

## Testing, editing and removing

Connections and locations are listed in Settings under Locations, where each can be tested, renamed, edited and removed.

- **Test Connection** reaches the server, signs in and lists the top folder, and says in a sentence what it found. A connection is added once its test passes; Save It Anyway, for Later keeps one whose server is not reachable right now.
- A connection that cannot be reached is shown as **Can't reach it**, not as failed. Ferry shows what was there last time and tries again when it can.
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
