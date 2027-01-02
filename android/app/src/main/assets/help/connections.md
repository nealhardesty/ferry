# Connections and locations

*Where your files are, and how Ferry reaches them.*

Ferry uses two words for this.

- A connection is the saved address and sign-in for one server or account: one NAS, one bucket, one WebDAV address, one Google Drive.
- A location is a folder Ferry can open: a connection and the folder it starts at. Your phone's own files are a location with no connection. A vault is a location inside another one.

One connection can have several locations, so one NAS can be listed as Films, Scans and Home.

To add one, choose **Add Location** in Browse. [Open Add Location](ferry:add-location)

**Look for Servers on This Network** finds a NAS or a computer that announces itself, and fills in its address.

The files on the phone itself have a page of their own: [Files on this phone](help:phone).

## A NAS or a computer

Choose **Windows or NAS Share (SMB)**.

| Field | What goes in it |
|---|---|
| Address | The server's name or IP address on your own network |
| Away address | Optional. It is tried when the first does not answer. A [Tailscale](help:tailscale) name works from anywhere |
| Sign-in | **A named account** on the server, or **Guest** |
| Domain | Leave it empty for a server at home |
| Shares | **All Shares** lists every share you can open as a folder. **One Share** is for a single share, or for a server that does not list its shares |
| Folder | Optional. The folder this location starts at. Empty means everything |

Ferry speaks SMB 2 and 3. SMB 1 is not supported. What is sent is signed when the server offers it, and encrypted when the server supports it.

On Android 17 and later, Android asks once whether Ferry may reach devices on your network. Without that, Ferry cannot reach a NAS or a computer near you.

## S3 buckets

Choose **S3 Bucket**, and give the bucket, its region, an access key and its secret. Leave **Endpoint (empty for Amazon)** empty for Amazon. An endpoint covers Backblaze B2, Cloudflare R2, Wasabi and MinIO. **Prefix** uses only one folder of the bucket. **Bucket name in the host name** is chosen for you; change it only if the service says so.

- A bucket has no real folders. A folder is there while something is inside it.
- A file's date is the moment it was uploaded. Ferry keeps the original date beside the file, in the way rclone does.

## WebDAV and Nextcloud

Choose **WebDAV or Nextcloud**. The address is the folder that becomes the top of the location. For Nextcloud it ends in `/remote.php/dav/files/` and your user name.

> **Caution:** An address that starts with `http://` sends your password where others on the network can read it. Ferry says so, and asks before it sends the password there.

A server at home often has a certificate it made for itself. Ferry then shows its fingerprint. Compare it with the one the server shows, and choose **Trust This Certificate** only if they match. Ferry then connects only while the server shows exactly that one. If it shows another one later, Ferry asks again, with the old one beside it.

> **Note:** Ferry cannot trust such a certificate over S3 yet.

## Google Drive

Ferry asks for full access to your Drive. Google grants that freely only to an app's owner, so you make a client ID of your own, once, and sign in with it. It costs nothing.

Choose **Google Drive** in Add Location. **Set Up Google Drive** then takes you through it.

1. Choose whose Drive. **Only my own** is the short way: only the Google account that makes the client can sign in, and nothing has to be published. **More than one account** takes more steps. **I have set up Drive on an iPhone or iPad** uses the project you have, and needs the fewest.
2. Do the steps. **Open Google’s Page** opens the right page in your browser. Ferry says what to choose there, and what has to be typed has a button to copy it.
3. Give Ferry the client ID: **Paste the Client ID**, or **Choose the File Google Gave You…**
4. Choose **Sign In to Google and Test**. Ferry lists your Drive and says **Drive connected**, or says what is wrong.

> **Caution:** Two steps are easy to miss. Switch on **Enable custom URI scheme** in the client's advanced settings, or Google refuses the sign-in. And on the longer way, publish the sign-in screen: until you do, Google ends the sign-in every 7 days.

- Google takes the same Ferry release in one project only, in the whole world. If Google says the package name and fingerprint are already in use, **Does Google say they are already in use?** in the setup has what to do.
- Ferry never sees your Google password.
- A file you delete in Drive goes to Google Drive's own trash for 30 days.
- Google's own documents have no content to copy. **Open in Browser** opens them.
- If Google stops accepting the sign-in, the location says **Needs sign-in**. Open the **Google account** from the location's menu and choose **Sign In Again**. Locations and syncs go on where they were.
- **Sign Out…** removes the sign-in from this phone and leaves your Drive as it is.

## Testing, changing and removing

- **Test Connection** reaches the server, signs in and lists the top folder. **Add** does the same first, and adds nothing that does not answer.
- A server that cannot be reached now shows as **Can’t reach it**. Ferry shows what was there last time.
- To change a connection, long-press its location in Browse, choose **Connection**, then **Edit…**. Settings lists connections too, under **Servers and Accounts**.
- **Remove Location…**, in the same menu, takes a location out of Ferry's list. While a sync or a vault uses it, Ferry does not remove it, and says so. Remove the sync first.
- Removing a connection or a location never deletes a file.

Passwords and keys are encrypted on this phone. [App Lock and privacy](help:app-lock#where-secrets-are-kept) says how.
