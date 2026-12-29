# iCloud Drive

*Ferry's folder in iCloud Drive, the rest of iCloud Drive, and downloads.*

> **Caution:** Nothing on this page has yet been tried against a real iCloud account. It is built from Apple's documentation and tested against a stand-in. Until that changes, keep another copy of anything you put in an iCloud folder through Ferry.

## Ferry's folder

A folder named Ferry appears in iCloud Drive on every device signed in to your Apple account, and in the Files app. It needs no choosing: tap **Ferry in iCloud Drive** in Add Location. It is the easy way to get a copy onto a Mac.

It is offered only while the device is signed in to iCloud with iCloud Drive switched on. If it is not, Ferry says so and it can be added later.

## The rest of iCloud Drive

Tap **Use All of iCloud Drive** at first launch or in Add Location, then **Open** when the folder picker appears. If you want only one folder, choose it with **A Folder from Files**. Ferry remembers the choice. Syncs with a folder from Files run while Ferry is open.

## Files that are not downloaded

iCloud keeps some files in the cloud only. Ferry lists them under their own names, with their true size and date. A file that is not on this device is still the file: nothing treats it as deleted.

Each row says where the file is:

- **A cloud with an arrow down.** In iCloud, not downloaded.
- **A dotted circle, with a percentage.** Downloading.
- **A cloud with an arrow up, with a percentage.** Uploading.
- **A cloud with a circling arrow.** On this device, and iCloud does not have this version yet.
- **A cloud with an exclamation point.** iCloud could not bring the file down, or could not take it. Get Info on the row gives iCloud's own reason.
- **No icon.** On this device, and iCloud has it.

Opening a file downloads it first. So does copying it somewhere else.

In Browse an iCloud file has two extra actions. **Download Now** asks iCloud for the file and lets you go on working. **Remove Download** gives the space back and keeps the file in iCloud. It is offered only for a file iCloud already has as it is now. Anything else would remove the only copy, so Ferry refuses.

Renaming, moving and deleting a file work whether it is downloaded or not, and download nothing.

## Syncs and iCloud

A sync compares files by size and date, which iCloud knows without downloading. Looking for changes downloads nothing. A file is downloaded only when the sync has to copy it somewhere else.

If iCloud cannot yet say how big a file is, the run stops and tries again later. Ferry never guesses.

## After uploading

iCloud uploads on its own schedule after Ferry writes a file. Browse shows the file as not uploaded yet, then as uploading, or as failed.

> **Note:** Removing the download once iCloud confirms an upload, as a choice for each sync, is not available yet.

## Good to know

- When two devices change a file at the same time, iCloud keeps both versions and shows only one. Ferry puts the other beside it as a conflict copy, named with the device and the time it was written, the next time it lists the folder. These copies are files like any other. They are not listed under Conflicts.
- While Ferry is in the background it is not told what iCloud changes. It looks again when it comes back.
- When iCloud storage is full, uploads stall, and the file shows as failed.
- iCloud Drive is an Apple service. It is not available on Android.
