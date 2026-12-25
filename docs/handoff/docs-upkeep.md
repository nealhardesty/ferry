# Handoff: docs-upkeep

2026-12-24. The documents brought back in step with the code. Documents only: no code, no make
target and no workflow was changed. Each statement below was checked by reading the code named
beside it, not taken from another handoff.

## What changed

| Where | What |
|---|---|
| SPEC §16.3 | The Waiting row; a table of what a waiting run carries (`offline`, `not_on_wifi`, `wrong_wifi`, `not_charging`, `no_tailscale`, `low_power`, `<kind>:<side>`, `locked.skipping_unreadable:hub\|target`) and how each is shown; a paragraph "As built in phase 2" with the statuses and trigger labels the app really shows. Read from `ferry-engine` `prepare.rs` and `trigger.rs`, `ferry-ffi` `codes.rs`, the app's `SyncWords` |
| SPEC §17.5 | The last bullet, which had `.ferry-tmp-` names listed with hidden files shown, is now two: the names of a write in progress are never listed (as §9.7), and a probe's scratch folder is an ordinary hidden folder. Numbering kept. Read from `ferry-ops` `names.rs` and `browse.rs` |
| SPEC §19.2 | "Declared so far" rewritten from `apple/Ferry/Info.plist` and `Ferry.entitlements`; "Not declared yet" says the background modes and task identifiers were taken out on 2026-12-23 and come back with the code that answers them |
| SPEC §24.6 | `make cli` (which does not exist) is `make cli-build` and `make cli-install`; status 22 covers a locked vault and one unlocked to skip; a run that waits says what for; `ferry vault unlock --skip-unreadable` |
| ARCHITECTURE status line | Said no crate has behaviour. Now says what is built and what is design |
| ARCHITECTURE §6.3 | `Abilities.partial_listings`: a field, not an `Ability`; who sets it, how `intersect` treats it, why it is not stored |
| ARCHITECTURE §12.2 | The capabilities row: App Groups, iCloud Documents, Keychain Sharing; Background Modes not declared |
| ARCHITECTURE §13.2 | Rewritten: the four servers in `scripts/stores/compose.yml` with their ports, where the tests are, and what each target does |
| ARCHITECTURE §14 | The web server row is hyper used directly (axum was not taken); S3 on OpenDAL's parts; a row for Ferry's own WebDAV and Drive clients; a row for zip. Read against `core/Cargo.toml` and `cargo metadata --locked` |
| `core/fixtures/README.md` | Rewritten: the two vaults that are there, how they were made, what each case tests, what is still to come |
| Handbook, ten pages | See below |
| `README.md` | The notice that nothing is usable; the "Getting Ferry" table; the sample output; the example of a target that is not built (`ios-build` is built; `android-build` is not); the table of targets, with the iOS ones and `make ios-status` |
| `CONTRIBUTING.md` | The TestFlight targets under Releasing, with `make ios-status`; where a subcommand is registered; how to add a handbook page |
| `apple/README.md` | The opening, the folder list, `make ios-status` |
| `docs/README.md` | The handbook's real home and a table of its pages; every handoff note; the state of the Google guide |
| `docs/design/README.md` | `make ios-assets` exists and renders the icon into the asset catalogue |
| `docs/guides/google-client-id.md` | Step 6 follows the app's screens (Add Location, Google Drive, Client ID, Sign In to Google, Add Its Drive as a Location, Sign In Again, Sign Out). The app has no client secret field: the Desktop client is the command line's |

### The handbook

The pages are `apple/Ferry/Features/Handbook/Pages/handbook-<id>.md`. Thirteen before and after:
a new page needs a case in `HandbookTopic` and the count in `SetupHandbookTests`, which is code.

| Page | Now covers |
|---|---|
| sync | Making a sync; any folder as a side (named `NAS › Photos/2024`); where a sync can write on this device; the three ways a sync starts as built; See What a Run Would Do; the guards; changing and removing a sync |
| marks | File marks; iCloud states; a damaged file; favourites; every sync status the app shows; what a sync waits for; the marks on a location |
| leaving-out | The filters as built; Don't Sync This, Remove the Copies, Keep the Copies, Left Out, Include Again |
| conflicts | Keep both; standing rules; conflicts that wait; the Conflicts list; the trash: Put Back and Empty |
| vaults | Creating a vault, step by step; where the encrypted files are and why that location is hidden; adding an existing vault; working inside one; files and entries that cannot be read; skipping unreadable entries and why no sync runs through such a vault |
| connections | Needs to be chosen again; Private in Ferry; iCloud Drive; a server that vouches for itself, Trust This Certificate, Forget This Certificate; Test Connection; locations Ferry keeps to itself; bringing files in and saving |
| icloud | Which part is built |
| troubles | Three more rows in the table of words; what waiting is; a damaged file; Not on This Device |
| nightly, moving | Their "later build" notes made exact |

