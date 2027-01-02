# Connections and locations

*Where your files are, and how Ferry reaches them.*

Ferry uses two words for this, and they are worth a minute.

- A **connection** is the saved address and sign-in for one server or account: one SMB server, one bucket, one WebDAV address, one Google Drive.
- A **location** is a folder Ferry can open: a connection plus a starting folder. A folder on this device is a location with no connection. A vault is a location inside another one.

One connection can have several locations, so a single NAS can appear as Films, Scans and Home.

## Ferry on My iPhone

Ferry's folder on this device is ready from the first launch. It holds only Ferry's files, and its name says so. The Files app shows it under On My iPhone › Ferry, and other apps can edit its files where they are. Ferry can always reach it, and it is the one folder on this device Ferry can sync while the app is closed.

> **Note:** Deleting Ferry deletes this folder with it.

## A folder from Files

Choose **Add Location**, then **A Folder from Files**, then a folder in the system's folder picker: another app's, iCloud Drive, a USB drive. Ferry remembers the choice and asks again if iOS takes the permission back, which can happen after a restart or a system update.

- iOS often does not tell Ferry which app a folder belongs to. Ferry then asks once what to call it. The app's name is a good choice, and you can change it later on the location's screen.
- **Use All of On My iPhone**, in Add Location, adds the files kept at the top of On My iPhone. If the folder picker opens inside a folder, go back to On My iPhone, then tap **Open**. Another app's folder is not part of it, and is added separately.
- Folders on USB drives, and on shares mounted by the Files app, need choosing again once the drive is unplugged. They suit one-off copies.
- You can take the access away at any time in the Settings app. Ferry then shows the location as **Needs to be chosen again** and offers **Choose the Folder Again…**. Nothing in the folder was changed.

A sync can also use a folder that is **Hidden from Other Apps**: only Ferry can see these files, and they are not in the Files app. It is an exception, under More Choices on This Device, when you choose where a sync puts its files.

## Where are my files?

“On this device” can mean several things. A folder a sync fills can be in any of these, and only some of them can be seen outside Ferry.

| The folder is | In the Files app | Other apps |
|---|---|---|
| **In Ferry**: Ferry on My iPhone, or a folder inside it | Yes: Browse, On My iPhone, Ferry | Can open and save there |
| **In Ferry's iCloud folder** | Yes: iCloud Drive, Ferry | Can open it; it also reaches your other devices |
| **Hidden from other apps** | **No** | **Cannot see it at all** |
| **A folder from Files** | Where it always was | As before |
| **Inside a vault** | Only its encrypted files, if they are in Ferry's folder | Cannot read them |

- If a synced folder is “not there” in Files or in another app, it is most likely **hidden from other apps**. Ferry says so wherever the folder is: on its row, at the top of the folder, in Get Info and on the sync's screen, with a crossed-out eye and the words *Hidden from other apps · not in Files*. Its location's name ends in *(Hidden from Other Apps)*.
- **Show in Files (Move to On My iPhone)** brings a hidden folder into view in one step. It is in the location's menu in Browse: long-press the location. The folder moves to On My iPhone › Ferry; nothing is copied, its syncs continue as they were, and Ferry says where it now is. It waits while a sync of that folder is running. **Hide from Other Apps** is the way back.
- A sync's own screen says under each of its folders where that folder is and who can see it. So does **Get Info** on any folder or file.
- **Show in Files**, in a folder's menu, on a long press and in Get Info, opens the Files app at Ferry's folder. It is offered only for folders the Files app shows.
- When New Sync asks for the second folder, **A New Folder in Ferry** makes one that the Files app and other apps can see. Choose it unless you want the files hidden.
- A sync that says **Needs approval: nothing has been copied yet** has put nothing anywhere. Choose **Review**, then **Approve**, and it runs.

## iCloud Drive

With the device signed in to iCloud and iCloud Drive switched on, Add Location offers **Ferry in iCloud Drive**: Ferry's folder there, which also shows in the Files app and on your other devices. **Use All of iCloud Drive** adds everything in it. One other iCloud folder is added with **A Folder from Files**. The iCloud Drive page has the rest.

## SMB: a NAS or a computer

| Setting | What goes in it |
|---|---|
| Address | The server's name or IP address on your own network |
| Away address | Optional. A Tailscale name or address, tried when the first does not answer |
| Share | Chosen from the list the server offers after the test |
| User name and password | Your account on the server. Or sign in as Guest |
| Domain | Leave empty for a home server |

