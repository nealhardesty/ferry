# Handoff: git-app

Git and GitHub in the iPhone and iPad app (ROADMAP phase 5, SPEC §11). Started 2026-12-28.

## The screens

| Screen | Reached by | Holds |
|---|---|---|
| Add a repository | Add Location › Git Repository | Your GitHub repositories (search; one tap clones), or an address with user name and token. Options: where it goes (`Repositories` in Ferry's own folder), recent history only. Progress with Cancel, then the repository opens in Browse |
| A folder in a repository | Browse | A bar under the path: the branch and how things stand (opens Repository), and the one Sync button. Status icons for changed, new and conflicted files where sync's are |
| Repository | The bar; a sheet with its own stack, the same on iPhone and iPad | Sync, what needs attention, Changes, History, Branches, Pull Requests (GitHub only), its settings |
| Changes | Repository | Message and Commit at the top; staged and not staged; a tap on a file shows its changes; Discard asks once. With nothing staged the button is Commit All |
| A file's changes | Changes, a commit, a pull request | Wrapped lines with numbers and + or − signs, never color alone |
| History, a commit | Repository | Paged; commits not pushed yet are marked |
| Branches | Repository | Switch by a tap; New Branch makes one and switches to it |
| Both changed | A sync that conflicts | The files, and one button: push to a new branch, then the pull request form already filled in (GitHub), or the push alone |
| Pull requests | Repository | Open and closed; one with description, comments, checks, files; New; Open in GitHub |
| Git and GitHub | Settings | The account (code or token), author name and email, commit message |

Success is said in the bar for a few seconds. The only confirmations are Discard, Remove and Sign Out. A first commit with no name and email asks for them once, then goes on.

## Where it is

- `Core/GitCore.swift` is the app's own idea of git: values and one protocol, part of `CoreClient`. `LiveCore+Git.swift` is the only file that knows the core's types; `PreviewCore+Git.swift` and `PreviewGit.swift` are the stand-in, which keeps real file trees and commits.
- `Features/Git/`: `GitSession` (what is known of every repository, and the runs), `GitHost` (puts it in the environment, outside every sheet), one file a screen.
- `FerryError+GitWords.swift` has words for the core's git and GitHub codes. A code it does not know gets the core's own sentence.
- Browse: `RepositoryBar` in the folder's header; the marks come from `GitSession.mark`, in the slot of the sync marks.
- Automatic sync is the core's. The app watches the folders of repositories that sync after changes (`FolderWatchers`), and asks for the next wake when a schedule changes.
- `Resources/Acknowledgements-libgit2.txt` is libgit2's `COPYING`, unchanged. A unit test fails when the version of libgit2 moves on without it.

## Running and testing it

- Stand-in: `-FerryPreviewCore YES -FerryPreviewScenario git -FerryWelcome skip`, and `-FerryGit 1:changes` (or `history`, `branches`, `conflict`, `requests`, `request`, `new-request`, `settings`, `diff`, `commit`) to open a screen. Repositories 1 (GitHub), 2 (conflicts on Sync), 3 (an unfinished rebase). The token `wrong` is refused. `-FerryGitHubCode NO` is a build with no client ID.
- `FerryTests/GitTests` and `FerryUITests/GitFlowTests` need nothing. `FerryTests/GitLiveTests` and `GitFlowTests.testARealServerFromCloneToSync` need `make git-stores-up`, and skip without it.

## What was surprising

- A static library cannot name the system libraries it needs. libgit2 wants zlib and iconv, so `scripts/bindings/apple.sh` writes them into the generated package.
- iOS offers to save a password the moment a password field leaves the screen with text in it, whatever became of the sign-in. So the address form keeps the same field while it clones, and every form empties the token before it closes.
- The interface tests' own screenshots leave a password field blank even when it holds text; `simctl io screenshot` shows the dots.
- A sheet shown with `.sheet(item:)` empties its item as it closes, before a button's own work has run. Whatever the answer needs is kept elsewhere (the certificate's fingerprint was lost this way, and only the live interface test saw it).
- `-FerryBrowse` on an iPhone draws the path over the search field, in every folder and not only a repository's. Reached by tapping, the folder is drawn right.
- libgit2 reads `mach_absolute_time`, one of Apple's required-reason APIs. `make ios-release-check` refused the build until the app's privacy manifest named it (35F9.1). For whoever owns SPEC §19.2: its row on the privacy manifests should now add the system boot time to the app's list.

## Rows with a long-press menu (after 0.8.0)

A press as long as a menu takes never opens the row, however busy the device (SPEC §17.1). `apple/Ferry/Shared/RowPress.swift` has two parts, and a new row with a `contextMenu` needs one of them: `.buttonStyle(.row)` for a `Button`, `.linkRow()` for a `NavigationLink`. `RowPressFlowTests` shows the fault's circumstances on purpose with `-FerryPressStall`: when the app stops, for how long, and how long it takes over the menu. The row's own action comes after the menu's work, so nothing there may be measured by the clock (2026-12-30). Only a finger is refused; `-FerryPressHeld`, `-FerryPressKey` and `-FerryPressActivates` (debug builds) let the tests press a key and activate a row while a refusal lasts.