`git`, `sharing` and `app-lock` were read against the app and left as they were.

**Not run:** `make ios-test`, `make ios-strings-check` and the handbook's own tests. Another agent
was mid-edit in the core, which the app builds from. The pages were checked by a script for the
form `HandbookPage` parses (title, summary line, tables with even columns); the two phrases
`SetupHandbookTests` looks for in the vaults page ("unaudited", "no recovery key") are still there.
Someone with a quiet tree should run `make ios-test` once.

## Checked and found right

- SPEC §9.7 on temporary names: it matches `ferry-ops`. §17.5 was the one that was wrong.
- SPEC §6.9 on a vault that skips unreadable entries: matches `prepare.rs`.
- The handbook pages `git`, `sharing`, `app-lock`.
- `CONTRIBUTING.md`: the definition of done, commit scopes, "how to add" rows other than the two
  changed. `make release`, `make bump-*`, `DRY_RUN=1` exist as described.
- `README.md`: `make doctor`, `setup`, `check`, `build`, `hooks`, `stores-up`, `core-deny`,
  `core-audit` exist and do what the table says.
- `android/README.md`: still true; nothing of Android exists.
- ARCHITECTURE §14 rows for what is not built (git2, octocrab, rcgen, dav-server) are in no
  manifest, and the section now says such rows are choices.

## Found false and not settled (not mine to change)

1. **Engine: `.ferry-old-` is not an internal name.** `ferry-engine`'s `is_internal_name` covers
   `.ferry-trash`, `.ferry-id`, `.ferry-tmp-`, `.ferry-probe-` and `ferry-conformance-`, not
   `.ferry-old-`. `ferry-ops` hides both tmp and old. A replace cut off between its two renames
   leaves a `.…ferry-old-…` file that a sync would carry to the other side. SPEC §17.5 now claims
   only what the code does.
2. **App string.** The footer under Settings › Files and Transfers says Show storage locations
   also lists sync folders. `PlaceVisibility.tuckedAway` does not hide or show sync folders, and
   SPEC §16.5 agrees with the code.
3. **App string.** `FerryError.advice` for an internal error says to export the log from
   Diagnostics. Diagnostics says exports arrive in a later build. The troubles page now says so.
4. **`ferry vault unlock --skip-unreadable` lasts only for its own process.** Each `ferry` command
   unlocks for itself, so the flag has no effect on a later `ferry ls`. SPEC §24.6 says what the
   flag is; whether the tool should take it on the commands that read is a decision.
5. **SPEC §16.3's main table** names "Syncs in background" and Overdue, which the app does not
   show. Left as the design; "As built in phase 2" beneath it says what is shown.
6. **SPEC §19.2's table** has no rows for three things the Info.plist declares: the exported drag
   type `com.roadwaffle.ferry.items`, the Home Screen quick actions, multiple scenes. The
   Info.plist comment cites SPEC §21.6 for the quick actions; §21.6 does not mention them.
7. **SPEC §19.8's table** lacks three checks `scripts/ios/release-check.sh` makes: a background
   mode with no task behind it, the iCloud container key, `Acknowledgements.txt`.
8. **SPEC §22.5's page table** lists eleven pages; the app has thirteen (`connections`,
   `app-lock`). There is no page about Browse and file actions; that material went into
   `connections` and `marks`. A page of its own needs the `HandbookTopic` case.
9. **ARCHITECTURE §7.8** cites `make ios-core` and `make android-core`. Neither exists
   (`make xcframework`, `make android-libs`).
10. **ARCHITECTURE §13's opening table** marks with ● what "exists today"; most rows without the
    mark now exist.
11. **ARCHITECTURE §9.7** does not mention `VaultStatus.skipping_unreadable`.
12. **ARCHITECTURE §11.2's tree** says of `docs/` "the handbook from phase 2"; the handbook is in
    `apple/Ferry/Features/Handbook/Pages/`.
13. **`mk/cli.mk` line 3** says `make cli` builds the tool; the target is `cli-build`, in `mk/core.mk`. Four targets have no description and so
    are not listed by `make`: `ios-fmt`, `core-fmt`, `android-fmt`, `ios-prepare`.
14. **`core/target/debug/ferry` can be days old.** `make cli-build` is what the README now says
    to run first.

## For the supervisor

- **AGENTS.md**, lines that are no longer true: "**Almost none of it is built yet.** ROADMAP §1
  says exactly what exists." The first sentence is false; the second is right. Also "`ROADMAP.md`
  - is the source of truth for what does not exist yet" is fine.