Ferry speaks SMB 2 and 3 with its own client. SMB 1 is not supported. Signing is used whenever the server offers it, and encryption whenever the server supports it. Ferry can also look for servers on your network; iOS asks for the Local Network permission the first time.

With Tailscale installed, a server with both addresses works at home and away without touching anything. Ferry relies on the Tailscale app and gives tailnet addresses a little more patience, since relayed connections start slowly.

## A computer over SSH

For a Linux computer, a server, or a Mac with **Remote Login** switched on (System Settings, General, Sharing). You get its files, and a terminal on it. Three things are needed: the address, your user name there, and a password or a key. Port, away address and where its folders begin are under **Options**.

**The fingerprint.** The first time, Ferry shows the computer's fingerprint and sends nothing until you choose **Connect**. To be sure it is yours, type the line Ferry shows on the computer itself, and compare. If Ferry later says that the computer shows **another fingerprint**, and you did not install its system anew or give its address to another computer, do not connect.

**A key instead of a password.** Choose **Key**, then **Make a New Key**. Choose **Copy the Line That Adds It**, paste it into a terminal on the computer and press Return there. From then on the key opens it. The private half stays in this device's Keychain and is never shown.

**Its files.** Ferry uses SFTP when the computer offers it. Many small computers do not; Ferry then reads and writes the files with the computer's own commands, by itself. The connection's details say which it is. If a computer one day **no longer gives its files as before**, Ferry stops and asks: another way may show other folders under the same names. **Use the Other Way** goes on with it. Syncs on that connection then begin anew. They delete nothing, and show what they would do before they change anything.

**The terminal.** Long-press the location and choose **Open Terminal**, or **Open Terminal Here** in a folder's menu. Going back leaves it running. With two panes, a folder and a terminal stand side by side.

**What keeps running.** iOS stops an app's connections soon after you leave it. With mosh or `tmux` on the computer the terminal lives through that, and Ferry uses them by itself: mosh first, then `tmux`, then a plain shell. The small letters under the title say which it is.

- With `tmux`, **Open Terminal** goes on with the session you used last, also one you left on another computer. **Sessions…** in the terminal's menu shows the others. **Leave It Running** closes the terminal here, and **End Session…** ends what runs in it. A finger scrolls back.
- With mosh the terminal stays open through sleep and a change of network, as long as Ferry is not closed. There is no scrolling back.
- With neither, what runs in the terminal ends with the connection.

To use only one of them, choose it under **Options**, **Terminal uses**.

## S3 and compatible services

Endpoint, region, bucket, an optional prefix, an access key and a secret key. The bucket's name goes in the path unless you switch on **Bucket name in the host name**, where a service requires it. A custom endpoint covers MinIO, Backblaze B2, Wasabi and Cloudflare R2.

Two things to know about buckets:

- There are no real folders. A folder exists while something is inside it.
- A file's date is the moment it was uploaded. Ferry records the original date beside the file in the way rclone does, so the two tools agree.

## WebDAV, including Nextcloud

The address is the folder that becomes the top of the location, with a name and password if the server wants them. A password written into the address itself is refused.

> **Caution:** An address that starts with `http://` sends your password where others on the network can read it. Ferry warns before saving one.

### Home servers and certificates

Public services are checked against a list of trusted authorities built into Ferry. A home server often has a certificate it made for itself, which no authority vouches for. That is normal for a server at home. It is also exactly what an impostor on the network would look like, so Ferry does not choose for you.

When the test meets such a certificate, Ferry stops before sending anything, your password included, and shows **This server vouches for itself**, with who the certificate was issued to and its SHA-256 fingerprint.

1. Find the fingerprint the server itself shows, in its own settings.
2. Compare the two.
3. If they match, choose **Trust This Certificate**, and Ferry tests again with it. If they do not, choose **Don't Trust**.

From then on Ferry connects to that server only while it presents exactly that certificate. The connection's screen shows the certificate as Pinned.

If the certificate later changes, Ferry stops again and says the server's certificate is not the one it trusts. If you renewed it yourself, edit the connection, choose **Remove Saved Certificate**, and test again to see the new one. If you did not, do not accept it.

> **Note:** In this build a certificate can be trusted this way for a WebDAV server only.

## Google Drive

Ferry asks for full access to your Drive, which Google only grants freely to an app's own owner. So you create your own Google client ID, once, and sign in with it. Nothing is shared with anyone else, and nothing expires weekly.

