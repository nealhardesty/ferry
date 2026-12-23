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
- You can take the access away at any time in the Settings app. Ferry then says so and offers to pick again.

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

Public services are checked against a list of trusted authorities built into Ferry. A home server often has a certificate it made for itself, which no authority vouches for. On first connection Ferry shows that certificate's fingerprint. Compare it with the one your server shows; if they match, accept it, and Ferry will trust exactly that certificate from then on. If the fingerprint ever changes, Ferry stops and asks again.

## Google Drive

Ferry asks for full access to your Drive, which Google only grants freely to an app's own owner. So you create your own Google client ID, once, and sign in with it. Nothing is shared with anyone else, and nothing expires weekly.

1. In the Google Cloud console, make a project and switch on the **Google Drive API**.
2. Set up the consent screen and publish it as **In production**. Left in testing, Google ends the sign-in every 7 days.
3. Create an **OAuth client ID** of type **iOS**, for the bundle ID `com.roadwaffle.ferry`.
4. In Ferry, choose **Add Location**, then **Google Drive**, paste the client ID and tap **Sign In to Google**.

Google's own page opens for the sign-in, and warns that the app is unverified. That is expected: the app is yours. Ferry never sees your Google password, and the client ID is kept in the Keychain.

If Google later stops accepting the sign-in, the connection says **Needs sign-in**. Open it in Settings and choose **Sign In Again**; its locations and syncs carry on where they were. **Sign Out** forgets the sign-in on this device and leaves your Drive untouched.

## Testing, editing and removing

- **Test** reaches the server, signs in and lists the top folder, and says in a sentence what it found.
- A connection that cannot be reached is shown as waiting, not as failed.
- A connection cannot be removed while a location is on it, and a location cannot be removed while a vault or a sync uses it. Ferry says what is in the way.
- **Removing a connection or a location never deletes a file.** It only makes Ferry forget the way there.

Passwords and keys are kept in the iOS Keychain, on this device only, and are never written to Ferry's database or its log.
