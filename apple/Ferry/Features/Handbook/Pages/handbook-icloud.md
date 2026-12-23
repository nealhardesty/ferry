# iCloud Drive

*Ferry's own folder, the rest of iCloud Drive, and downloads.*

> **Note:** Arrives in a later build. This page describes how it will work.

## Ferry's folder

A folder named Ferry appears in iCloud Drive on every device signed in to your Apple account, and in the Files app. It needs no setup and no picking, and Ferry can reach it during background runs. It is the easy way to get a copy onto a Mac.

## The rest of iCloud Drive

Any other iCloud folder is picked once in the system's picker. Ferry remembers the choice. Syncs to a picked folder run while Ferry is open.

## Files that are not downloaded

iCloud keeps some files in the cloud only. Ferry lists them with their true size and date without downloading them, and **checking for changes never downloads anything**. A file is downloaded only when its content has to be copied or opened, with progress shown and a way to cancel.

In Browse an iCloud file has two extra actions: Download Now and Remove Download.

## After uploading

iCloud uploads on its own schedule after Ferry writes a file. Browse shows each file as uploading, uploaded or failed. Each sync can choose to keep the local copy or release it once iCloud confirms the upload, which makes a backup into iCloud possible without filling the phone.

## Good to know

- When iCloud keeps two versions of a file, Ferry lists them among its own conflicts.
- When iCloud storage is full, uploads stall, and the location shows iCloud's own message.
- iCloud Drive is an Apple service. It is not available on Android.
