# Files on this phone

*All Files Access, the folder Ferry, and which files other apps can see.*

## Letting Ferry see your files

Android lets an app see all your folders only if you say so. Choose **Use this phone’s files** in Browse. Android opens its page for All Files Access. Switch it on for Ferry and come back.

The location **This Phone**, or **This Tablet**, then holds the folders other apps use: Download, Documents, DCIM and the rest. Ferry can open and sync any of them, also while Ferry is closed.

You can take the access away at any time: **Files on this phone** in Settings opens the same page. No file is touched, and the syncs of those folders do not run until you allow it again.

Android keeps two folders from every app: `Android/data` and `Android/obb`.

## Where synced files go

When [New Sync](ferry:new-sync) asks for the second folder, two choices make a new one on the phone.

| Choice | Who sees the files | When Ferry is uninstalled |
|---|---|---|
| **A New Folder on This Phone** | You and every app that may open your files. It is in the folder `Ferry`, next to Download | The files stay |
| **Hidden from Other Apps** | Only Ferry | The files go too |

Choose the first unless you want the files hidden. You can also choose any folder that is there already.

If a synced folder is “not there” in another app, it is most likely hidden. Its location says **Hidden from other apps**, and its name ends with the same words.

> **Caution:** Uninstalling Ferry deletes the hidden folders. The folder they sync with still has everything.

## What else is in the folder Ferry

- `Ferry/Repositories` has the git repositories you clone, unless you keep them elsewhere.
- A new vault's encrypted files go there too, unless you choose another folder.

It is an ordinary folder. You can open, copy and delete what is in it with any app.

## SD cards and USB drives

An SD card or a USB drive is in Browse as soon as you put it in. You can open, copy, rename and delete what is on it. Ferry may have to start again once before it can read a USB drive: tap the drive, and it does.

To take one out, choose **Take It Out Safely…** in its menu, and wait for Android to say that you can. A copy that was still running waits, and goes on when the same card is back.

> **Note:** A folder on a card or a drive cannot be synced yet. Copy it, or sync a folder on the phone.
