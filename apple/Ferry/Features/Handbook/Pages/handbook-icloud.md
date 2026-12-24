# iCloud Drive

*Ferry's own folder, the rest of iCloud Drive, and downloads.*

> **Note:** This build has the first part of iCloud Drive: Ferry's folder as a location, each file's state, Download Now and Remove Download. The parts marked below arrive in a later build. None of it has yet been tried against a real iCloud account.

## Ferry's folder

A folder named Ferry appears in iCloud Drive on every device signed in to your Apple account, and in the Files app. It needs no picking: choose **iCloud Drive** in Add Location, or at first launch. It is the easy way to get a copy onto a Mac.

It is offered only while the device is signed in to iCloud with iCloud Drive switched on. If it is not, Ferry says so and it can be added later.

## The rest of iCloud Drive

Any other iCloud folder is picked once in the system's picker, with A Folder on This Device in Add Location. Ferry remembers the choice. Syncs to a picked folder run while Ferry is open.

## Files that are not downloaded

iCloud keeps some files in the cloud only. Ferry lists them under their own names with their true size, marked as in iCloud and not downloaded. Opening one downloads it first.

In Browse an iCloud file has two extra actions: **Download Now**, and **Remove Download**, which gives the space back and keeps the file in iCloud. A file that has not finished uploading cannot be removed from the device.

> **Caution:** Do not point a sync at an iCloud folder that holds files which are not downloaded. In this build a sync does not yet know about them, and a run may download files it only meant to look at. A sync that checks for changes without downloading arrives in a later build.

## After uploading

iCloud uploads on its own schedule after Ferry writes a file. Browse shows a file as uploading, or as failed with iCloud's own reason.

> **Note:** Releasing the local copy once iCloud confirms an upload, as a choice for each sync, arrives in a later build.

## Good to know

- When iCloud keeps two versions of a file, Ferry will list them among its own conflicts. That arrives in a later build.
- When iCloud storage is full, uploads stall, and the file shows as failed.
- iCloud Drive is an Apple service. It is not available on Android.