Ferry walks you through it. Choose **Add Location**, then **Google Drive**. It takes about three minutes and costs nothing.

1. **Choose whose Drive.** *Only my own* is the short way: two steps at Google, nothing to publish, nothing that expires. Only the Google account that makes the client can then sign in, and Google does not let that be changed. *More than one account* is six steps.
2. **Do the steps.** Each has one button that opens the right page of Google's in your browser, and says what to choose there. What has to be typed has a Copy button. A step is ticked when you come back to Ferry.
3. **Hand over the client ID.** **Paste** takes it from whatever you copied. **Choose the File Google Gave You…** takes the file Google offers; so does sharing that file to Ferry from the Files app. **Scan a QR Code** takes it from a computer's screen: Ferry’s repository has a page that draws the code, `docs/guides/google-client-link.html`. Ferry shows the ID with its middle hidden.
4. **Sign In to Google and Test.** Google's own page opens. Ferry then lists your Drive, and says **Drive connected**, or says exactly what is wrong and which step mends it.

> **Caution:** On the longer way, the step **Publish it** matters. Left in “Testing”, Google ends the sign-in every 7 days.

Ferry cannot make the client for you: Google offers apps no way to do that, and does not let its sign-in be shown inside another app. Outside the short way, Google's page warns that the app is unverified. That is expected: the app is yours. Ferry never sees your Google password, and the client ID is kept in the Keychain.

If Google later stops accepting the sign-in, the connection says **Needs sign-in**. Open it in Settings and choose **Sign In Again**; its locations and syncs continue where they were. **Sign Out…** removes the sign-in from this device and leaves your Drive untouched.

## Testing, editing and removing

Connections and locations are listed in Settings under Locations, where each can be tested, renamed, edited and removed. A location can also be removed where you see it: **Remove Location…** in its menu in Browse.

- **Test Connection** reaches the server, signs in and lists the top folder, and says in a sentence what it found. A connection is added once its test passes; Save It Anyway, for Later keeps one whose server is not reachable right now.
- A connection that cannot be reached is shown as **Can't reach it**, not as failed. Ferry shows what was there last time and tries again when it can.
- Removing a connection also removes the locations on it, and removing a location also removes the syncs and the vault that use it. Ferry lists what goes with it, and asks once.
- **Removing a connection or a location never deletes a file.** It only takes it out of Ferry. A removed connection's saved password is deleted from this device.

Passwords and keys are kept in the iOS Keychain, on this device only, and are never written to Ferry's database or its log.

## Locations Ferry keeps to itself

Two kinds of location exist only because something else needs them, and Browse does not list them, so that the list has the locations you added and nothing else.

| Not listed | Why | Where it is still seen |
|---|---|---|
| The folder with a vault's encrypted files, when Ferry made it for a new vault | Its contents are encrypted. The vault is what you open | Locations in Settings; and in Browse too with **Show Vaults' Encrypted Files** on, in Settings under Files and Transfers |
| A folder inside a location that a sync uses as one of its folders | It is already reached through the location it is in | Nowhere as a location of its own. The sync names it by its location and path, such as NAS › Photos/2024 |

A folder of the second kind goes when the sync that uses it is removed. Trying to rename or remove one by itself is refused, with **That folder belongs to a sync or a vault**. No file is touched by any of this.

## Bringing files in, and saving

A folder's menu has what adds to it.

- **New Folder** and **New File**.
- **Add from Files…** brings in files and folders from any other app or drive the Files app reaches. **Add from Photos…** brings in pictures and videos.
- **Paste** takes what was copied, in Ferry or in another app. Files can also be dragged in from another app.

Whatever you bring in goes through Transfers like any copy, so a large one shows its progress and can be paused. If a name is already taken, Ferry asks once: **Keep Both**, which gives the new file a numbered name, **Replace**, or **Skip**, with a switch to apply the answer to the rest of this transfer.

Text, Markdown, HTML and source code open in Ferry's editor, on any location. Saving writes the file back where it is, inside a vault as well.

- If the file changed somewhere else while you were editing, Ferry does not write over it. It asks: **Keep Both** saves your version beside theirs as a conflict copy, **Replace Their Version** writes yours over it, and **Discard My Changes** reloads theirs.
- If a save cannot be made, your changes stay on screen, with Try Again.
- If Ferry is closed with unsaved changes, it keeps what you had typed and offers it back the next time you open the file. Nothing is saved until you save.
