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
| Show in Folder, a row whose file is gone | `ui/browse/FilePlaces.kt`, `FolderModel.bring` |
| Pages of a PDF, out of a vault in memory only | `runtime/TakenPages.kt` |
| How far a file has come that is fetched | `ui/viewers/Fetching.kt` |

The words are in `res/values/strings_files.xml`.

## How to try it

`make android-test` has the rules. `make android-walk-files-more DEVICE=<emulator>` walks through the rest on a fresh
install; it needs no server.

`make stores-up` and `make android-walk-files-far DEVICE=<emulator>` go further: a large file up and down, paused, with
Ferry ended meanwhile and with the network gone; pictures from Photos, from Files, pasted and shared; a vault, and what
is left outside it; a film in the small window, a GIF; a drop on a favorite; Show in Folder in every view; rows whose
file is gone; and pictures of the screens on their side, with the largest letters, from right to left and on a tablet.
`ONLY=vault,film` does some of it, and `KEEP=1` with `RESUMED=<the name it printed>` goes on with what is there.

## Good to know

- What another app shares is copied into `no_backup/inbox/wait-<id>/` at once and waits there for a place. The folder
  loses its `wait-` when a job takes it. What has neither a job that can go on nor that mark is deleted at launch.
- A job into a vault keeps no file names, so `Transfers` remembers by its number which inbox folder it uses.
- A transfer is announced at the foot of a folder only after 0.7 s, and the line stays 0.7 s after it.
- A film goes into the system’s small window only while it plays, alone in its window, outside a vault and with App
  Lock off: that window shows what the lock would hide.
- A phone opens in the folder it was left in, so a script that starts Ferry again uses `walk.tab` or `walk.locations`.
- A copy or a move asks for its folder beginning where the files are. `walk.all_places()` goes to the list.
- Android's photo picker gives a picture a number for its name. Ferry names it by when it was taken.
- What is carried into a list across its edge does not scroll it: only what rests there does (`EdgeRest`).
- The name of a file that was moved into a vault can stand in Ferry's database for a while, in the cached listing of the
  folder it came from. It was an ordinary name there.
- An import into a vault that is cut off by the end of Ferry does not go on: the copy Ferry was given is deleted at the
  next start, and Transfers says it could not be finished. The original is not touched.
- Show in Folder looks in the list of last time first, and says that a file is gone only when the place has answered.
- `RESUMED=` of a walk uses the app that is on the phone: after somebody else's walk that is another build.
- The emulator's decoder plays no film the emulator recorded, so the walk's film is sound without a picture.

## For the Mac

- On this device “Uploaded” is odd for what was pasted or shared in: Android says “Added” there, and proposes it for
  This iPhone and This iPad too.
