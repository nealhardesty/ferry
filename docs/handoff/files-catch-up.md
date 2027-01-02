# Files on Android, caught up with iPhone and iPad

What `android-catch-up.md` lists under "B. Files". Everything here is for Android alone; no core or Swift was changed.

## Where it is

| What | Where |
|---|---|
| Transfers: the list, one transfer, the questions, their words | `ui/transfers/`, `runtime/Transfers.kt` |
| Search | `ui/browse/SearchModel.kt`, `SearchScreen.kt` |
| Paste, Add from Files, Add from Photos | `ui/browse/Adding.kt` |
| What a name may be, and the sheet that asks for it | `words/FileNames.kt`, `ui/common/FileNameDialog.kt` |
| The folder's own menu, one thing selected, why not, what a swipe brings out | `ui/browse/FolderMenu.kt`, `SwipeRow.kt` |
| Favorites and Recent Folders on the list of places | `ui/browse/HomeFolders.kt` |
| Where something goes | `ui/transfers/ChooseDestination.kt`, `Placing.kt`, `ui/syncs/FolderPicker.kt` |
| What another app shares | `runtime/Inbox.kt`, `ui/browse/SharedToFerry.kt` |
| How far a file has come that is fetched | `ui/viewers/Fetching.kt` |

The words are in `res/values/strings_files.xml`.

## How to try it

`make android-test` has the rules. `make android-walk-files-more DEVICE=<emulator>` walks through the rest on a fresh
install; it needs no server.

## Good to know

- What another app shares is copied into `no_backup/inbox/wait-<id>/` at once and waits there for a place. The folder
  loses its `wait-` when a job takes it. What has neither a job that can go on nor that mark is deleted at launch.
- A job into a vault keeps no file names, so `Transfers` remembers by its number which inbox folder it uses.
- A transfer is announced at the foot of a folder only after 0.7 s, and the line stays 0.7 s after it.
- A film goes into the system’s small window only while it plays, alone in its window, outside a vault and with App
  Lock off: that window shows what the lock would hide.
- A phone opens in the folder it was left in, so a script that starts Ferry again uses `walk.tab` or `walk.locations`.
- A copy or a move asks for its folder beginning where the files are. `walk.all_places()` goes to the list.
