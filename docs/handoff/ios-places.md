# Handoff: ios-places

What a location is called, and taking a whole place at once. The rules are in SPEC §8.1 and §22.3.

## What exists

| Part | Where | Try it |
|---|---|---|
| The name of a picked folder; never a silent "Documents" | `Shared/Setup/PickedPlace.swift` (`PickedPlace`, `PickedName`), `SetupSession.addPickedFolder` | Add Location › A Folder from Files |
| The one question, and the system's picker, from any screen | `Shared/Setup/FolderAsking.swift` | The same, with another app's folder |
| A location already called "Documents" or an ID put right after launch | `SetupSession.namePickedFolders` | An install that has one |
| What the system answered, in the diagnostic report | `Shared/Setup/FolderFacts.swift`, `DiagnosticReport.swift` | Settings › Diagnostics › Diagnostic Report: each picked location's line, and "Folders picked last" |
| "Ferry on My iPhone", "Ferry in iCloud Drive"; old default names renamed at launch | `DeviceFolderName.own`, `SetupSession.fitOwnFolderNames` | Any launch |
| Use All of iCloud Drive, Use All of On My iPhone | `Shared/Setup/WholePlaces.swift`, `SetupSession.useAll(of:)` | Add Location; Welcome's third step; the card in Browse |
| The card | `WholePlacesCard`, shown until closed on an install past Welcome | `-FerryWelcome card` |

`SetupSession.ownFolderName` is still "On My iPhone": the place, for telling the way in the Files
app. `SetupSession.ownLocationName` is the location's name. Do not mix them.

## What the owner should do on the device

1. Open Ferry. The location called "Documents" is asked about once: type the app's name.
2. Add one more folder of another app with A Folder from Files.
3. Settings › Diagnostics › Diagnostic Report › Share. The lines that say `localized name …` settle
   what a device answers. They hold no name.
4. Try Use All of On My iPad and Use All of iCloud Drive, and say whether Open could be tapped at the top.

## Tests

`make ios-test ONLY=FerryTests/PickedNameTests,FerryTests/WholePlaceTests` and
`ONLY=FerryUITests/PlacesFlowTests`. Two of its tests use the stand-in core, whose picker chooses at
once. The other two use the real core and the system's own picker, at the top of On My iPhone; they
skip when that cannot be reached. No test opens another app's folder: no simulated touch did so.

`-FerryPreviewCore YES` shows the card only with `-FerryWelcome card`. In the interface tests
`deviceFolder` is "Ferry on My iPhone" (the location) and `wholeDevice` is "On My iPhone" (the place).

## Not known

- Everything about a device: what the system answers for an app's folder, whether the top of On My
  iPad or of iCloud Drive can be chosen, whether the picker opens where it is pointed.
- The icon of another app: no public interface gives it, so none is shown.
- A folder in `File Provider Storage` may be On My iPhone's own or another app's; the path does not say.

## Wanted elsewhere

- `scripts/words/retired.tsv`: the advice for "Ferry's own folder" says "On My iPhone / On My iPad";
  it should say "Ferry on My iPhone / Ferry on My iPad".
- `Shared/Syncs/SyncEntry.swift`: "Mirror to On My iPhone…" could say "Mirror to Ferry on My iPhone…",
  as "Sync to …" now does. An interface test has the words.

## What surprised me

- An app's folder shows in the picker only when the built `Info.plist` has `UIFileSharingEnabled`.
  Xcode ignores `INFOPLIST_KEY_UIFileSharingEnabled`.
- A picker that is not pointed anywhere opens where it was last, which can be Ferry's own folder.
- The diagnostic report's own test bans "/var/" and "Documents", but only a simulator on which a
  folder had really been picked showed that the new lines had them.