- **ROADMAP phase 3** lists "The Conflicts inbox…; the Trash screen; Issues" unticked. The
  Conflicts list, the Trash screen and the issues of a run exist in the app. The line comparison
  for text conflicts does not.
- **The Background Modes capability on the Apple app ID was not re-read.**
  `scripts/ios/asc.py capabilities` needs the API key. ARCHITECTURE §12.2 says so.
- **No new `⚠ V-nn` was needed.** One claim would deserve one if it is to stay: that the handbook
  pages render as written was not proven by a run (above).
- **After `core-seams` lands**, recheck the `icloud` handbook page and the "Skipping unreadable
  entries" part of the `vaults` page: both are that agent's subjects, written from the code as it
  stood this morning. ARCHITECTURE §6.3 describes `partial_listings` only; the `thumbnails` field
  that agent is adding beside it is its own to document.
- **No release is tagged**, and the README now says so. When 0.2.0 is tagged the "Getting Ferry"
  table and the notice at the top want another look.

## Not built: the Rust crates' licence notices in the app

The app shows `Resources/Acknowledgements.txt` under Settings › About › Acknowledgements
(`AcknowledgementsView` in `apple/Ferry/Features/Settings/AboutView.swift`). The file is written
by hand and holds the editor's Swift packages only. The core linked into the app is about 255
crates (`cargo tree -p ferry-ffi --edges normal --target aarch64-apple-ios`), and none of their
notices ship. MIT, BSD, ISC, Zlib and Unicode-3.0 ask for the copyright notice and licence text
with a binary; Apache-2.0 asks for the licence and any NOTICE file; MPL-2.0 (the six `uniffi`
crates) asks that the recipient be told where the source is.

What is needed, for an iOS agent:

1. **Tool: `cargo-about`** (Embark Studios, the authors of `cargo-deny`; MIT OR Apache-2.0). It
   reads the same graph, finds each crate's licence files, and renders them through a template.
   Pin a version in `scripts/toolchain.env` and add one `ensure cargo-about …` line to
   `scripts/setup.sh` beside `cargo-deny`. Check the current version and flags against its own
   documentation; none of this was run.
2. **Configuration: `core/about.toml`.** `accepted` = the `allow` list in `deny.toml`, so the two
   cannot disagree (`deny.toml` has CDLA-Permissive-2.0 and the rest already). `targets` = the iOS
   triples only, so the Mac's and Android's crates stay out. Where a crate offers a choice
   (`MIT OR Apache-2.0`), cargo-about takes the first accepted: put MIT before Apache-2.0 to keep
   the file short.
3. **Template: `core/about.hbs`**, plain text, grouped by licence: the crates under it with their
   versions, then the text once. For MPL-2.0 crates add each crate's repository address.
4. **Script and target.** `scripts/ios/notices.sh`, called by `make ios-notices` in `mk/ios.mk`:
   `cargo about generate --manifest-path core/crates/ferry-ffi/Cargo.toml --locked` with the
   features the app's core is built with (read them from `scripts/bindings/apple.sh`, which
   `make xcframework` runs; the default features build SMB, S3, WebDAV and Drive), writing
   `apple/Ferry/Resources/CoreAcknowledgements.txt`. Generated, so add it to `.gitignore` and
   make `ios-project`/`ios-build` depend on it the way they do on `ios-assets`. It will be large
   (hundreds of kilobytes).
5. **In the app.** `AcknowledgementsView.text` reads one file; have it read both and show the
   hand-written one first, or make two rows under About: "The editor's packages" and "The core's
   crates". A `Text` of that size in a `ScrollView` lays out slowly; a `List` of licences, each
   opening its text, is kinder. New strings go through `make ios-strings`.
6. **The check.** `scripts/ios/release-check.sh` has the Acknowledgements check at about line
   116. Add: `CoreAcknowledgements.txt` is in the bundle, is not empty, and names a crate that is
   always linked (`tokio`). Add the row to SPEC §19.8.
7. **Documents.** ARCHITECTURE §14's paragraph on Swift packages says a package added to
   `project.yml` adds its notice by hand; add that the crates' file is generated. CONTRIBUTING's
   "A dependency" row needs nothing more: the file follows `Cargo.lock`.
8. **The command-line tool** has the same duty when it is given to anyone as a binary. Nothing
   ships it yet; `ferry licences` printing the same text (embedded with `include_str!` from a
   build step) would cover it.

## How to check this work

```sh
make docs-lint     # every link and section citation; slow on this disk: it walks the whole tree
make lint
```
