# When something goes wrong

*What Ferry says, in plain words, and what helps.*

Every problem in Ferry says what happened and what to do next. Under it is a short code after “Details”. Quote it, with the version from Settings, when you report a problem.

## What Ferry says

| Ferry says | What to do |
|---|---|
| **The sign-in was not accepted.** | A password, key or token is wrong or has expired. Open the connection and sign in again |
| **The server is not answering.** | Check the address, and that the phone is on the same network. Ferry tries again by itself |
| **That file or folder is no longer there.** | It was moved or deleted. Choose **Refresh** in the folder's menu |
| **Ferry is not allowed to do that here.** | Check the permissions on the folder, or choose another |
| **The file changed while Ferry was working on it.** | Nothing was replaced. Try again |
| **This location cannot do that.** | Use a different location for this |
| **The file is damaged.** | Try again. If it keeps happening, check the file where it came from |
| **There is no room left, or the service asked Ferry to slow down.** | Free some space, or wait a while |
| **This is locked.** | Unlock the vault, then try again |
| **The server’s certificate is not trusted.** | See [WebDAV and Nextcloud](help:connections#webdav-and-nextcloud) |
| **That file is Ferry’s own.** | A sync keeps its record there. Leave it where it is |
| **A sync or a vault still uses this.** | Remove the sync or the vault first |

## A sync does not run by itself

1. Look at its line in [Syncs](ferry:syncs). If it waits for something, it names it.
2. Look at **When** on its screen. Without a schedule, Ferry does not look at the server while it is closed.
3. In Settings, **Run while the phone sleeps** should say **Allowed**.
4. Open Ferry once if it was stopped in Android's settings.

[Background Activity](ferry:background-activity), in Settings under Diagnostics, lists each time Android let Ferry work, and why one stopped or waited.

[Syncing while Ferry is closed](help:background) has more.

## A home server works at home and not away

Add its Tailscale name as the away address, and check that Tailscale is on. See [Tailscale](help:tailscale).

## A home server does not answer at home

- The phone has to be on the same network, not on a guest Wi-Fi.
- On Android 17 and later, Ferry needs leave to reach devices near you. Allow it for Ferry in Android's settings.
- Use the server's IP address in place of its name.

## My files are not in another app

The folder is probably hidden from other apps. [Files on this phone](help:phone#where-synced-files-go) says how to tell.

## A sync needs approval

It stopped before it changed anything. Open it and choose **Review Changes**. [How a sync works](help:sync#safety-checks) has the reasons.

## I want a file back

What a sync removed or replaced is in its **Trash**. See [Conflicts and trash](help:conflicts#trash). What you deleted yourself in Browse is gone, except in Google Drive, which has a trash of its own.

## A vault does not open

If Ferry says that the password does not open it, only the password is wrong. Any other message is about its encrypted files, or the server they are on. See [Vaults](help:vaults#opening-a-vault-you-have).

## It keeps going wrong

[Diagnostics](ferry:diagnostics), in Settings, has what helps whoever is helping you.

- **Diagnostic Report** is a page of text about the state Ferry is in. Read it before you share it: it holds no names, paths, addresses or file contents.
- **Read the Log** shows what Ferry did and when, by number. Set **Log Detail** to **Detailed** only to follow one file, because it then holds names and paths.
- **Run Self-Test** and **Check the Database** say whether Ferry itself is well.
