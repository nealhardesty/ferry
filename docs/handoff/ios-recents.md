# Handoff: the next file from Recents and Favorites, and Show in Folder

What it does: SPEC §16.2, "The next file" and "Show in Folder"; for thumbnails SPEC §9.6, "How sharp". Built 2027-01-01
on the branch `ios-recents`.

| File in `apple/Ferry` | What it does |
|---|---|
| `Features/Browse/FilePlaces.swift` | `BrowseServices.open(_ place:in:)`: every file that is opened by its place goes through it. `filesBeside`: its folder as last listed. `showInFolder`, `showsInFolder` (a row's menu), `bringsIntoSight` (the scrolling) |
| `Features/Browse/FolderModel.swift` | `bring`, `seek`: pages on from the cache until the file is there, shows hidden files for the moment, says when it is not there. `marked` |
| `Features/Browse/FolderViews.swift` | `ItemInteractions` and `GridCell` draw the mark |
| `Shared/Files/FileIcon.swift`, `Services/ThumbnailStore.swift` | The small thumbnail first, a large one cut to the square once the cell stays |

## Rules to keep

- **A row that opens a file by its place uses `services.open(place, in: pane)`**, and its button
  `.showsInFolder(place, in: pane, services)`. Then both come along by themselves. Files over SSH need nothing more.
- **Never ask a server for the list of files beside one.** `filesBeside` uses `.cacheOnly`, and reads only a folder on
  the device or in iCloud Drive.
- **Cancelling a Swift task does not end a call into the core**, so a wait with a limit is a race (`answer(within:)`),
  not a cancel.
- **Something above a folder's files goes into the header in `FolderScreen`**, an inset of the list. Then it may come
  late and covers nothing.

## Tests

`FilePlacesTests`, `SharpThumbnailTests`, `FilePlacesFlowTests`, and two in `GitFlowTests` (`…ThatComesLate…`). For
them the stand-in core has `-FerryPreviewRoll YES` (a folder of 100 pictures, one in Recents and one in Favorites) and
`-FerryPreviewLate 0.5` (what stands above a folder comes half a second after a finger came down).