## Waiting in the interface tests

Every wait goes through `apple/FerryUITests/Patience.swift`: `appears()`, `goes()`, `becomes("value == '1'")`, `isReady(in:)` and `Patience.until`. Use no `waitForExistence` and no `XCTWaiter` in a test. Patience is 40 seconds, 90 when `CI` is set, and is spent on answered looks, not by the clock. `isReady` also wants an element that is on the screen and has stopped moving.

`launch(_:)` compares the number of `-Ferry…` arguments it sent with what the app says it was given (the state of a system notification the two processes share, debug builds only), and starts the app once more when they differ. The log then says `LAUNCH ARGUMENTS LOST`. A run that says it often has something to look into. `PatienceTests` proves both, and that a missing or covered button still fails.

## Not done, and not proven

- **Nothing has been tried against GitHub itself**: not the code sign-in, not a token, not a pull request. All of those are proven over the stand-in core only.
- Automatic sync is the core's and is tested there. In the app only the choice of folders to watch is tested, not a run that starts by itself.
- Not tried on a device. `make ios-release-check` passes, on an unsigned Release build.
- Over the real core the app has cloned only whole repositories into the default place. Recent History Only and another location are tried over the stand-in core, and in the core's own tests.
- `git.remote.emptied` (a server that lost every branch) has its words and a unit test for them; no app test empties a real server.
- Adding a repository that is already on the device is offered in its folder; the core's `find_repos`, `set_repo_remote` and `set_repo_certificate` have no screen. A server whose certificate changes later needs the repository removed and cloned again.
- Conflicts inside files are not resolved in Ferry: the way out is a branch and a pull request, as SPEC §11.2 says.
- “…” in a folder shown as a slideshow still closes, or misses the tap, when the first picture arrives (SPEC §27, 2026-12-29); the list, icons, tree and an empty folder keep it (`testTheFoldersMenuStaysWhenTheListingArrives`).
- A clone kept in another place (Keep It In) was not opened when it was done: the setup screens' list leaves out folders of other places (repaired 2026-12-30, `SetupOpenRequests`).
- Stand-in: `-FerryPreviewExtras YES -FerryGitInside YES` adds a repository kept inside another place (“moorings” in “Work”).
- A drag that begins at the foot of an iPad's screen is the system's (Home Screen, dock): tests that scroll a pane begin 70 pt above it. Get Info is also a button out of sight, for its keys: `rowMenuSign` tells whether a row's menu is up.
- Interface tests: `Patience` takes a question XCUITest gave up on as a look without an answer, two in a row at most; `-FerryFreshStart YES` also forgets the remembered panes, in the app's settings and in the window's own memory.
- The line with the path was once drawn over the search field in a slideshow, on an iPhone on 2026-12-29 (0.9.0's code), and was once blank in a list. By reading, not proven: it scrolls sideways, and with no list on the screen the bar takes it for the scrolling view it belongs to. Since 0da11da there is always a list, except in a slideshow.

## Contrast, for later

What the accessibility audit said about contrast on 2026-12-29, at 3ea21fb, on simulators: iPhone 18 Pro and iPad Pro 11-inch (M5), in the simulators' default appearance, over the stand-in core. Nothing here is fixed, and nobody has gone through it.

- The audit reports "failed" or "nearly passed" and no ratio, so there are none here. They need measuring, for instance in the pictures the audit keeps with its results.
- `AccessibilityAuditTests` lists contrast and does not fail on it. The audit measures pixels, and it also names text that is passing under the glass of a bar, or a control on the screen behind a sheet, so a row is a place to look and not a proven fault. The list differs from run to run.
- `-xxxl` is the screen at the largest text size. A screen with no device beside it was named on both. Text in square brackets is the control's identifier.

| Element | Failed on | Nearly passed on |
|---|---|---|
| (no element named) | browse-home (iPad), browse-home-xxxl (iPad), conflict (iPad), conflicts (iPad), conflicts-xxxl (iPad), folder (iPad), folder-icons (iPad), folder-slideshow (iPad), folder-slideshow-xxxl (iPad), folder-tree (iPad), folder-xxxl (iPad), git-changes (iPad), git-commit (iPad), git-diff (iPad), git-folder (iPad), git-request (iPad), issues (iPad), locked-vault-xxxl (iPad), new-sync-xxxl (iPad), new-vault-xxxl (iPad), one-tap-sync-xxxl (iPad), places (iPad), places-xxxl (iPad), plan (iPad), plan-xxxl (iPad), recents (iPad), recents-xxxl (iPad), security-xxxl (iPad), syncs (iPad), syncs-xxxl (iPad), trash (iPad), trash-xxxl (iPad), vaults (iPad) | browse-home (iPad), conflict (iPad), conflicts (iPad), folder (iPad), folder-icons (iPad), folder-slideshow (iPad), folder-tree (iPad), git-branches (iPad), git-changes (iPad), git-commit (iPad), git-diff (iPad), git-folder (iPad), git-history (iPad), git-request (iPad), issues (iPad), places (iPad), plan (iPad), recents (iPad), syncs (iPad), trash (iPad), vaults (iPad) |
| Remove from Ferry… | browse-home, conflict (iPad), conflict-xxxl (iPad), folder-icons (iPad), folder-icons-xxxl (iPad), folder-tree (iPad), folder-tree-xxxl (iPad), git-folder (iPad), issues (iPad), issues-xxxl (iPad), places (iPhone), recents (iPad), sync-detail (iPad), sync-detail-xxxl (iPad), syncs (iPad), trash (iPad), vaults (iPhone) | browse-home (iPad), conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), places (iPhone), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Show or Hide the Sidebar | browse-home-xxxl (iPad), conflict-xxxl (iPad), conflicts (iPad), conflicts-xxxl (iPad), folder (iPad), folder-icons-xxxl (iPad), folder-slideshow (iPad), folder-slideshow-xxxl (iPad), folder-tree (iPad), folder-tree-xxxl (iPad), folder-xxxl (iPad), git-folder-xxxl (iPad), issues-xxxl (iPad), plan-xxxl (iPad), recents-xxxl (iPad), sync-detail-xxxl (iPad), syncs-xxxl (iPad) | conflict (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Go to Recents | conflicts-xxxl (iPad), folder (iPad), folder-icons-xxxl (iPad), folder-slideshow (iPad), folder-slideshow-xxxl (iPad), folder-tree (iPad), folder-tree-xxxl (iPad), folder-xxxl (iPad), git-folder-xxxl (iPad), issues-xxxl (iPad), plan-xxxl (iPad), recents-xxxl (iPad), sync-detail-xxxl (iPad), syncs-xxxl (iPad) | conflict (iPad), conflicts (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| 2 | browse-home (iPad), conflict (iPad), conflicts (iPad), folder (iPad), folder-icons (iPad), folder-slideshow (iPad), folder-tree (iPad), issues (iPad), plan (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) | settings |
| Go to Browse | conflicts-xxxl (iPad), folder-icons-xxxl (iPad), folder-slideshow (iPad), folder-slideshow-xxxl (iPad), folder-tree (iPad), folder-tree-xxxl (iPad), folder-xxxl (iPad), issues-xxxl (iPad), plan-xxxl (iPad), recents-xxxl (iPad), sync-detail-xxxl (iPad), syncs-xxxl (iPad) | conflicts (iPad), folder (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Go to Syncs | conflicts-xxxl (iPad), folder-icons-xxxl (iPad), folder-slideshow (iPad), folder-slideshow-xxxl (iPad), folder-tree (iPad), folder-tree-xxxl (iPad), folder-xxxl (iPad), issues-xxxl (iPad), plan-xxxl (iPad), recents-xxxl (iPad), sync-detail-xxxl (iPad), syncs-xxxl (iPad) | conflicts (iPad), folder (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Sync Now | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, folder-xxxl (iPad), git-folder-xxxl (iPhone), syncs | git-folder, sync-detail |
| Syncing… | folder, folder-icons, folder-icons-xxxl (iPhone), folder-slideshow, folder-tree | folder-icons (iPhone) |
| Up to date | browse-home (iPad), conflict (iPad), folder-icons (iPad), folder-tree (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |  |
| Done [git.done] | git-repository, git-repository-xxxl, git-unfinished, git-unfinished-xxxl |  |
| New Folder | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, folder-xxxl (iPad), git-folder-xxxl (iPhone) | folder (iPad), git-folder |
| Slideshow | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, folder-xxxl (iPad), git-folder-xxxl (iPhone) | git-folder |
| Delete | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Get Info | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Icons | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| New File | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Paste | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Preview | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Refresh | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Select All | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Show Hidden Files | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | folder (iPad), git-folder |
| Transfers | folder-icons (iPhone), folder-icons-xxxl (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| List | folder-icons (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Tree | folder-icons (iPhone), folder-slideshow, folder-slideshow-xxxl, git-folder-xxxl (iPhone) | git-folder |
| Nextcloud · Can't reach it | conflict-xxxl (iPad), folder-icons-xxxl (iPad), folder-tree-xxxl (iPad), issues-xxxl (iPad), sync-detail-xxxl (iPad) | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Sync | git-folder (iPad), git-unfinished, git-unfinished-xxxl | git-folder (iPhone), git-repository |
| Cancel [vault.create.cancel] | new-vault, new-vault-xxxl |  |
| Clear Finished [transfers.clear] | transfers, transfers-xxxl |  |
| Commit Staged [git.commit] | git-changes, git-changes-xxxl |  |
| Done [viewer.done] | text-viewer, text-viewer-xxxl |  |
| Empty… [trash.emptyall] | trash, trash-xxxl |  |
| Finished | transfers, transfers-xxxl |  |
| Finished with problems · Dec 22, 2026 at 6:03 AM | transfers, transfers-xxxl |  |
| Open [git.request.create] | git-new-request, git-new-request-xxxl |  |
| Play or Pause | folder-slideshow, folder-slideshow-xxxl |  |
| Previous | folder-slideshow, folder-slideshow-xxxl |  |
| Show Controls | folder-slideshow, folder-slideshow-xxxl |  |
| Stage [git.diff.stage] | git-diff, git-diff-xxxl |  |
| Start Syncing [newsync.start] | new-sync, new-sync-xxxl |  |
| Stop [plan.cancel] | plan, plan-xxxl |  |
| Cancel [connection.add.cancel] | add-location, add-location-xxxl (iPhone) |  |
| Cancel [newsync.cancel] | new-sync, new-sync-xxxl (iPhone) |  |
| Cancel [vault.unlock.cancel] | locked-vault, locked-vault-xxxl (iPad) |  |
| Next | folder-slideshow (iPhone), folder-slideshow-xxxl |  |
| (free space) [folder.free] | folder-icons (iPhone), git-folder (iPhone) | folder (iPad), folder-icons (iPad), folder-tree (iPad), git-folder |
| 28 bytes · Dec 20, 2026 | folder (iPhone), folder-tree (iPhone) |  |
| 8.1 MB · Dec 20, 2026 | folder (iPhone), folder-tree (iPhone) |  |
| Choose both folders first. [newsync.why-not] | new-sync (iPad), new-sync-xxxl (iPhone) | new-sync (iPhone) |
| Clear [recents.clear] | recents (iPhone), recents-xxxl (iPhone) |  |
| Done [settings.done] | settings (iPhone), settings-xxxl (iPhone) |  |
| Done [sheet.done] | drive-wizard (iPhone), drive-wizard-xxxl (iPad) |  |
| Done [transfers.done] | transfers-xxxl |  |
| Done · Dec 22, 2026 at 5:01 AM | transfers |  |
| Edit [editor.edit] | text-viewer (iPhone), text-viewer-xxxl (iPad) |  |
| Edit [syncdetail.edit] | sync-detail (iPhone), sync-detail-xxxl (iPad) |  |
| Kept in NAS | locked-vault (iPhone), locked-vault-xxxl (iPhone) | locked-vault (iPad) |
| Moving “Receipts” | transfers |  |
| Open | conflict | git-request (iPhone) |
| Papers [vault.unlock.name] | locked-vault (iPhone), locked-vault-xxxl (iPhone) |  |
| Scans | browse-home (iPhone), new-sync (iPad) |  |
| Shopping.txt | folder (iPhone), folder-tree (iPhone) |  |
| Stop | syncs |  |
| Syncing Photos to NAS · 19 of 24 | folder-icons (iPad), trash (iPad) |  |
| Syncing Photos to NAS · 7 of 24 | issues (iPhone), recents (iPhone) |  |
| There is no recovery key and no way to reset this password. If it is forgotten, nobody can open the vault: not you, not Ferry, not Cryptomator. | new-vault |  |
| Timetable 2026.pdf | browse-home-xxxl (iPhone), folder-tree (iPhone) |  |
| Unlock and Sync | syncs |  |
| Unlock with Face ID from now on | locked-vault (iPhone), locked-vault-xxxl (iPhone) |  |
|   | conflict (iPhone) |  |
| # Itinerary | conflict (iPhone) |  |
| + | conflict (iPhone) | conflict (iPhone) |
| .gitignore | git-folder-xxxl (iPhone) | git-folder |
| 1 | conflict (iPad) |  |
| 1.2 MB | folder-icons-xxxl (iPhone) | folder-icons |
| 10 | conflict (iPad) |  |
| 11 | conflict (iPad) |  |
| 12 | conflict (iPad) |  |
| 13 | conflict (iPad) |  |
| 14 | conflict (iPad) |  |
| 14 lines only in Travel | conflict (iPhone) |  |
| 2 MB | folder-icons (iPhone) | folder-icons |
| 2 files Ferry could not copy | syncs-xxxl (iPhone) |  |
| 2 problems | syncs (iPad) |  |
| 2.7 MB | folder-icons (iPhone) | folder-icons (iPad), trash |
| 3 | conflict (iPad) | git-repository |
| 3 changes | git-folder (iPad) | git-folder (iPhone) |
| 3 conflicts | syncs (iPad) |  |
| 3.3 MB | folder-icons (iPhone) | folder-icons (iPad) |
| 4 | conflict (iPad) | git-diff (iPhone) |
| 5 | conflict (iPad) | git-diff (iPhone), settings |
| 6 | conflict (iPad) | git-diff (iPhone) |
| 7 | conflict (iPad) | git-diff (iPhone) |
| 8 | conflict (iPad) |  |
| 9 | conflict (iPad) |  |
| A Mac, a Windows PC or a NAS on your network or tailnet. | add-location (iPad) |  |
| A New Folder in Ferry | new-sync (iPhone) |  |
| A vault. Files are encrypted as they arrive. | new-sync-xxxl (iPhone) | new-sync |
| Add Location… | new-sync (iPad) | new-sync (iPhone) |
| An empty file would replace this | conflicts (iPhone) |  |
| Any folder in Files: another app's, iCloud Drive, a USB drive. | add-location-xxxl (iPad) | add-location |
| Before you rely on it | new-vault (iPhone) |  |
| Both ways | sync-detail (iPhone) | sync-detail (iPad) |
| Buoy 7.png | folder-icons-xxxl (iPhone) |  |
| Changes Only | plan (iPhone) |  |
| Choose a password | new-vault (iPhone) |  |
| Copy to NAS · 1.2 MB | plan (iPhone) |  |
| Copy to NAS · 1.5 MB | plan (iPhone) |  |
| Dec 22, 2026 | folder-xxxl (iPhone) | folder (iPhone), folder-tree (iPhone), git-folder |
| Each is still where it was. See why, and what to do. | syncs-xxxl (iPhone) | syncs |
| Ferry deck.png · 3 of 24 · 5.6 MB of 69.7 MB | plan-xxxl (iPhone) |  |
| Ferry on My iPad | git-folder (iPad) | browse-home (iPad), conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Ferry on My iPhone | sync-detail (iPhone) | browse-home (iPhone) |
| Fog.png | folder-icons-xxxl (iPhone) |  |
| Folder | new-vault-xxxl (iPhone) | folder-tree (iPad) |
| Four or more unrelated words make a password that is strong and easy to type. | new-vault (iPhone) | new-vault (iPad) |
| Home NAS · Tailscale when away | browse-home (iPhone) | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| In Travel · first seen 6 days ago · name_not_allowed | issues-xxxl (iPhone) | issues |
| In the Files app, under On My iPhone › Ferry. Other apps can open and save there. | new-sync (iPhone) |  |
| In the Files app: On My iPhone › Ferry. Other apps can open and save here. | sync-detail (iPhone) |  |
| Itinerary.md | conflicts (iPhone) |  |
| Keep the Version in NAS [conflicts.keephub] | conflicts (iPhone) |  |
| Location | new-vault-xxxl (iPhone) |  |
| Lock All Vaults | vaults-xxxl (iPad) | vaults |
| Locked. Tap to unlock it, then choose it. | new-sync-xxxl (iPhone) | new-sync |
| Mirror of Ferry on My iPhone in Papers | syncs (iPhone) |  |
| Music | folder-tree-xxxl (iPhone) |  |
| NAS › Documents · last week | recents-xxxl (iPhone) | recents |
| New in Ferry on My iPhone | plan (iPhone) |  |
| Nextcloud | sync-detail (iPhone) | places (iPhone) |
| Notes | folder-tree-xxxl (iPhone) |  |
| Nothing has been changed. This is what a run would do now. [plan.headline] | plan-xxxl (iPhone) | plan |
| On My iPad › Ferry is already in Ferry. A folder from Files syncs only while Ferry is open. | add-location-xxxl (iPad) | add-location (iPad) |
| One folder now holds an empty file where the other has content. That usually means a write failed somewhere, so Ferry replaced nothing. | conflicts (iPhone) | conflict |
| Only the account that makes this client can sign in with it, and Google does not let that be changed later. For a second account's Drive, choose “More than one account” above. [drive.step.personalClient.caution] | drive-wizard (iPad) |  |
| Papers | browse-home (iPhone) |  |
| Photos | folder-tree-xxxl (iPhone) |  |
| Photos/Harbour at dawn.png | plan (iPhone) |  |
| Photos/Lighthouse.png | plan (iPhone) |  |
| Preview Changes | sync-detail-xxxl (iPhone) |  |
| Review | syncs (iPad) |  |
| Scans.zip | folder-tree (iPhone) |  |
| Stage All [git.stage-all] | git-changes (iPhone) | git-changes (iPad) |
| Synced 12 minutes ago | sync-detail (iPhone) | sync-detail (iPad) |
| Synced just now | folder-tree (iPad) |  |
| Syncing Photos to NAS · 18 of 24 | folder-slideshow (iPad) |  |
| Syncing Photos to NAS · 23 of 24 | git-folder (iPad) |  |
| Syncing Photos to NAS · 3 of 24 | recents (iPhone) |  |
| Syncing Photos to NAS · 4 of 24 | issues (iPhone) |  |
| Syncing Photos to NAS · 9 of 24 | git-folder (iPad) |  |
| Syncs when open [syncs.when.Papers backup] | syncs (iPhone) | syncs (iPad) |
| Travel | new-sync-xxxl (iPhone) | conflict (iPad) |
| Travel is a mirror of NAS, and it holds this file, which Ferry never copied there. A mirror would remove it, so Ferry kept it and is asking. | conflicts-xxxl (iPhone) | conflicts (iPhone) |
| Travel plans | conflicts (iPhone) | conflicts (iPhone), issues |
| Travel · December 29, 2026 · 9 kB [trash.day] | trash-xxxl (iPhone) | trash |
| Unaudited: keep a second copy | new-vault (iPhone) |  |
| Unlock [vault.unlock.confirm] | locked-vault (iPad) |  |
| Unstage All [git.unstage-all] | git-changes (iPhone) | git-changes (iPad) |
| Vault, locked | browse-home (iPhone) | browse-home (iPad), conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Waiting for “Papers” to be unlocked | syncs (iPhone) |  |
| Where its files go | new-vault-xxxl (iPhone) | new-vault |
| Why Ferry asks for this | drive-wizard-xxxl (iPad) |  |
| Windows or NAS Share (SMB) | add-location (iPad) |  |
| With this | new-sync (iPhone) |  |
| · | vaults (iPhone) |  |
| #12 · alex-example · Dec 22, 2026 |  | git-requests |
| .tidewatch |  | folder (iPhone), folder-tree (iPhone) |
| 1 lines added, 0 removed |  | git-commit (iPhone) |
| 1.5 MB |  | folder-tree (iPad) |
| 1.5 MB · Dec 20, 2026 |  | folder (iPhone), folder-tree (iPhone) |
| 1.8 MB |  | folder-icons |
| 1.9 MB |  | folder-icons |
| 10 items |  | folder (iPad), folder-tree (iPad) |
| 10 lines added, 0 removed |  | git-commit (iPhone) |
| 111 bytes · Dec 22, 2026 |  | git-folder |
| 12 bytes |  | folder-tree (iPad) |
| 12 bytes · Dec 20, 2026 |  | folder (iPhone), folder-tree (iPhone) |
| 12 items, each with its reason |  | plan (iPhone) |
| 184 kB |  | conflicts (iPhone) |
| 2 lines added, 1 removed |  | git-request (iPhone) |
| 2 need attention |  | browse-home (iPad), conflict (iPad), conflicts (iPad), folder (iPad), folder-icons (iPad), folder-slideshow (iPad), folder-tree (iPad), issues (iPad), plan (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| 2, 1 unlocked |  | places |
| 2.2 MB |  | folder-icons |
| 2.7 MB · was in Travel · removed last week · deleted permanently on Jan 19, 2027 |  | trash |
| 2.9 MB |  | folder-icons |
| 20 bytes · Dec 22, 2026 |  | git-folder |
| 28 bytes |  | folder-tree (iPad) |
| 3 changes [git.standing] |  | git-repository |
| 3 kB · was in Travel · removed 1 hour ago · deleted permanently on Jan 28, 2027 |  | trash |
| 310 kB |  | folder-tree (iPad) |
| 34.9 MB |  | plan (iPhone) |
| 4 hours ago |  | conflict |
| 4 kB |  | conflict, sync-detail (iPad) |
| 47 bytes · Dec 22, 2026 |  | git-folder |
| 514 bytes |  | folder-tree (iPad) |
| 514 bytes · Dec 20, 2026 |  | folder (iPhone), folder-tree (iPhone) |
| 6 items |  | git-folder |
| 6 kB · was in Travel · removed 1 hour ago · deleted permanently on Jan 28, 2027 |  | trash |
| 64 bytes · Dec 22, 2026 |  | git-folder |
| 7 bytes · Dec 22, 2026 |  | git-folder |
| 8.1 MB |  | folder-tree (iPad) |
| 9 items |  | folder-icons |
| A change in either folder is copied to the other. |  | sync-detail (iPad) |
| A pull request needs a branch of its own. Make one in Branches, commit there, and sync. |  | git-new-request |
| A vault is an encrypted folder. Cryptomator on a Mac or PC can open it too. |  | new-vault |
| Add Another Folder… |  | sync-detail (iPad) |
| Adds from Scans to Ferry on My iPad |  | syncs (iPad) |
| Alex Example · Dec 20, 2026 |  | git-history (iPhone) |
| Another tool started this and did not finish. Finish it there. Until then Ferry only opens the folder. |  | git-unfinished |
| App Lock |  | security |
| App Lock hides what is on screen. When it applies, every vault locks and Ferry's picture in the app switcher is blanked. |  | security |
| App Lock off |  | settings |
| Archive |  | folder-tree (iPad), plan (iPhone), vaults (iPhone) |
| Ask for Face ID to open Ferry |  | security |
| At Google |  | drive-wizard |
| Backblaze |  | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), places (iPhone), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Both versions are safe. Choose which to keep. |  | syncs |
| Can't reach it |  | places (iPhone) |
| Changed |  | folder-tree (iPad) |
| Changed Dec 28, 2026 at 7:57 AM |  | conflict (iPad) |
| Changed Dec 28, 2026 at 8:51 AM |  | conflict (iPhone) |
| Changed Dec 29, 2026 at 5:57 AM |  | conflict (iPad) |
| Changed Dec 29, 2026 at 6:51 AM |  | conflict (iPhone) |
| Changed Dec 29, 2026 at 7:51 AM |  | conflicts (iPhone) |
| Changed · Sources |  | git-changes (iPad), git-request (iPhone) |
| Checks |  | git-request (iPhone) |
| Choose a location or a favorite from the sidebar. |  | browse-home (iPad) |
| Collapse All |  | folder-tree (iPhone) |
| Connected · last week |  | places (iPhone) |
| Connections |  | places (iPhone) |
| Dec 20, 2026 |  | folder (iPhone), folder-tree (iPhone) |
| Dec 20, 2026 at 10:00 PM |  | folder-tree (iPad) |
| Dec 20, 2026 at 11:30 AM |  | folder-tree (iPad) |
| Dec 20, 2026 at 1:00 PM |  | folder-tree (iPad) |
| Dec 20, 2026 at 2:30 PM |  | folder-tree (iPad) |
| Dec 20, 2026 at 4:00 PM |  | folder-tree (iPad) |
| Dec 20, 2026 at 5:30 PM |  | folder-tree (iPad) |
| Dec 20, 2026 at 7:00 PM |  | folder-tree (iPad) |
| Dec 21, 2026 |  | folder, folder-tree (iPhone) |
| Dec 21, 2026 at 10:00 AM |  | folder-tree (iPad) |
| Dec 21, 2026 at 11:30 PM |  | folder-tree (iPad) |
| Dec 22, 2026 at 5:30 AM |  | folder-tree (iPad) |
| Does what the Sync button does: commits what changed, and pulls and pushes. If both have changed the same files it pushes nothing and tells you. |  | git-repository-settings |
| Each is deleted permanently on the date beside it. Putting one back returns it to where it was; the next run treats it as a new file there. |  | trash |
| Empty (0 bytes) |  | conflict |
| Everything in iCloud Drive. Tap Open when it appears. |  | add-location |
| Failed |  | git-request (iPhone) |
| Favorites |  | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Ferry asks to use the local network, to find file servers that announce themselves. |  | add-location |
| Ferry never renames a file to make it fit. These stay where they are and are not synced, until the name or the file changes. Everything else in the sync is copied as usual. |  | issues |
| Ferry on My iPad · last week |  | recents (iPad) |
| Ferry on My iPad › Photos · last week |  | recents (iPad) |
| Ferry on My iPad › Projects · 2 weeks ago |  | recents (iPad) |
| Ferry on My iPhone · last week |  | recents (iPhone) |
| Ferry on My iPhone › Photos · last week |  | recents (iPhone) |
| Ferry on My iPhone › Projects · 2 weeks ago |  | recents (iPhone) |
| Ferry's folder in iCloud Drive. It appears in the Files app and on your other devices. |  | add-location |
| Ferry's vault code is unaudited. Keep a second copy of what you put in a vault. |  | vaults |
| Ferry’s Access on GitHub |  | git-settings |
| File |  | folder-tree (iPad) |
| Files |  | git-commit (iPhone), git-request (iPhone), recents (iPhone) |
| Files kept at the top of On My iPad, not in a folder of an app. Tap Open at the top. |  | add-location (iPad) |
| Files kept at the top of On My iPhone, not in a folder of an app. Tap Open at the top. |  | add-location (iPhone) |
| Fog.png · 5 of 24 · 9.1 MB of 69.7 MB |  | plan (iPhone) |
| Folders |  | recents, sync-detail |
| Get Started [welcome.start] |  | welcome |
| GitHub |  | git-settings |
| Harbour at dawn.png · 12 of 24 · 35.5 MB of 69.7 MB |  | plan (iPhone) |
| Home NAS |  | places (iPhone) |
| How long a vault stays unlocked without use. A vault can have a time of its own. |  | security |
| In NAS · first seen 2 days ago · link |  | issues |
| In a folder's menu, “Sync to …” makes a sync in one tap: the folder here, and a folder of the same name there, kept the same both ways. A folder on a server always comes to On My iPad. If a folder of that name is already there and the two are different, Ferry asks before it changes anything. |  | one-tap-sync (iPad) |
| In a folder's menu, “Sync to …” makes a sync in one tap: the folder here, and a folder of the same name there, kept the same both ways. A folder on a server always comes to On My iPhone. If a folder of that name is already there and the two are different, Ferry asks before it changes anything. |  | one-tap-sync (iPhone) |
| In the Files app: On My iPad › Ferry. Other apps can open and save here. |  | sync-detail (iPad) |
| Keep Both [conflicts.keepboth] |  | conflicts (iPhone) |
| Keep the Version in Travel [conflicts.keeptarget] |  | conflicts (iPhone) |
| Kind |  | folder-tree (iPad) |
| Last run |  | sync-detail |
| Last synced last week |  | git-repository |
| Learn More in Help |  | git-repository, git-settings, git-unfinished, security, vaults |
| Left empty, they are as in Settings › Git and GitHub. |  | git-repository-settings |
| Line 4 |  | git-diff |
| Locations |  | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Lock All Vaults Now |  | security |
| Locked |  | vaults (iPhone) |
| Look for Servers on This Network |  | add-location |
| Making one takes about three minutes on Google's pages, costs nothing, and is done once. |  | drive-wizard |
| Markdown |  | folder-tree (iPad) |
| Mirror of Ferry on My iPad in 2 folders |  | plan (iPad), syncs (iPad) |
| Mirror of Ferry on My iPad in Papers |  | syncs (iPad) |
| Mirror of Ferry on My iPhone in 2 folders |  | plan (iPhone), syncs (iPhone) |
| Mirror of NAS in Travel |  | syncs (iPad) |
| NAS |  | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), plan (iPhone), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad), vaults (iPhone) |
| NAS · last week |  | recents |
| Name |  | folder-tree (iPad) |
| New |  | git-commit (iPhone) |
| New · Sources |  | git-commit (iPhone) |
| Night crossing.png · 11 of 24 · 32.6 MB of 69.7 MB |  | syncs (iPhone) |
| No account, no analytics. Passwords stay in this device's Keychain. |  | welcome |
| No file here |  | conflicts (iPhone) |
| Not Staged |  | git-changes (iPad) |
| Nothing to do. Links are left where they are. |  | issues |
| Nowhere yet: the first sync you make sets it |  | one-tap-sync |
| Old pier.png · 16 of 24 · 42.7 MB of 69.7 MB |  | plan (iPad) |
| On My iPhone › Ferry is already in Ferry. A folder from Files syncs only while Ferry is open. |  | add-location (iPhone) |
| On the remote |  | git-branches (iPhone) |
| On this device |  | add-location, git-branches (iPhone), places (iPhone) |
| On this network |  | add-location |
| Only Ferry's folder |  | browse-home, conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), places (iPhone), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Open in GitHub |  | git-repository, git-request |
| PDF document |  | folder-tree (iPad) |
| Passed |  | git-request (iPhone) |
| Password |  | new-vault |
| Put Back All 2 Items of This Day |  | trash |
| Remove from Ferry… [git.remove] |  | git-repository-settings |
| Rename it to something the other folder can hold, and the next run takes it. |  | issues |
| Review and merge it on GitHub. |  | git-request |
| Rope.png · 19 of 24 · 49.8 MB of 69.7 MB |  | syncs (iPad) |
| Rope.png · 7 of 24 · 14.9 MB of 69.7 MB |  | syncs (iPhone) |
| Running |  | git-request (iPhone) |
| Sam Example · Dec 18, 2026 |  | git-history (iPhone) |
| Sam Example · Dec 21, 2026 |  | git-history (iPhone) |
| Servers and Accounts |  | add-location, places (iPhone) |
| Show Its Folder |  | issues |
| Sign In… [git.sign-in] |  | git-repository-settings (iPhone) |
| Sign Out [settings.github.sign-out] |  | git-settings |
| Size |  | folder-tree (iPad) |
| Staged |  | git-changes (iPad) |
| Sync this |  | new-sync |
| Syncs when open [syncs.when.Documents] |  | syncs (iPad) |
| Syncs when open [syncs.when.Notes] |  | sync-detail, syncs |
| Syncs when open [syncs.when.Photos to NAS] |  | syncs |
| Syncs when open [syncs.when.Scans inbox] |  | syncs (iPad) |
| Syncs when open [syncs.when.Travel plans] |  | syncs (iPad) |
| Syncs when open: each time Ferry comes to the front. [syncdetail.when-footer] |  | sync-detail |
| Sync’s commit message |  | git-settings |
| Text |  | folder-tree (iPad) |
| The shortest way: two steps at Google. The client works for the Google account that makes it and for no other. Nothing has to be published and the sign-in does not expire. |  | drive-wizard |
| The version you do not keep goes to trash. This sync never changes NAS, so keeping the version in Travel stops syncing this file, as it is. |  | conflicts (iPhone) |
| These are a vault's encrypted files. |  | new-sync |
| This device |  | settings |
| This device, a NAS, a bucket, a WebDAV server: one place to open, move and edit files. |  | welcome |
| Travel · December 20, 2026 · 2.7 MB [trash.day] |  | trash |
| Two-way between Ferry on My iPad and Nextcloud |  | sync-detail (iPad), syncs (iPad) |
| Two-way between Ferry on My iPhone and Nextcloud |  | sync-detail (iPhone), syncs (iPhone) |
| Two-way between Nextcloud and NAS |  | syncs (iPad) |
| Unlocked |  | vaults (iPhone) |
| Used to name conflict copies, so you can tell which device a file came from. |  | settings |
| Vault, unlocked |  | browse-home (iPad), conflict (iPad), folder-icons (iPad), folder-tree (iPad), git-folder (iPad), issues (iPad), recents (iPad), sync-detail (iPad), syncs (iPad), trash (iPad) |
| Vaults |  | security |
| Vaults encrypt files before they leave this device, in the Cryptomator format. |  | welcome |
| When it runs |  | sync-detail |
| Where “Sync to …” Goes |  | one-tap-sync |
| Your commits |  | git-settings |
| Your commits are made with this name and email. Left empty, Ferry uses your GitHub account’s name and its private address. |  | git-settings |
| Your commits here |  | git-repository-settings |
| Your files, wherever they are, kept the same. [welcome.hello] |  | welcome |
| alex-example wants week-view in main |  | git-request |
| main |  | git-folder (iPad), git-repository, git-unfinished |
| main · An unfinished rebase |  | git-folder (iPad) |
| nas.local · home |  | places (iPhone) |
| s3.eu-central-003.backblazeb2.com · ferry-archive |  | places (iPhone) |
| yesterday |  | conflict |
| {device}, {count}, {date}, {branch} are filled in. |  | git-settings |
| • |  | drive-wizard |
