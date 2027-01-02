# Ferry: specification

What Ferry does, and the exact rule for each case. Two implementers working from this document should build the same app.

| Document | Answers |
|---|---|
| **SPEC.md** (this file) | What Ferry does: behaviour, rules, screens, settings, decisions |
| [ARCHITECTURE.md](ARCHITECTURE.md) | How Ferry is built and why: crates, interfaces, data model, toolchain, testing |
| [ROADMAP.md](ROADMAP.md) | What does not exist yet: phases, gates, open questions, backlog |
| [README.md](README.md) | What it is, how to get it, how to build it |

## How to read this document

- **Status.** Nothing described here is built yet. The repository holds the scaffolding, the build and these documents. ROADMAP.md says which phase builds each part.
- **Section numbers are stable.** Code comments, make targets and tests cite them (`SPEC §6.9`). `make docs-lint` fails when a citation names a section that does not exist. Add sections at the end of their group; do not renumber.
- **An untagged statement is the design**: a decision, to be implemented as written.
- **`⚠ V-nn`** marks a statement that rests on documentation or reports and has not been proven by running code. The number names an open question in ROADMAP §3, with the phase that must settle it.
- **`D-nn`** names a settled decision in §4. Reopening one is a deliberate act, recorded there.
- **`P1` to `P9`** name the engine's promises in §7.
- **Required** means required for version 1.0. **Later** means after 1.0 and is listed in ROADMAP.md.
- **Numbers given as defaults are settings. Numbers given as limits are constants in the code.**
- **Hard-won facts**, the kind learned by running something and being surprised, go in §27 with the date.
- This document was drawn from the design proposal of 2026-12-22. Where the two differ, this document is right.

## Contents

1. [Product](#1-product) · 2. [Vocabulary](#2-vocabulary) · 3. [Conventions](#3-conventions) · 4. [Decisions](#4-decisions)
5. [Syncs](#5-syncs) · 6. [Sync rules](#6-sync-rules) · 7. [The engine's promises](#7-the-engines-promises)
8. [Stores](#8-stores) · 9. [File operations](#9-file-operations) · 10. [Vaults](#10-vaults) · 11. [Git and GitHub](#11-git-and-github) · 12. [Built-in server and web shares](#12-built-in-server-and-web-shares) · 13. [Configuration export](#13-configuration-export)
14. [Security and privacy](#14-security-and-privacy) · 15. [Background sync](#15-background-sync)
16. [The apps: structure and screens](#16-the-apps-structure-and-screens) · 17. [File actions, marks and views](#17-file-actions-marks-and-views) · 18. [Settings](#18-settings) · 19. [iOS and iPadOS project](#19-ios-and-ipados-project) · 20. [Android project](#20-android-project) · 21. [Automation, links, notifications and widgets](#21-automation-links-notifications-and-widgets) · 22. [Viewers, editor and first launch](#22-viewers-editor-and-first-launch)
23. [Performance targets](#23-performance-targets) · 24. [Versioning and the public surface](#24-versioning-and-the-public-surface) · 25. [What never goes in the repository](#25-what-never-goes-in-the-repository) · 26. [Unverified claims](#26-unverified-claims) · 27. [Field notes](#27-field-notes) · 28. [Ferry on a computer](#28-ferry-on-a-computer)

---

## 1. Product

**Ferry** is a native file manager for iPhone, iPad and Android whose main job is sync. It keeps folders on remote stores mirrored to folders you choose on the device, in either direction, on a schedule or on change. Remote stores are SMB shares, Google Drive, S3, WebDAV, iCloud Drive (on Apple devices), git repositories and Cryptomator vaults.

It is one shared Rust engine (sync, storage backends, vault crypto, git, server) under two thin native apps: SwiftUI on Apple platforms and Jetpack Compose on Android.

### 1.1 Principles

These six decide what goes in and what stays out. When a design question has no rule below, they are the rule.

1. **Sync is the product.** Browsing, viewing and editing exist to serve files that sync. A sync takes under a minute to set up and then stays out of the way.
2. **Show everything.** Dotfiles and other hidden files are one toggle away, on every location. Nothing is invisible.
3. **Native on each platform.** It should look like Apple made it on iOS and like Google made it on Android. No cross-platform skin.
4. **Simple first, deep on demand.** Three questions up front: from where, to where, how often. Everything else has a sane default behind an Advanced section.
5. **Light tools, good handoffs.** View common formats and edit text. For anything heavier, hand the file to the right app and take it back.
6. **No paywall, no account, no telemetry.** Credentials live in the Keychain or Android Keystore and never in the repository.

### 1.2 What Ferry is not

Ferry deliberately leaves out: PDF, image and video editing; a web browser or downloader; a VPN; a music library; document scanning; AI features; accounts, analytics and advertising. These are what make the reference apps feel overbuilt. ROADMAP §7 lists what is not planned, with reasons.

### 1.3 What the reference apps taught

Five apps were studied: Documents by Readdle, FileBrowser, Owlfiles, Solid Explorer and FolderSync. None combines scheduled sync to a destination you choose, a stated conflict rule, hidden files and an uncluttered interface. Three findings shaped this specification:

- **Only FolderSync documents conflict handling, and it cannot keep both versions.** Ferry's default is to keep both, with a Conflicts inbox (§6.7).
- **FolderSync's most common complaint is that waiting looks like failing.** Ferry keeps them apart: a run is done, waiting for a named condition, in need of approval, overdue, or failed (§16.3).
- **Owlfiles lost Google Drive for most of a year over Google's security assessment.** Ferry's Drive support uses a client ID the user owns, so it cannot be switched off for everyone at once (§8.5).

What Ferry does with each FolderSync idea:

| FolderSync | Ferry |
|---|---|
| Per-pair database, three-way comparison, Reset | Kept as designed |
| Delete only what the engine synced; unknown files become conflicts | Kept, and always on |
| Never overwrite a file with an empty one | Kept, and always on |
| Temporary upload name, size check, free-space check | Kept, always on, no switches |
| Analyze dry run | Kept as Preview; runs automatically before a first sync |
| Any endpoint to any endpoint | Kept |
| Two ends per pair | Extended: one source, several targets |
| Conflict choices without keep-both | Keep both becomes the default; standing rules stay as options |
| No versioning | A 30-day trash per sync |
| Skipped items with reasons | Kept in the run history |
| Unmet condition shown as an error | Shown as "Waiting for Wi-Fi" and never as a failure |
| Rules on the pair and on each schedule | One set of conditions per sync, with a global default |
| "Assume files are identical" option | Automatic: the first run matches existing files by size and hash |
| Left and right | "This device" and the connection's name |
| Timestamp tolerance, thread counts, delays | Fixed sensible values; not exposed |
| Cron expressions | Not in the interface; available from the command-line build |
| Webhooks and Tasker | Shortcuts actions on iOS, intents on Android; webhooks later |
| Own encryption format | Cryptomator vaults, readable by Cryptomator's own apps |

---

## 2. Vocabulary

| Term | Meaning |
|---|---|
| **Connection** | A server or account: one SMB host, one bucket, one Drive account |
| **Location** | Anywhere files live: a connection plus a root path. A device folder is a location with no connection. A vault is a location that wraps another location. Also: an iCloud folder, a git working copy |
| **Sync** | One hub folder, one or more target folders, a mode and triggers. Everything else in the app exists to serve it |
| **Hub** | The source of a sync. With several targets, the centre of the star |
| **Target** | A spoke: one destination of a sync |
| **Pair** | The hub and one target. Each pair has its own snapshot |
| **Snapshot** | The engine's record of each file on each side after the last run: size, modified time, version tag, stable ID, and a hash where one was cheap |
| **Run** | One pass over one sync: check conditions, scan, plan, apply |
| **Plan** | The list of actions a run would take, with sizes. A plan can be previewed without being applied |
| **Conflict** | A case the engine will not decide silently (§6.7) |
| **Trash** | Where a sync puts what it removes or overwrites, for 30 days (§6.8) |
| **Filter** | A pattern that matches names, in `.gitignore` syntax (§6.14) |
| **Exclusion** | One specific item left out of a sync by hand (§6.15) |
| **Placeholder** | An excluded item shown in its place in Browse. Nothing is on disk for it (§6.16) |
| **Vault** | A Cryptomator vault: an encrypted folder tree inside another location (§10) |
| **Share** | One folder or file served by the built-in server under a short name (§12) |

**Hub and target are words for this document and the code.** The interface names the two sides by what they are, such as iPhone and Home Server, never left and right or source and target (§22.4).

**The working words and what a person reads.** This document and the code keep a few working words. The app, Help and the command line's output use the plain word beside each; the glossary is in README.md, "Words Ferry uses", and `make words-check` keeps the retired words out of what a person reads (§22.6).

| Working word | What a person reads |
|---|---|
| Hub | The folder's own name; "the first folder" where the order matters (mirror and add-only) |
| Target | The folder's own name; "the other folder" |
| Pair | Not shown |
| Plan | "Changes": Preview Changes, Review Changes |
| Guard (§6.9) | "Safety check"; a run it stopped "Needs approval", with Review and Approve |
| Standing (§5.8): owed, late | "Waiting", with the reason; "Due"; "Overdue" |
| Issue (§6.5) | "Problem"; the list is Problems |
| Settling a conflict (§6.7) | "Resolve"; Keep Both, Keep the Version in ‹folder› |
| Exclusion (§6.15) | Don't Sync This and Sync This Again; the list is Not Synced |
| Placeholder (§6.16) | "Not on this device" |
| Mark (§17.2) | "Status icon" |
| Wake (§15.4) | "Background sync"; the record is Background Activity |
| Store, backend (§8) | "Location", "server", "account" |
| A vault's storage location (§16.5) | Its "encrypted files" |
| Unattended | "In the background", "while Ferry is closed" |
| The handbook (§22.5) | "Help" |

---

## 3. Conventions

- **Paths** are relative to a location's root, use `/` as separator and have no leading slash.
- **Names** are compared in Unicode NFC form and written as found.
- **Times** are UTC milliseconds since 1970. **Sizes** are bytes.
- **Identifiers** are UUID version 7 strings.
- **Modified-time tolerance** is 2 seconds wherever two times are compared, which covers file systems that store times in 2-second steps. It is a constant, not a setting.

---

## 4. Decisions

All twenty choices are settled and nothing is open. Each has a number so that code and commits can cite it.

### 4.1 Settled from the brief

| | Decision | Choice | Consequence |
|---|---|---|---|
| **D-01** | Architecture | Rust core with SwiftUI and Compose | The engine is written once; every screen is built twice |
| **D-02** | Platform order | iPhone and iPad first, Android one phase behind | Android arrives in phase 4 with designs already settled |
| **D-03** | First stores | SMB, S3 and Google Drive, all in phase 1 | Phase 1 is longer, and a Google client ID is needed before the first Drive test |
| **D-04** | Cryptomator | Own implementation from the specification: read in phase 1, write in phase 3 | oxcrypt and the official apps serve as test references, not dependencies |
| **D-05** | Build | Every task in the repository is a Makefile target | People and CI run the same commands |
| **D-06** | Versioning | Semantic versioning, one number for the whole product | Phase 1 is 0.1.0 and phase 6 is 1.0.0 (§24) |
| **D-07** | Distribution for now | TestFlight on iOS; a signed APK on GitHub Releases on Android | A paid Apple developer account; a release key that must never be lost |
| **D-08** | iCloud Drive | A first-class location on iPhone and iPad | A Swift backend; no Android equivalent exists |
| **D-09** | Exclusions | Everything syncs by default; items can be left out later | Excluded items stay visible as placeholders that open the source |

### 4.2 Settled one by one on 2026-12-22

| | Decision | Choice | Why | Alternative not taken |
|---|---|---|---|---|
| **D-10** | Google Drive sign-in | Your own Google client ID, made by following a wizard that opens each of Google's pages and takes the ID itself (§8.5) | No security assessment, no weekly expiry, nothing shared to revoke | `drive.file` only: no setup, but sees only Ferry's own files |
| **D-11** | Licence and repository | Apache-2.0, public from the first commit | Compatible with every chosen part; no secrets exist to hide; public repositories get free CI | Private until 1.0 |
| **D-12** | Name | Ferry | Short, and it says what the app does. Store and trademark availability is still unchecked (ROADMAP §9) | Portage, Skiff, Tether |
| **D-13** | Bundle and package identifier | `com.roadwaffle.ferry` on both platforms | The Google client IDs, the iCloud folder, the app group and the Android registration are all tied to it | An identifier built on a GitHub username |
| **D-14** | Minimum versions | iOS and iPadOS 27; Android 12 (API 31) | iOS 27 lets a Shortcuts action run past 30 seconds, which nightly sync leans on; Android 12 has simpler storage permissions | iOS 26: one more year of devices, with Shortcuts runs limited to about 30 seconds |
| **D-15** | Default conflict rule | Keep both | Nothing is ever lost silently | Newest wins: fewer prompts, occasional silent loss |
| **D-16** | App lock | Biometrics with the device passcode as fallback, or a separate Ferry PIN; the user chooses in settings | The PIN keeps out someone who knows the phone's passcode | One method only |
| **D-17** | Managing web shares | In the app only | Nothing reachable from the network can change what is shared | A password-protected admin page in the browser as well |
| **D-18** | Android developer verification | A free limited-distribution account | Covers up to 50 devices, which is enough for a personal app | The 25 USD full account with identity documents, if Ferry is later offered to the public |

### 4.3 Settled since

| | Decision | Choice | Why | Alternative not taken |
|---|---|---|---|---|
| **D-19** | The first run of a sync (2026-12-27, at the owner's request) | It applies without asking when it is plainly safe: it only copies files to a side that lacks them and records files that already match. It still stops and asks when it would raise a conflict, when it would merge two folders that have no file in common, when any other guard trips (§6.9), or when the sync is set to review its first run, a per-sync setting that is off by default (§6.10) | Setting up a sync had too many steps: "I really just want to do the sync, not wait for an approval. Only if it's a dangerous operation should we be waiting for that review." A first run never deletes (P8), so one with no conflict changes no file that exists | Every first run shows its plan and waits, as built until 0.4.0: safe by construction, and a question nobody needed for an empty target |

| **D-20** | Leaving a folder out of a sync (2026-12-28, by the owner) | A `.syncignore` file in the folder. It counts on either side, in any folder; deleting it, from any device or program, resumes the folder. The same is offered while a sync is being made. A single file is still excluded in the database (§6.14, §6.15) | It can be seen and undone without Ferry, and it holds for every device that syncs the folder. "The easy thing is just to delete the file to resume syncs" | An exclusion in the database for folders too, as built through 0.6.0: invisible outside the app, and gone with it |
| **D-21** | Ferry on a computer (2027-01-01, by the owner) | One terminal program for Mac, Linux and WSL2: a daemon that syncs, a terminal screen and the commands, with the setup in a text file (§28). Devices stay separate; the setup can be copied | Syncing unattended is what is wanted there; the system's own programs show files well. One screen to maintain instead of three apps | A native app for each desktop, as planned on 2026-12-28. Native Windows comes later, if at all |

Identifiers that follow from D-13: the share extension is `com.roadwaffle.ferry.share`, the widgets `com.roadwaffle.ferry.widgets`, the app group `group.com.roadwaffle.ferry`, the iCloud container `iCloud.com.roadwaffle.ferry`. Whether to list the app publicly on either store waits for phase 6.

---

## 5. Syncs

A sync is one hub folder, one or more target folders, a mode, and triggers with conditions. The engine does **three-way sync**: it compares each side against a saved snapshot of how each file looked when it was last synced, so it can tell a deletion on one side from a new file on the other. This is the approach of Unison and rclone bisync, and it is what makes two-way sync safe.

### 5.1 Modes

| Mode | What it does | Typical use |
|---|---|---|
| **Mirror** | The target becomes a copy of the hub. Deletions follow. Nothing flows back | Reference files from the NAS on the phone; backup of a device folder |
| **Two-way** | Changes on either side reach the other | Notes and working documents |
| **Add only** | New and changed files are copied from hub to target. Nothing is ever deleted | Scan and download drop folders |

Mirror down and Mirror up are one mode. The interface shows the name that fits, depending on whether the device folder is the target or the hub.

### 5.2 Several targets

A sync with several targets is a hub with spokes. Each target has its own snapshot. In a two-way sync, a run brings each target's changes into the hub and sends the hub's changes out to every target. In mirror and add-only syncs the hub is copied to each target and nothing flows back. A target that cannot be reached is skipped and catches up later (§6.11).

Any location can be a hub or a target, so remote-to-remote sync (SMB to S3, Drive into a vault) needs no extra design.

### 5.3 Triggers

A sync can have several triggers.

| Trigger | Behaviour |
|---|---|
| **Manual** | Pull to refresh on the folder, the Sync button, or Sync Now |
| **On open** | Runs when the app comes to the foreground |
| **On change** | Runs a few seconds after a file is saved in Ferry; polls remote change feeds while the app is active. File-system events are a hint only: every run still scans. The exact rule is §5.7 |
| **Scheduled** | Every 15 minutes up to daily at a set time, such as nightly at 02:00. What each operating system actually permits is §15 |
| **Automation** | A Shortcuts action on iOS, or a request from an automation app on Android (§21) |

Cron expressions are not in the interface. They are available from the command-line build.

**The next run.** A sync with a scheduled trigger knows when its schedule next asks for a run, and shows it. An interval counts from the last run, and one that has never run is owed at once; a time of day is the next such time. A time that is not in the future means the run is owed and starts the next time the system lets Ferry work (§15), so the interface says "due" and not a time in the past. A sync with no schedule has no next run to show: opening the app, a change and a person come when they come. A sync that is switched off has none.

**As built on iOS (phase 3).** A sync's form has a section *When*: Sync When Ferry Opens, Sync When Files Change, On a Schedule (off; every 15 or 30 minutes, every 1, 2, 3, 6 or 12 hours; every day at a time), and Include in Shortcuts’ “Sync Everything Due”, which is the automation trigger. A sync with more than one schedule, set from the command line, keeps the others as they are and says so. Under the section the form says in words what iOS will and will not do with the choice, and, the first time a sync is set to run with nobody there, offers to allow notifications (§21.4); it asks for nothing before that. *On change* on iOS is two things: the core runs the sync after a save made in Ferry, and while Ferry is open the app watches the sync's folders that are in Ferry's own storage (a file presenter on each, reported to the core half a second after the last event) for changes made by the Files app or another app. A folder picked from another app, a folder iCloud keeps and a server are not watched; they are looked at when the sync next runs.

### 5.4 Conditions

Conditions apply to any trigger, and are checked **for each target separately**:

- Network type: Wi-Fi only (the default), or any
- Named Wi-Fi networks (needs location permission; §19.3, §20.2)
- Charging
- Tailscale connected (§8.8)
- Not in Low Power Mode
- Each side can be reached

There is one set of conditions per sync, with a global default in Settings. They are never duplicated on a schedule.

### 5.5 A run

A run is one pass over one sync. It moves through four steps and can be held in two states.

```mermaid
flowchart LR
    T[Trigger fires] --> C{Conditions met?}
    C -- yes --> S[Scan and plan]
    C -- no --> W([Waiting])
    S -- plan is safe --> A[Apply changes]
    S -- a guard trips --> N([Needs approval])
    N -- approved --> A
    N -- cancelled or unattended --> R
    W --> R
    A --> R[[Result: done · done with issues · waiting · stopped by a guard · failed]]
```

1. **Trigger.** One of §5.3.
2. **Conditions.** §5.4, per target.
3. **Scan and plan.** Both sides are listed, filtered and compared with the snapshot. The store's change feed is used where one exists (Drive, from phase 3); otherwise list and compare. The result is a plan: a list of actions with sizes.
4. **Apply.** Actions run four at a time on Wi-Fi and two at a time on mobile data. Upload or download to a temporary name, verify, then rename into place. Each completed action updates the snapshot, so an interrupted run resumes instead of restarting.

**A run that cannot proceed never fails silently.** It ends as *waiting*, with the unmet condition named, or as *stopped by a guard*, with its plan kept for approval.

A run ends in exactly one of five results: **done**, **done with issues**, **waiting**, **stopped by a guard**, **failed**.

### 5.6 History

Every run writes one plain line, such as "Nightly NAS: 14 down, 2 up, 1 conflict, 38 s", with the per-file detail one tap deeper. Run items are kept for the last 50 runs of each sync.

### 5.7 What is owed

A trigger that fires makes a run **owed**. The run stays owed until a run of that sync *settles* it, and everything Ferry says about a sync that should have run (due, waiting, overdue) is read from that one fact. The core keeps the rule; the apps only report what the device is doing and ask.

**What settles.** A run that ended done, done with issues, stopped by a guard, or failed settles what was owed: it was tried, and its result says what to do next. A run that ended **waiting** does not, and neither does one that never ended or one that failed with `interrupted` (the app was closed under it): the run is still owed.

| Trigger | Owed when |
|---|---|
| Scheduled, every N minutes | N minutes after the start of the last settling run; at once for a sync that has never run |
| Scheduled, daily or cron | The latest scheduled time is later than the start of the last settling run. One run settles every firing that was missed: a week of missed nights is one run, not seven |
| On open | The app came to the foreground and the sync has not settled since |
| On change | A change was reported in one of the sync's folders and has been quiet for the trigger's delay. Also when the newest run, whatever started it, did not settle: what had changed is forgotten when Ferry ends, the run is not |
| Manual, automation | Never by itself: when asked |

**On change, exactly.** A change is: a file written, renamed, moved or deleted through Ferry in a folder of the sync; another sync's run writing there; or the app saying that a folder watcher or a provider reported something (`note_changed`, and `cloud_changed` for iCloud Drive). The core waits until the sync's folders have been quiet for the delay and then runs the sync itself; while the app is suspended nothing runs, and the change is remembered until the next wake in the same process. A sync's own writes are not a change to itself, so it cannot keep itself running; they are a change to any other sync that shares the folder. A watcher that reports what a sync's own run just wrote costs one further run, which finds nothing to do and writes nothing, and so ends there. A change that arrives while the sync is running is not lost: the sync runs once more when the run ends.

**A folder that is never quiet** gets its run all the same once it has been written to for 60 times the delay, and another after as long again. With a delay of five seconds that is five minutes. A file still being written then is taken by a later run. A clock that is set back does not make the wait longer than the delay.

**When the clocks change**, a time of day stays the one on the wall. A time that comes twice that night runs once, and one that is left out runs at the next moment there is. The same holds after a journey to another time zone. Ferry knows of the change when it happens while Ferry runs or is suspended; if Ferry was closed meanwhile, a run that has been may be owed once more.

**Trying again.** A run that is still owed is tried again when it can succeed, not on every wake:

| The last attempt ended waiting for | Tried again |
|---|---|
| A condition of §5.4 (`offline`, `not_on_wifi`, `wrong_wifi`, `not_charging`, `no_tailscale`, `low_power`) | As soon as the device reports the condition met. Until then the sync is listed as waiting for it, **no store is opened and no further run is recorded**: one waiting run in the history, not one for each time the system woke Ferry |
| Time (`out_of_time`, §15.4) | At the next wake |
| A locked vault | After 15 minutes, or at once when the vault is unlocked by hand and the sync is run |
| A side that does not answer, or anything else | After 5, 10, 20 and 40 minutes, then hourly |
| Nothing: the run was `interrupted` | After 5 minutes. Without a schedule and without the on-change trigger, when a person runs it |

Opening the app, Sync Now and a Shortcuts action that names the sync do not wait for any of these.

**Files left over.** A run that ended with failed items settled what was asked of it, so nothing is owed. But a file that a program had open does not say when it is free. A sync with the on-change trigger therefore looks again by itself 5, 10, 20, 40, 80 and 160 minutes after such a run, by how many there have been in a row, and then every four hours; one clean run ends the row. A change, and a schedule that comes sooner, do not wait for it. It is not done for a conflict, a file left out by a rule, or what the other side cannot hold (`unsupported`): no run can mend those. A sync that has only a schedule has its next time for it. Each such run is an ordinary unattended one, with the same guards, and a guard that stops it ends the row.

**A sync stopped by a guard is not run again unattended.** Its plan waits for approval (§6.9). The next firing does not produce a second stopped run; the sync is listed as needing approval until somebody approves or cancels the plan, or runs it by hand.

**Overdue.** A scheduled run is overdue when it has been owed for longer than a margin: a quarter of the time to the schedule's next firing, and never less than one hour or more than six. A nightly 02:00 sync is overdue at 08:00; an hourly one an hour after it was owed. The moment is known in advance (`SyncStanding.overdue_at_ms`), which is what lets the app schedule the notification of §21.4 before it is suspended and withdraw it when the sync runs. Overdue is a fact about the schedule and is shown beside the reason when one is known: "Overdue, waiting for power" tells the truth where "Overdue" alone would blame the system.

### 5.8 Standing

A sync's **standing** is what it is doing about its triggers now, as one value. The first row that applies wins.

| Standing | When | The app shows (§16.3) |
|---|---|---|
| `off` | The sync is switched off | Off |
| `running` | A run is under way | Syncing |
| `needs_approval` | Its newest run was stopped by a guard and the plan still waits | Needs approval |
| `waiting` | A run is owed and what holds it is known, by its code | Waiting, with the condition named; with "Overdue" as well when it is |
| `overdue` | A scheduled run is overdue and nothing is known to hold it: the system gave Ferry no time | Overdue, with Sync Now |
| `due` | A run is owed and will start at the next chance | Due |
| `scheduled` | Nothing is owed, and the schedule's next firing is known | The result of the last run, and the next run's time |
| `idle` | Nothing is owed and nothing is scheduled | The result of the last run |

Standing also says whether the sync can run with the app closed. It cannot when it has no scheduled, on-change or automation trigger (`no_trigger`), or when a side is a picked folder (`picked_folder`, §19.6), and then the label reads "Syncs when open" and a background wake leaves it alone with the reason `foreground_only`.

---

## 6. Sync rules

This section gives the rule for each case.

### 6.1 Detecting a change

Each side is compared **with its own record in the snapshot, never with the other side**. One side's clock is never compared with the other's, so clock differences between a phone and a server do not matter.

A file is **unchanged** on a side when its size matches the snapshot and so does the first of these that both the file and the snapshot have. That one decides alone: a file with another version tag is changed, though its time be the same (§6.20, 1).

1. The store's version tag.
2. The modified time, to within 2 seconds.

Otherwise it is **changed**. A path in the snapshot but not on the side is **deleted**. A path on the side but not in the snapshot is **new**.

**File contents are not read to detect changes.** Hashes are used in three places only:

- when both sides changed and the sizes are equal, to avoid a false conflict;
- on a first run, to match files already present on both sides;
- in the on-demand Verify action (§9.1).

A device file is hashed only when the other side supplies a hash without reading, and only up to 256 MB.

### 6.2 Actions by mode

"Seen" means the path is in the snapshot.

| Hub | Target | Two-way | Mirror (hub to target) | Add only (hub to target) |
|---|---|---|---|---|
| Changed or new | Unchanged | Copy to target | Copy to target | Copy to target |
| Unchanged | Changed | Copy to hub | Restore the hub's version; the target's goes to trash | Leave both |
| Unchanged | New, never seen | Copy to hub | Keep it and raise a conflict | Leave it |
| Deleted | Unchanged | Trash the target's copy | Trash the target's copy | Leave it; forget the path |
| Unchanged | Deleted | Trash the hub's copy | Copy to target again | Copy to target again |
| Changed | Changed, same content | Record, copy nothing | Record, copy nothing | Record, copy nothing |
| Changed | Changed, different | Conflict | Hub's version wins; the target's goes to trash | Conflict |
| Changed | Deleted | Restore to target | Copy to target | Copy to target |
| Deleted | Changed | Restore to hub | Keep it and raise a conflict | Leave it; forget the path |
| Deleted | Deleted | Forget the path | Forget the path | Forget the path |

A mirror or add-only sync always runs from the hub to its targets, and nothing flows back.

Three rules hold in every mode and cannot be switched off:

- **Only delete what Ferry put there.** A file is removed from a target only if Ferry synced it there earlier. A file Ferry has never seen is kept and raised as a conflict, even in mirror mode.
- **Never replace a file with an empty one.** A zero-byte source over a non-empty target is a conflict, since it usually means a failed write elsewhere.
- **Nothing is visible under its real name until it is complete and verified** (§6.6).

### 6.3 Folders, links and special files

- **Folders** are created when first needed. An empty folder is synced only when both stores can hold one; its absence on a store that cannot is never read as a deletion.
- **A deleted folder** is handled file by file. The folder is removed on the other side once it is empty there. If it still holds a file the engine has not seen, the file and the folder stay.
- **A file replaced by a folder of the same name**, or the reverse, is a deletion followed by a new item. If the other side changed too, it is a conflict.
- **Links** are not followed and not copied. They are listed in the run's report as skipped.
- **Special files** such as sockets and devices are skipped silently.
- **iCloud placeholders.** An iCloud file that is not downloaded is still a known file: its size and date are compared like any other, and it is downloaded only when its content has to be copied (§8.2).

### 6.4 Renames and moves

A rename is recognised only where the store on the side that changed has stable IDs. A deleted path and a new path with the same ID, size and modified time are one rename, applied as a rename on the other side with nothing transferred. This also covers a renamed folder.

Everywhere else a rename is a deletion plus a new file. The deleted copy goes to trash, so the cost is a transfer, never data.

A rename that changes only letter case is applied through a temporary name on stores that ignore case.

### 6.5 Names

**Ferry never rewrites a name to make it fit.**

| Situation | Rule |
|---|---|
| A name the target cannot hold: it contains `\ / : * ? " < > \|`, a control character, or a trailing dot or space, or it is a reserved Windows name | Skipped and reported |
| Two names on one side that differ only by case, going to a store that ignores case | **The name already there keeps its place** and is synced; the other is skipped and reported. Only when neither is there yet does sort order decide: the first is synced |
| The same name in two Unicode forms | Treated as one path. The name is written as it was found on the side it came from. Both forms on one side, going to a store that cannot hold both, are two colliding names, settled as in the row above |
| Two Drive files with the same name in one folder | The newest is synced; the others are skipped and reported |
| A path longer than the target allows | Skipped and reported |
| Google Docs, Sheets and Slides | Skipped and reported: they have no file content to copy. Exporting them is later work |

Skipped files appear **once** in the sync's Problems list, not in every run's report.

**Which of two colliding names is "already there"** is asked of the side that cannot hold both, and then of the snapshot, in this order. The first that points at exactly one of the names decides; evidence that fits both, or neither, is no evidence.

1. The other side holds something under that name now, spelled as one of the two is: letter for letter, or failing that the same but for its Unicode form.
2. The snapshot's row for the name was written for one of the two: it has the stable ID the row recorded, or it is a file unchanged since the row was written.
3. For folders, one of the two holds a file that the snapshot shows was synced, by the same test.
4. Otherwise neither is there, and the first in sort order is synced.

So a `Docs` that appears beside a `docs` a phone has carried for months is the one reported, though it sorts first; and when the phone's copy has been deleted, the deletion is of the `docs` that was synced and not of the newcomer. The rule is the same whichever side holds the two names, for a folder as for a file, and for every target separately. The name that lost is *blocked* (§6.20, 11): nothing under it is copied, deleted or overwritten on either side, and it is looked at again when the name it lost to goes away.

**An empty folder that a run was removing keeps no name.** The folders a run is about to remove are written down before it begins. If the run is cut off, the next one removes each that is still empty and is no folder of the other side under that exact name, and a name that contends with it is synced as if it were gone already: the end is the one an uninterrupted run reaches (P4). An empty folder that no run was removing stays and keeps its name, for somebody may have made it.

### 6.6 Writing safely

1. Before a transfer the engine records the source's size, modified time and version.
2. On stores where a partial file would be visible, it writes to `.<name>.~tmp-<id>` in the same folder.
3. After the transfer it checks the size written, and compares hashes where the destination returns one.
4. It reads the source's details again. If they changed during the transfer, the temporary file is discarded and the item is tried once more at the end of the run.
5. Just before replacing or deleting a destination file, it reads that file's details again. If they differ from what the plan saw, the item is re-classified, which usually makes it a conflict. Where the store supports a precondition on the version, the write carries one.
6. The old destination file moves to trash, the temporary file is renamed into place, and the modified time is set where the store allows.
7. The snapshot row for that path is written **in the same database transaction** that marks the item done.

**An error does not say that nothing happened.** The answer may have been lost, or the store asked again by itself and its second request met what the first had done ("not found", "already there"). After such an error the store is asked what is there, and only that decides: nothing is undone, and nothing is done a second time, for the error alone.

A temporary file that an interruption left is known by its name, which was written down before its first byte, and the next run removes it whatever its age. One that nobody wrote down, as another device's, is removed at the start of a run when it is older than 24 hours. Its name says when it was made, `…~tmp-<id>-t<time>`, and that counts: the file itself has the date of its original, which may be years old while the other device is still writing. The time also keeps two devices, whose runs may have the same numbers, from writing under one name.

### 6.7 Conflicts

The default rule is to **keep both** (D-15). The hub's copy keeps its name. The target's copy is renamed beside it as

```
name (conflict, <side>, <date> <time>).ext        e.g.  notes (conflict, iPhone, 2026-12-22 14.32).md
```

where the side is Ferry's device name for a device folder and the connection's name for a remote one. Both files then sync normally, so every device ends with both. Ferry's device name is a setting, because iOS gives apps only a generic name.

| Kind | Raised when | Default outcome |
|---|---|---|
| Both changed | Both sides changed to different content | Keep both |
| Unknown file in a mirror target | A mirror would overwrite or delete a file Ferry never synced | Keep it; nothing is deleted |
| Empty replacement | A zero-byte file would replace a non-empty one | Keep the non-empty file; ask |
| Type changed | A file became a folder on one side and changed on the other | Keep both |

**Standing rules** a sync can choose instead: newest wins, hub wins, or target wins. The interface names the last two This Device Wins and Remote Wins when exactly one side is a device folder.

- *Newest wins* compares modified times across sides and is **the one place the two clocks meet**. When the times are within 2 seconds, or a side has no modified time, it falls back to keeping both.
- Under every rule the losing copy goes to trash.

The **Conflicts inbox** shows the two versions side by side, with a line comparison for text files, and three buttons: keep mine, keep theirs, keep both. iCloud's own conflict versions are listed there beside Ferry's (§8.2). Resolved conflicts are kept for 30 days.

### 6.8 Trash

- Each side of each pair has its own trash, at `.sync-trash/<date of run>/<original path>` under that side's root. Moving a file there is a rename inside the store, so it is fast on everything except S3 and a folder that is another disk (below).
- **A folder inside a side may be another disk,** such as a USB disk mounted in the home folder of a Raspberry Pi. Nothing can be renamed from there to the trash or to another folder of the side. The file is then copied, the copy checked, the original looked at once more, and only then deleted; a file that changed meanwhile stays. The copy grows under a temporary name (§6.6), and a cut in between leaves the original where it was. The free space asked for before a run (§6.17) is the top folder's disk, not the other one's.
- On **Drive**, the store's own trash is used instead.
- On **S3**, trash costs a copy per file. It is on by default and can be switched off per sync for buckets that keep versions.
- Trash is never scanned or synced.
- Entries expire after 30 days by default and are purged at the start of a run.
- If a store runs out of space, the oldest trash is purged first and the item retried once.
- **If the trash cannot be written, the deletion or overwrite is not performed** and the item is reported.
- **What is on its way to the trash is written down before it goes.** If the run is cut off, or no answer comes, the next run looks, and lists what arrived: it can be put back, and it expires like the rest.
- **Where the old file is copied to the trash and then replaced in one step** (S3, a computer over SSH), the copy is taken away again only when the overwrite surely did not happen: the store said no, and a look shows the old file in its place. After no answer, or when the run was cancelled in the middle, it stays and is listed. It can then be a copy too many; it is never the only one that was deleted.
- A vault's sync trash sits inside the vault, encrypted.

### 6.9 Guards

A run stops before applying anything, and asks, when any of these is true:

- It would delete or overwrite more than 25% of the files on a side, **and** more than 10 files. The percentage is a per-sync setting; the count is a limit.
- A side that had files in the snapshot now lists as empty.
- A top folder is not the one the sync remembers (§6.19).
- It is a first run that is risky, or that the sync is set to review (§6.10). A first run that only copies and matches does not stop.
- The sync is flagged to show its plan: it was reset, or its mode, hub or targets changed after it had run (§6.18).
- The plan would not fit in the free space a side reports (§6.17).

A stopped run shows its plan. The user approves it once, or cancels. An unattended run that stops sends a notification and waits.

What stopped a run is kept with the run, for each target: which guard, and its numbers (how many files would be removed, out of how many, against which percentage; how many bytes are needed and how many are free; how many conflicts a first run would raise; how many files it would copy each way between two folders with nothing in common). Asking a sync what it is waiting for answers from that record and starts nothing, so the question can be shown again after the app restarts, and by a run nobody was watching.

Each guard has a stable code, which a stopped run's detail carries (several with commas between) and for which the core has a sentence (`error_words`, ARCHITECTURE §5.1.1):

| Code | The run stopped because | Numbers kept |
|---|---|---|
| `first_run_conflicts` | A first run would raise a conflict (§6.10) | Conflicts |
| `unrelated_folders` | A first run would merge two folders with no file in common (§6.10) | Files to the hub, files to the target |
| `first_run` | It is a first run and the sync is set to review it (§6.10) | |
| `needs_preview` | The sync was reset or changed (§6.18) | |
| `too_many_deletes` | It would delete or overwrite more than the percentage, and more than 10 files | Side, files removed, files held, percentage |
| `empty_side` | A side that had files now lists as empty | Side |
| `identity` | The top folder is not the one remembered (§6.19) | Side |
| `no_space` | The plan would not fit (§6.17) | Side, bytes needed, bytes free |

The engine never treats an empty listing as "everything was deleted". The first listing of a newly picked folder on iOS can wrongly come back empty; this guard exists for that, for unmounted shares, and for wrong folders.

### 6.10 First run

With no trustworthy snapshot, **nothing is ever deleted, in any mode**.

- A path on both sides with the same size, and the same hash or a modified time within 2 seconds, is recorded as already in sync.
- A path on both sides that differs is a conflict.
- A path on one side is copied to the other, except that a mirror or add-only sync never copies from target to hub: in a mirror the extra file is raised as a conflict, in add-only it is left.

**A first run applies without asking when it is plainly safe** (D-19): when all it would do is copy files to a side that lacks them, make folders, and record files that already match. Nothing that exists is changed by such a run, so there is nothing to review. It stops and asks, as any guarded run does (§6.9), when:

- **it would raise a conflict**, of any kind and under any conflict rule: a path that differs on the two sides, a file a mirror target holds that the hub does not, a file where the other side has a folder that is not empty. Different things under the same name are the mark of a wrong folder, and a rule that settles a conflict by replacing a file would replace one here (`first_run_conflicts`, with the number of conflicts);
- **it would merge two folders that have no file in common**: no path is the same file on both sides, and the run would copy files in both directions. That is the other mark of a wrong folder, and it is tedious to undo. Only a two-way sync can do it: an add-only sync copies one way and changes nothing that is there, and a mirror already asks about the files it does not know. Folders of the same name are not files in common; what the filters leave out is not counted (`unrelated_folders`, with the files that would go each way);
- **any other guard trips**: free space, a folder that is not the one remembered (§6.19), a sync that was reset or changed (§6.18);
- **the sync is set to review its first run**: a per-sync setting, *Review the first run before it applies*, off by default. With it on, every first run of the sync shows its plan and waits, whatever it would do (`first_run`).

It does not matter who started the run: one started by a schedule, a Shortcuts action or a wake in the background goes ahead or stops by the same rule. Preview is always there for a sync that has not run, for anyone who wants to look first.

### 6.11 Several targets

- Each hub-and-target pair has its own snapshot and is planned and applied by itself, in the order the targets are listed.
- A pair whose target cannot be reached is marked waiting. The other pairs run. The waiting pair catches up at the next run from its own snapshot.
- If a later pair brings changes into the hub, the earlier pairs are run once more, so one run leaves every reachable target up to date. There is **at most one extra pass**.
- How the run ended is kept for each pair as well as for the whole run: its result, the unmet condition or the guards that stopped it, the numbers of its plan, and how many items were done, failed and skipped. A history line of a sync with several targets can therefore say which place waited and which was stopped. The record is of the pair's last pass in that run, and goes when the run's history line does.

### 6.12 Overlap and concurrency

- A sync's hub and target may not be the same folder or one inside the other. This is refused when the sync is saved.
- Two syncs may share a folder. This is how a chain such as phone to server to bucket is built.
- Two syncs whose folders are nested are allowed with a warning.
- **Syncs with the same folder, or with folders inside one another, take turns**, on a phone and on a computer alike. A run waits until no other holds a folder that is the same as one of its own, inside it or around it. At most two runs are active at once on a phone, three on a computer (§28.6), and a run that waits for a folder takes none of these places.
- A sync cannot use a git working copy's `.git` folder; it is always excluded.

### 6.13 Failures and retries

| Failure | Response |
|---|---|
| A transient error on one item | Retried 3 times, after 1, 4 and 16 seconds |
| An item still failing | Marked failed. The run continues. Its snapshot row is untouched, so the next run tries again |
| Five items in a row failing as unreachable | The run pauses as waiting for connection. Its journal is kept |
| A network drive of this computer whose server is gone ("host is down", "stale file handle", "not connected", and "input/output error" when the folder is on such a drive) | The same: unreachable, and the sync waits |
| A disk of this computer that cannot read or write, or was pulled out ("input/output error", "no such device") | The item fails with `disk_error`, the others go on. When the folder itself cannot be read the run fails, and nothing in it counts as deleted |
| An authentication error | The run stops. The connection is marked as needing sign-in |
| The app is suspended or killed | Nothing is lost. The next run plans again; completed items are already in the snapshot |
| A large download interrupted | Resumed from where it stopped if the source's version is unchanged. Resuming uploads is later work |

### 6.14 Filters

- Patterns use `.gitignore` syntax and apply to both sides.
- They come from three places, in order: Ferry's built-in list, the sync's own filter text, and the `.syncignore` files in the folders themselves, below. A later one outranks an earlier one.
- The built-in list: `.DS_Store`, `._*`, `Thumbs.db`, `desktop.ini`, `~$*`, `.~lock.*`, `.sync-trash/`, `*.~tmp-*`, `*.~old-*` (§17.5), and `.git/` unless the sync opts in.
- **Hidden files are included by default.**
- Optional limits per sync: largest file size, oldest modified date, and a smaller size limit that applies on mobile data.
- A path that becomes excluded is dropped from the snapshot and left alone on both sides. It is never deleted.
- A path that becomes included is treated as on a first run.

**A `.syncignore` file may be in any folder, on either side** (D-20). Its patterns are about that folder and what is below it: `/a` is `a` in that folder, `a` is any `a` below it.

- **Within one side**, the file nearest the item outranks the ones above it, and any of them outranks the sync's own text. As in git, nothing below a folder that is left out can be brought back by a file inside it.
- **Between the sides**, what either side's files leave out is left out on both. A file on the hub therefore counts for every target, a file on a target for that target only.
- **A file that leaves out everything in its folder skips the folder.** That is the file Ferry writes for Don't Sync This (§6.15): it has a pattern that matches every name (`*`, `**`, `/*` or `/**`) and no `!` pattern after it. The folder itself is then out of the sync too: it is not made on the other side, not removed, and not counted.
- **Whether the file is itself synced follows from its own patterns, by no other rule.** `*` matches `.syncignore`, so a file that skips its folder stays on the side it was made on: deleting that one file resumes the folder, and no other side can bring it back. A file with patterns for some names only is an ordinary file of the user's and is synced like any other, so both sides come to hold the same rules. A list that begins with `*` and brings names back with `!` leaves itself out and stays where it is, unless it says `!.syncignore`.
- **A copy does not outvote its original.** Where a run once synced a `.syncignore`, one side's is unchanged since, and the other side's has been edited or deleted, only the edited (or deleted) one speaks. Otherwise taking a pattern away on one side would do nothing until the run after. This holds only while the edited file is itself synced: one that now leaves itself out will not replace the copy, so the copy goes on speaking. In a mirror and an add-only sync the hub's file always speaks: the target's word never undoes the hub's (P6). A file that was emptied does not outvote one with patterns either: like any empty file it is not carried over the other (§6.2), and both speak until the conflict is settled.
- **When the folder itself is gone from one side**, its file there was not deleted by itself. The other side's file goes on speaking, and stays for as long as its folder holds anything it leaves out. It does not bring the folder back by itself: a `.syncignore` goes to a side that lacks its folder only along with something else in that folder.
- **A mirror's or an add-only sync's target may hold a `.syncignore` of its own.** It is left alone: not a conflict, and never copied to the hub. In an add-only sync, a file that is deleted on the hub stops speaking, and the target's copy of it stays (P6) and is silent.
- **A file on one side where the other has a folder** is kept as an open conflict, and not settled by renaming the folder (§6.7), when the target's folder holds something left out by hand or by a `.syncignore`: it would be moved along.
- A `.syncignore` is never followed as a renamed file. A pattern also applies to the name Ferry gives a conflict copy (§6.7): one that matches it stays on the side it was made on.
- **One that goes because its folder is gone from the other side goes last:** after everything else in the folder, and only when all of that was done. Until then it speaks, and what only it brings into the sync (by a `!`) would be left half done by a run that is cut off in between.
- A run that itself writes, moves or removes a `.syncignore` plans that pair once more before it ends, so that the next run finds nothing to do (P3).

**When a `.syncignore` cannot be read, its folder is skipped, never synced as if the file were not there.** A file that is listed but cannot be opened, is over 1 MB, is damaged, is a link, holds a zero byte or is not UTF-8 text says that somebody wanted something left out, and not what.

- Its folder, with everything below it, is left alone on both sides for that run, and the file is reported under Problems (`ignore_unreadable`). The snapshot keeps what it knows of the folder, so the next run that can read the file carries on where the last one stopped.
- At the top of a side it is the whole pair that is left alone: the pair fails with `ignore_unreadable` and the side.
- When the store itself cannot be reached, the pair waits or fails as for any other call (§6.13).
- A line that is not a pattern git would know is taken as git takes it. No text is malformed for its patterns.

**When the file comes or goes.** The files are read after the listing, and only the ones the listing shows. Between a listing and the end of a run a file can appear:

- Just before a run removes or replaces anything, it looks once for each folder above it, on both sides, for a `.syncignore` the plan did not know of. If there is one, nothing in that folder is removed and the pair is planned again. A file that appears in the instant between that look and the removal is not seen. A copy to a name that was free is not held up by this: it removes nothing.
- A folder that was skipped at the last run and whose file the listing no longer shows is asked about once more, directly, before it is taken for resumed. A listing that left the file out does not resume a folder.
- **A skipped folder that is gone, file and all, is not resumed.** If the folder was skipped by a file on one side, and that side no longer has the folder while the other has, it stays skipped, and is listed as such, until the folder is there again without the file or is included by hand (§6.15). So deleting or renaming a skipped folder on the phone neither brings the server's copy back to the phone nor touches it. This is remembered in the database; a first run (§6.10) remembers nothing and copies. A store that has no empty folders (S3) cannot tell a deleted folder from a deleted file, and there the folder is resumed.

### 6.15 Exclusions

A new sync covers everything under its folders (D-09). Afterwards, any folder or file can be left out by hand. The example from the brief: all of Google Drive on the phone, except `movies/`.

**A folder is skipped by a file; a single file is excluded in the database** (D-20).

*Don't Sync This* on a folder puts a `.syncignore` in it, on the side where it was asked for, and does nothing else. From the next run on, the folder is left alone on both sides (§6.14): nothing in it is copied, changed or deleted on either, its rows leave the snapshot, and the copies already made stay (P7).

- **The file holds two lines**, a comment and `*`. The comment is `# This folder is not synced. Delete this file to sync it again.` It names no app (§17.5).
- **Asked for on the hub, it holds for every target; on a target, for that target.**
- **Deleting the file, with any program on any device, resumes the folder.** So does *Sync This Again*. Resuming is a first run for that folder: what is there on both sides is matched, what is missing is copied, nothing is deleted, and two different versions are a conflict under the sync's rule (§6.10, §6.7).
- **A `.syncignore` that is already there is the user's.** Its text is kept, and the two lines are added at its end; Sync This Again takes out the lines that skip the whole folder and leaves the rest. The file is deleted only when no pattern is left in it.
- **Sync This Again looks at every side the question is about**, removes each file that skips exactly this folder, and takes back an exclusion of it in the database. When the folder is out because a folder above it is, nothing is changed and the answer names that folder.
- **When the file cannot be written** because the side is read-only, the call refuses with the code `sync.skip.read-only`, and the app offers the exclusion in the database, which works for a folder as it does for a file. Those made before this rule keep working, and are listed with the rest.
- **The copies can be removed later**, to free space, for a folder that is skipped, by the rules of the table below. The `.syncignore`, and the folder that holds it, stay. If a run has come between, the snapshot no longer knows the folder; then a copy is removed only if both files are read and hold the same bytes, up to the 256 MB limit, and is kept otherwise.
- **When a sync is made**, folders of its first folder can be switched off before the first run. The files are written when the sync is created and before it can run. If creating it fails, the files that were written are deleted again.
- **The file is about the folder, not about one sync.** Another sync that has the same folder in it, or as a side, honours it too. Where that is so the app asks first, and offers the exclusion in the database for one sync alone.

Which folders are skipped, by a file on which side, and which are skipped but gone, is kept in the database as the last run found it (`skipped_folder`), so the sync's Not Synced list and the marks in Browse cost no request.

A filter is a pattern that matches names. An exclusion is one specific item, kept in the database:

| Question | Rule |
|---|---|
| What does an exclusion belong to? | One target of a sync, or all of them. Drive can go whole to a server and, without `movies/`, to the phone |
| How is it stored? | In the `exclusion` table: the path, and the item's stable ID where the store has one |
| What if the item is renamed or moved on the hub? | With a stable ID, the exclusion follows it. Without one, the renamed item is new and syncs; the space check (§6.17) is the backstop |
| What happens on the hub? | Nothing, ever |
| What happens to copies already on the target? | The user chooses when excluding: remove them, or keep them. The dialog shows the space that removing would free |
| How does removal work? | Each file is first confirmed to match the hub, by the snapshot and a fresh check of the hub. A file with changes not yet synced is synced first. Then the target's copy is deleted outright, not moved to trash. **This is the one place the engine deletes without trash**: the purpose is to free space, and the hub's copy has just been confirmed |
| And if kept? | The copies stay and stop updating. Browse marks them as kept, not syncing |
| What does a run do with an excluded path? | Ignores it on both sides. It is not in the snapshot. A file that appears there is neither copied nor deleted, and a deletion on the hub does not reach the target |
| How is an item included again? | It is treated as on a first run: what is already there is matched, the rest is copied, nothing is deleted |
| Is it portable? | Exclusions are part of the configuration export (§13) |

### 6.16 Placeholders

An excluded item, or a folder skipped by a file (§6.15), still appears in its place when the target folder is browsed in Ferry, marked Not on This Device. Opening it goes to the source.

- The core provides a **merged listing** for any folder inside a sync target: the entries really there, plus the hub's entries that are excluded or not yet synced, each flagged.
- Opening a placeholder folder continues browsing at the same path in the hub location. Opening a placeholder file opens it from the hub, by the rules for opening remote files (§9.3).
- **Nothing is written to disk for a placeholder.** Other apps and the Files app see only real files, and a run can never mistake a placeholder for content.
- Offline, placeholders are drawn from the listing cache. Opening one reports that the source cannot be reached.

### 6.17 Space check

Before applying a plan, the engine adds up what each side will receive and compares it with the free space that side reports. A run that would not fit stops before copying anything and says how much is needed. This also catches a large folder arriving unexpectedly.

### 6.18 Changing or deleting a sync

- Changing the mode, or adding or removing a target, keeps the snapshots. The next run shows a preview.
- Changing a folder discards that pair's snapshot. The next run is a first run. The same goes for a folder that now lies elsewhere because its connection was changed, and then the run asks first: §6.19 says what counts as elsewhere.
- Deleting a sync removes its definition, snapshots and history. **It never touches files on either side.** It offers to empty the sync's trash or leave it.
- A sync with a side inside a locked vault does not run. It shows as waiting for unlock.
- A sync with a side inside a vault that was unlocked to skip unreadable entries does not run either (§10.4). It waits, saying so, and runs once the vault is unlocked the ordinary way.
- **Reset** is an action on every sync. It discards the snapshots, so the next run is a first run.

### 6.19 Identity of a location

A snapshot is only trustworthy if both folders are the ones it was taken from. **Ferry writes nothing into a folder to know it again.** It remembers, in its own database, the stable ID the store gives the top folder of each side, and compares that at every run.

- **What is remembered.** When a first run finishes (§6.10), and after a Reset (§6.18), the engine reads the ID of each top folder and the pair keeps the two. An ID is read when the side is listed and again when it is recorded; one that is not the same both times, is missing, or is all zeros is not recorded, and that side then has none.
- **Before every run** the engine reads the ID of each top folder again. If a side has an ID remembered and the folder there has another one, or none, the snapshot is set aside, the run plans as a first run, which never deletes (P8), and stops with the `identity` guard (§6.9) before anything is done: "This does not look like the folder this sync used before. If the server was moved to new disks or restored from a backup, confirm it is the same folder." Approving runs it as a first run and remembers the folder that is there. This covers a share re-created on the server, a folder swapped for another of the same name, a share that is not mounted (the server answers with the empty folder it would be mounted on, which is another folder), and a database restored onto another device.
- **The same folder, emptied or changed, is not another folder.** Its ID is the same, so nothing is asked about identity; the empty-side and too-many-deletions guards of §6.9 are what stop a run then, as they always were.
- **A top folder that is not there at all** cannot be listed, and the run ends there with the store's error, before a plan exists.
- **The cost, accepted** (decided 2026-12-28): after a server moves to new disks, or a folder is restored from a backup, the folder has a new ID and each sync on it asks once.
- **A sync with a trusted snapshot and no ID remembered** for a side (it was made before this rule, or its store only now gives IDs) remembers the ID it finds at its next run and asks nothing: the snapshot was already trusted, and the guards of §6.9 hold for that run as for any.

What the ID is, store by store:

| Store | The top folder's ID | Known limits |
|---|---|---|
| SMB | The share's volume serial number with the folder's file number (§8.3) | Samba's file number is the inode number, and an inode is given out again once a folder is deleted (§27, 2026-12-22): a folder deleted and made again, or a share whose top is the top of a new disk formatted the same way, can have the ID the old one had. It is then empty or holds other files, and the guards of §6.9 are what stop the run. Whether a NAS keeps file numbers across a restart and a firmware update is not proven ⚠ V-nn |
| Google Drive | The folder's Drive ID | None known: an ID is never given to another folder |
| A folder on the device, iCloud Drive | The folder's file number with the time it was made, on APFS only | Not the device number, which can change at a restart. On a volume that is not APFS (a FAT or exFAT drive) file numbers are made up at each mount, so there is no ID. Whether iCloud Drive keeps a folder's file number when the folder is evicted and fetched again is not proven ⚠ V-nn |
| A vault | **None** of its own | A folder inside a vault is reached only with that vault's key, so another vault at the same address does not open at all; a folder swapped for another inside the same vault is guarded as a side with no ID is |
| WebDAV, S3, and any location whose probe (ARCHITECTURE §6.3) found that IDs are not kept | **None** | See below |

**A side with no ID has nothing to be recognised by**, and Ferry writes no file to stand in for one. What protects it is §6.9 alone, and this is exactly how far that goes: a folder swapped for an empty one stops the run (`empty_side`); a folder swapped for one of other files stops it (`too_many_deletes`); a top folder that is gone ends the run with the store's error, or, where a store has no folders of its own (S3), is an empty folder and stops the run as one. **Not noticed:** a folder swapped **on the server itself**, behind an address that stayed the same, for one holding nearly the same files, such as an older copy of itself, where what is missing is under the sync's limit. Those files are taken for deleted and go to the other side's trash (§6.8), from which they can be restored; nothing is destroyed (P1), and nothing is asked. A change made **in Ferry** is always noticed, as follows.

**A side that is led elsewhere in Ferry** (since 2027-01-01). What a sync remembers was learned at one place. Ferry knows when a person tells it to look at another, so that does not depend on an ID. The change and the forgetting are one transaction: the snapshot of every pair with a side there is discarded, and a sync that has run shows its plan at the next run and waits for approval, whoever or whatever starts it. That run is a first run, which never deletes (P8).

- **What leads elsewhere:** on a connection, the address, the away address, the port, the user, the domain, signing in as a guest or not, the share, the folder paths begin in over SSH, another way to the files of a computer over SSH when a person accepts it (§8.12), a bucket, its prefix, its region, its endpoint and the access key ID, a Drive's top folder, and the account. For a Drive account, a sign-in by another person, or by one whose address Google does not tell. For a folder of the device, another path, unless the folder has an ID remembered: then the ID decides, and a folder that was only moved asks nothing. In doubt Ferry asks: a question costs a moment, the other mistake costs files. Changing only the address of the same server therefore asks once too.
- **What does not:** the name, the password or the key signed in with, an accepted certificate or key of the server, what carries a terminal, the way a bucket's address is written, and the same address in other letters. Nothing is asked.
- **Reached through it** means all of it: every folder on the connection, folders inside those, a vault whose files are kept there, and folders in the vault. Such a vault is locked, since unlocked it would go on using the old place. In a sync with several targets only the pairs concerned forget.
- **A run under way** is ended first, and the change waits until it has; runs asked for meanwhile wait for the change. So nothing learned at the old place is written after it. A plan that waited for approval is gone, and an approval given before the change does not count after it. What the system was still transferring, and conflicts that were open, end with the change; the next run finds again what is still so.
- **Copies, moves and deletions in the queue** (§9.2; since 2027-01-02; 0.13.0 did not do this) name files of the old place. While the change is made none runs there and none starts. In the change's own transaction every one that had not finished ends as failed, code `led_elsewhere`, and cannot be resumed: those that waited, ran, were paused or interrupted, and those that had failed. So there is no moment, and no end of the app, after which one goes on at the new place. When nothing leads elsewhere after all (the same person signed in again, a change that failed) what was stopped goes on.
- **Files being brought in** from outside (§9.1: Import, and what another app shared) are not ended, because the files may exist nowhere else by now. They wait, paused with the same code, until a person resumes them, and then ask again about every name that is taken. A folder of the same name at the new place is where they then go.
- **An open file that was changed and not saved** stays as it is and is still listed. Saved without more, it is never written over the file of that name at the new place, even one of the same size and time: the save answers that the file changed, with the three offers of §9.3. That holds for a text in the editor and for a draft of one that is put back (§22.2), as for a working copy. For this every location has a number that goes up in the change's own transaction; what is read carries it, and a save with another number asks.
- **What another app shared, with a folder chosen for it,** and that Ferry has not filed yet, loses that choice: the sheet of §21.6 says that the connection or folder was changed, and asks where it goes. Nothing in the background files it.
- **The Transfers screen says why** a paused import waits, and what Resume and Cancel then do.
- **A Google sign-in cut short** after Google answered, before it was known who signed in, counts as another person's at the next start.

### 6.20 Clarifications from building the engine

Where the sections above were silent, or two of them pulled apart, the engine was built to the reading that cannot lose data (P1), and the reading is recorded here. Every one is covered by a test in `core/crates/ferry-engine/tests`.

**Detecting and comparing (§6.1, §6.10)**

1. *Unchanged* is tried in this order: version tag; modified time within 2 seconds; a content hash where the store supplies one of the kind the snapshot holds; and where a side has none of the three, size alone.
2. *The same content*, for two files on different sides: different sizes are different; hashes of one kind decide; failing that, modified times within 2 seconds mean the same (the first-run rule of §6.10); failing that the engine does not know, reads both files up to the 256 MB limit and plans again with the answer. Past the limit the two are treated as different.
3. A file that looks changed on one side (a new time or version) while both stores supply a hash of one kind and the two hashes agree has not changed in content: nothing is copied, and the snapshot notes how it looks now.
4. A path is compared by a key: its name in NFC, and folded for case when either side ignores case. A new file is written into an existing folder under the spelling that folder already has. A rename that changes only case is not carried across.
5. A file missing from a side that could not have held its name (§6.5) is not a deletion: it is skipped and reported.

**Actions (§6.2 to §6.4)**

6. P3's "zero actions" counts what changes a store or the snapshot. A skipped link, or a conflict still waiting in the inbox, is reported on every run and changes nothing.
7. Mirror: a file on the target that Ferry never put there (new on the target; or new on both and different; or changed there while the hub's was deleted) is kept and raised in the conflict inbox. It is never deleted by rule.
8. Add-only, where the rule picks the target's version: nothing flows back (P5), so both files stay. The target's file is recorded as its own, not as a copy of the hub's: an add-only run leaves it alone from then on, and if the sync later becomes two-way it is carried to the hub, so that two-way still converges (P2).
9. Renames are followed per file, never per folder; not in add-only; and in a mirror only from hub to target.
10. A folder is recorded only when both sides hold it and can hold empty folders. A folder is removed only if it is empty once the plan has been applied. Where a file on one side meets a folder of the same name on the other, the folder makes way without a conflict if every file in it is one Ferry synced there and is unchanged, or if it holds nothing at all. That is so on a first run too: removing a folder that holds nothing deletes no file (P8).
11. A link or special file is a skipped item in the run's report, not an issue of the sync. Links, special files and the losers of a name collision are *blocked*: never treated as absent, so nothing is ever deleted or overwritten on their account. When a plan takes away the name another one lost to, the engine plans again in the same run.
12. Ferry's own names are never copied, deleted or counted, whatever the filters say: `.sync-trash`, temporary files, the backups of a replace, and the scratch folders `.~probe-*` (a store probe) and `ferry-conformance-*` (the store test suite).

**Conflicts (§6.7)**

13. Keep both: the hub's file keeps the name; the target's is renamed beside it on the target, the hub's version is copied to the target, and in a two-way sync the renamed copy is copied to the hub. Where a file and a folder contend for one name, the target's item is renamed and the engine plans again.
14. Never replace with an empty file applies when a rule would pick the empty file. Keep-both with an empty file on one side is an ordinary keep-both: nothing is replaced.
15. Newest wins when both sides have a time and the times are more than 2 seconds apart; otherwise both are kept.

**Writing, trash and interruption (§6.6, §6.8, §6.13)**

16. Where a day's trash folder already holds the path, or holds a file where a folder is wanted, the file goes to `.sync-trash/<date>.<n>/…`. A file moved to trash is recorded at once, not when its item completes.
17. The journal names what an interrupted item may have left: its temporary file; the hidden copy of a file on its way to another disk of the same store, for the trash or a new folder; the destination of a move made by copy and delete on a store that cannot rename; and the real name of a file written directly on a store that has neither atomic writes nor rename. The next run finishes the move if the destination holds the same bytes; a file shorter than the one being sent is the engine's own partial write and is moved to trash (not deleted, in case it is not what it seems); anything else is left for the planner to look at afresh.
18. On a store with no atomic way to swap two files, a run that is killed while replacing a file, or whose store becomes unreachable at that moment, may stop between the old file reaching trash and the new one landing. The old content is in trash (P1) and the next run puts the new file in place (P4). This is the only moment a file can be absent from where an add-only sync or a first run found it.

**Guards and several targets (§6.9 to §6.11)**

19. Approving a stopped run starts a new run. It is planned afresh and goes ahead only if it trips no guard other than those approved, with no more deletions than were shown.
20. Before anything is applied, every pair is planned and an unapproved guard on any pair stops the whole run. A pair whose plan must be made again because an earlier pair changed the hub is checked again; if the new plan trips a guard, that pair is held for approval and the others finish.
21. A first run ignores the snapshot entirely. The snapshot is trusted once one pass has been applied to its end, including a pass in which some items failed: a failed item has no row and is planned again. The extra pass of §6.11 that follows in the same run is an ordinary run.
22. With several targets, the pairs meet the hub one after another, and where two targets disagree about a file the outcome depends on that order. An outage of one target leaves that pair waiting while the others run, and a run killed part-way through a later pair resumes with the earlier pairs first: either way the order is another, and a conflict between two targets may fall the other way. P1 to P3 and P5 to P9 hold in every order. So it is where one target brings a new `.syncignore` and another a file it leaves out: a third gets the file only if its pair meets the hub between the two. P4's "same end state" is promised for a pair; across targets that disagree with each other it is promised only that nothing is lost and that the sync settles.

    A name collision (§6.5) between what two targets hold does **not** depend on the order, with one exception. Where one target cannot tell `Docs` from `docs` and already holds one of them, it keeps the one it holds, whichever pair brought the other to the hub and whenever: together in one pass, a run apart, or in a run that was killed and started again, the end is the same, and it is compared in the generated histories like any other (scenario seed 2689 is what the earlier rule, first in sort order whatever was there, made of this). The exception is two colliding names that are *both new* to that target. Met together, in one pass, the first in sort order is synced. But a run killed after one of them reached the hub and before the other did has that target's pair meet the first name alone when it starts again, and take it; when the second arrives, the first is the name already there. No rule that looks at what is there can make these two ends one without taking away a name the target was right to be given, so here too P4 promises only that nothing is lost and that the sync settles, and what lies below those two names is the one thing the histories do not compare. Either way the collision is reported as an issue, nothing under the name that lost is changed on the target that cannot hold both, and nothing is lost.

**Exclusions (§6.15)**

23. Removing a target's copies of an excluded folder deletes a file only when it is shown to be the hub's: by the hub's hash where there is one (the target's file is read to check, up to the 256 MB limit), otherwise by the snapshot. A copy that cannot be confirmed is kept and reported.

**Vaults (§6.18, §10.4)**

24. Whether a side would leave entries out of its listing is asked of the store itself when the run opens it, before anything on it is read, cleared or planned: a vault unlocked to skip unreadable entries says so, and so does a folder of one (§6.21). The pair then ends *waiting*, with the detail `locked.skipping_unreadable:hub` or `locked.skipping_unreadable:target`, as a pair whose vault is locked ends with `locked`: the code is that kind with a finer reason, because to a sync such a vault is locked, and whatever shows a locked vault's sync as waiting and starts it again when the vault is unlocked does the right thing here without knowing more. As the hub it holds every target; as one target it holds that pair and the others run (§6.11). It is not a guard: there is no plan to show and nothing to approve, because no plan made from such a listing can be trusted. Preview answers the same way and makes no plan for that pair.

**First runs (§6.9, §6.10, D-19)**

25. The exact test for a first run that asks, made on the finished plan of one pair: it raises `first_run_conflicts` when the plan holds one conflict or more (or, which no plan of a first run does, a file to trash, a file to replace or a rename); otherwise `unrelated_folders` when the plan records no file as the same on both sides and copies at least one file to the hub and at least one to the target. Two empty folders, one empty side, and a folder that holds nothing making way for a file (rule 10) raise neither. A first run that follows a folder found not to be the one remembered raises the identity guard as before, and one that follows Reset or a changed folder is flagged to show its plan as before (§6.18): neither is made easier by this.
26. A sync is flagged to show its plan (§6.18) only once it has run. A change to the mode, the hub or the targets of a sync none of whose pairs has a trusted snapshot flags nothing: there is no earlier state the change could be measured against, the sync is still new, and its first run asks for the reasons of §6.10 alone. Reset always flags. A sync made by a build from before D-19 and never run to its end loses the flag it was made with when the database is brought up to schema 6.
27. An approval of `first_run_conflicts` holds for a plan with no more conflicts than were shown; an approval of `unrelated_folders` holds for the run that follows it (rule 19).
28. A first run that went ahead unasked and was cut off is still a first run when it starts again: the rows it wrote are not believed (rule 21), nothing is deleted, and the run that finishes it has nothing new to ask.
29. No file of a first run is handed to the system to transfer (§15), whether or not the run would ask: the snapshot is not yet trusted and the folders' IDs are not yet remembered, and only a run does either.

### 6.21 A folder inside a location as a side

A side of a sync is a folder. It need not be the top of a place the user added: "the 2024 folder of the photos on my NAS" and "the Backups folder inside my vault" are sides too, and choosing one must not add a place to Browse.

- **Asking for a folder of a location returns something a sync can use as a side**, and adds nothing the user can see. The same folder asked for twice is the same side. The root of a location is the location itself. A folder of a folder is a folder of the place both are in.
- **Any location will do**: a device folder, a folder on a connection, the inside of a vault. Inside a vault the side is that folder of the unlocked vault and nothing else: it is locked when the vault is, it locks with it, and a run that needs it then waits (§6.20, 22). The names inside it are kept off the device exactly as the vault's are (§10.5).
- **A hub's folder must exist.** A target's is made if it is missing. A file with that name is refused.
- **Everywhere a sync is shown, such a side is shown as its place and the path**: "NAS › Photos/2024". It is never listed among the places and never offered as a place to browse, rename or remove. The core refuses to rename or remove one as a place (`Conflict`, code `location.hidden`), whoever asks: it goes when the sync that uses it does.
- **Browsing the place shows the sync.** The marks of §17.2 appear on the rows of that folder, and below it, when it is reached through the place it is in.
- **The place cannot be removed while a sync uses a folder of it**, and says so with the syncs that do. A vault likewise. When a folder picked from another app moves, its sides move with it (§19.6).
- **Overlap is judged on the folders themselves** (§6.12): a side inside another side of the same sync is refused, whichever way each was named.
- **A side no sync uses is forgotten** by itself: when the sync or target that used it is removed, and at the next start for one that was asked for and never used. Nothing on any store is touched by either.
- **The identity** (§6.19) is that of the folder that is the side, as for any side: on an SMB connection to all shares (§8.11) it is read through the share the folder is in.

How it is built, and why a side is not simply "a location and a path", is ARCHITECTURE §8.

### 6.22 Comparing two versions

The Conflicts inbox compares the two versions of a text file line by line (§6.7), and the same comparison is there for any two files (`ferry diff`).

- **Left is the hub's version and right is the target's.** When a conflict was settled by keeping both, the right side is the conflict copy. A line only on the left is *removed*, one only on the right is *added*, and the rest are *unchanged*; each carries its line number on each side.
- **Hunks.** Changes are given with a number of unchanged lines around them, three unless asked otherwise, and changes whose surroundings meet are one hunk. The numbers of lines added and removed are for the whole file.
- **It is the shortest list of changes** between the two lists of lines, unless the two are more than 1,500 changes apart: then what both begin with and end with is unchanged and everything between is given as one replacement, and the comparison says so (`coarse`).
- **Line endings count, and are named.** A file that differs only in its line endings, or in whether its last line has one, is different, and the comparison says that this is the only difference, so the screen can say "only the line endings differ" in place of a page of lines that look the same.
- **Not everything is compared.** A file over 1 MB is *too large*; a file that is not UTF-8, or holds a zero byte, is *not text*. Both are answers, not errors, and the inbox then shows sizes and dates alone. Two files with the same bytes are *the same*, text or not.
- **Nothing is written.** Both files are read into memory, so a file inside a vault is compared like any other and nothing of it touches the device (§10.5).

### 6.23 Scanning from a change feed

A store that can say what changed since a mark (Google Drive) need not be walked on every run. For a side that is a folder on such a store, and is not a vault, the engine keeps the last listing it made and brings it up to date from the feed. **The result must be the listing a walk would give, or the walk is made.**

- **What is kept.** Every entry of the last listing, with the feed's mark, in the database (`scan_entry`, `scan_state`); the two change in one transaction. The mark is taken *before* a walk starts, so a change made during the walk is told again afterwards and never missed.
- **What the feed may change by itself.** A file that is new, changed, moved or renamed, and a file that is gone. A change that names only an identity is looked up among the kept entries. A folder that is told again with the same path and identity changes nothing.
- **What sends the engine back to a walk.** Anything else about a folder (made, moved, renamed, removed: what is below it cannot be known from the feed); a file whose folder the listing does not know; a name the listing does not have while it has the same one spelled another way, or the same identity elsewhere, or something below it; on a store that holds no empty folders, a folder whose last item went; a mark the store no longer honours; more changes at once than 1,000 plus a quarter of the listing; no kept listing. So does time: a walk is made every 7 days and every 50 scans whatever the feed says, and at once if the clock has gone backwards.
- **Nothing is removed on the feed's word alone (P1).** When a plan made from a feed listing would move anything to the trash or remove a folder, both sides are walked in full and the plan is made again; only that plan is carried out.
- **A run that did not go cleanly distrusts what is kept.** After a run in which the plan had to be made again, or anything failed, the kept listings of both sides are dropped, and the next run walks.
- **Ferry's own files** (the trash, temporary names) are followed loosely: a change to them never forces a walk, and they are never part of a plan.
- An overwrite is still protected by the check of the destination made just before each file is replaced (§6.9); a listing that is behind costs a skipped file, not a lost one.

⚠ V-03: proven against the simulated store and a fake Drive (a property test compares the feed listing with a walk over 300 random histories). It has met no real Drive: how late Drive's feed can be, and whether it ever omits a change, is not known. The numbers above (7 days, 50 scans, 1,000 plus a quarter) are choices, not measurements.

---

## 7. The engine's promises

These are the properties the generated tests assert after every run (ARCHITECTURE §13). They are the engine's contract. A change that breaks one is wrong, whatever else it achieves.

| | Promise | Meaning |
|---|---|---|
| **P1** | Nothing is lost | Every file content that existed before a run exists afterwards: in place, in a conflict copy, or in trash |
| **P2** | Two-way converges | After a run with no conflicts and no skipped files, both sides are identical |
| **P3** | A second run does nothing | Running again at once plans zero actions |
| **P4** | Interruption is safe | Stopping after any action and running again reaches the same end state |
| **P5** | Mirror and add-only never change the hub | |
| **P6** | Add-only never deletes | |
| **P7** | Excluded and filtered paths are never touched | On either side, except by the explicit remove step of an exclusion (§6.15) |
| **P8** | A first run never deletes | In any mode |
| **P9** | Guards hold | No plan over the threshold is applied without approval |

What each promise means at its edges (what counts as an action for P3, the one moment a file being replaced is in trash and not yet in place for P4, P6 and P8, the order of several targets for P4) is stated in §6.20.

---

## 8. Stores

Every store sits behind one storage interface in the core (ARCHITECTURE §6). This section gives what each store does as the user and the engine see it. Library choices and implementation notes are in ARCHITECTURE §7.

| Store | Phase | Platforms |
|---|---|---|
| Device folders | 1 | All |
| SMB | 1 | All |
| S3 and compatibles | 1 | All |
| Google Drive | 1 | All |
| iCloud Drive | 2 | iPhone and iPad; a Mac later. Not Android |
| WebDAV | 3 | All |
| A computer over SSH (§8.12) | On request (ROADMAP §4.7) | All |
| OneDrive, Dropbox | Later | |

### 8.1 Device folders

- Folders in app storage, and on Android any path under All Files Access including SD cards and USB drives, are read and written directly.
- A folder picked on iOS is held as a bookmark. The app resolves it and opens an access window around each operation. For folders owned by another provider, the final move into place goes through the system's file coordinator.
- Android folders that only another app's document provider can reach are later work.
- Which device folders can sync unattended on iOS is §19.6.
- **Ferry's own folder is always a location (after 0.4.0).** At every launch, if the app's `Documents` is not a location it is added as Ferry on My iPhone or Ferry on My iPad, unless the person removed it on purpose. Through 0.4.0 it was a choice on Welcome; skipped, Locations was empty, and the way to "a folder on this device" led through the system's picker to a picked folder over the same storage (§19.6). Removing it says what it is and that no file is touched; the removal is remembered, and Add Location then offers it back in one tap.
- **A location's name says what it is (after 0.6.0).** A location that is only Ferry's own folder has "Ferry" in its name, **Ferry on My iPhone** (or iPad) and **Ferry in iCloud Drive**, and *Only Ferry's folder* under it. A bare **iCloud Drive** or **On My iPhone** is the whole place. Through 0.6.0 Ferry's own folders had the bare names: at launch a location that is Ferry's own folder and still has exactly such a name is renamed (also when the name is the other kind of device's, after a restore), unless another location has the new name. Any other name was chosen, and stays. "On My iPhone › Ferry" is still how the Files app shows the folder, and is what Ferry says when it tells the way there.
- **Use All of iCloud Drive, Use All of On My iPhone.** One tap each, in Add Location, on Welcome (§22.3) and on a card in Browse for an install that finished Welcome before Welcome had them. The card has a close button and does not come back. A tap opens the system's folder picker at the top of the place, where Open takes all of it; the result is a picked folder like any other (§19.6: it syncs while Ferry is open).
  - iCloud Drive's address is worked out from Ferry's own iCloud folder, which is beside it. Nothing public gives the address of the Files app's own storage, so for On My iPhone the picker is pointed at Ferry's folder, one step below. On the simulator it opened at the top itself.
  - Nothing is refused with an error. A folder inside the place is added under its own name, and the row says that it is not all of it; Ferry's own folder adds nothing and the row says to go one step back; a picker that is closed leaves a line saying what to do if Open was dimmed.
  - On the iOS 27.3 simulator (2026-12-28) the top of On My iPhone **can** be chosen. It is `…/Shared/AppGroup/<ID>/File Provider Storage` and holds only what is kept straight in On My iPhone: each app's folder, which the Files app lists there too, is somewhere else and is not in it. The row says "files kept at the top" for that reason. Whether a device allows the choice, and whether the top of iCloud Drive can be chosen, is not known (a ROADMAP §3 row is asked for).
- **A picked folder is named for its app (after 0.6.0), and "Documents" is never the result unless a person typed it.** The picker gives an address and no name. On a device another app's folder is `/private/var/mobile/Containers/Data/Application/<ID>/Documents`. Apple documents the URL's localized name as the name "as displayed to users", but on the owner's device it did not give the app's name, and a developer's report to Apple (FB19995901, August 2025) says the name that comes back is cryptic. No public interface gives another app's name or icon for a folder, so no icon is shown. In order:
  1. Every public answer is asked for, before and after access is opened: the localized name, the promised item's name, the file manager's display name, and the iCloud container's display name. An answer that is empty, a path, an ID, "Documents" (or whatever the system calls Ferry's own `Documents` in this language) or "File Provider Storage" is no answer.
  2. A folder inside an app's folder is ***folder* in *App***. The app is known when the top of its folder is already a location.
  3. When the app is still not known the person is asked, **once**: *What should this folder be called?*, one field already filled in, one button. Filled in is the folder's own name, *App Folder* for the top of an app's folder, and for an app's folder in iCloud Drive a guess from the container's name (`iCloud~md~obsidian`: Obsidian).
  4. A folder that is in no app's folder (made in iCloud Drive or On My iPhone, on a drive) has its own name and nobody is asked. Files of an app with a file provider of its own can be in a `File Provider Storage` as well, and cannot be told from those.
  - After launch, a location still called "Documents" or an ID is put right the same way: by itself if the system names it, otherwise by the one question, never over Welcome, a sheet or the lock.
  - **The diagnostic report says what the system answered**, by kind and never the answer: where the folder is in the system's own words (`Containers > Data > Application > <id> > <documents>`), every part below the top of a place as `<folder>` even when it is called what the system calls something, and for each question *nothing*, *as on disk*, *an ID*, *a path* or *another name (5 letters)*. It does so for each picked location and for the last four folders picked. ⚠ What a device answers is not yet known; one such report settles it.

### 8.2 iCloud Drive

iCloud Drive is a first-class location on iPhone and iPad (D-08). It cannot be offered on Android: Apple provides no iCloud Drive interface outside its own platforms and Windows. The unofficial routes drive the iCloud website's private interface with the Apple account password, and **Ferry does not use them**.

| Item | Rule |
|---|---|
| Ferry's own iCloud folder | A folder named Ferry that appears in iCloud Drive on every device and in the Files app. It needs no setup and no picking, and Ferry can reach it during background runs |
| The rest of iCloud Drive | Picked once in the system picker, which Ferry opens at the top of iCloud Drive. Ferry keeps a bookmark. Whether the top level itself can be held, and whether the bookmark works in background runs: ⚠ V-05 |
| Reading and writing | Through the system's file coordinator, so iCloud's own syncing is never caught mid-change. Every read, write, delete and move the core makes in such a folder is inside one coordinated access, and a read holds its access until its last byte |
| Files not downloaded | Listed with their true size and modified time, taken from iCloud's records without downloading. **Detecting a change never downloads anything.** A file that is not downloaded is never listed as missing, as empty, or as the stand-in the system leaves on disk (`.<name>.icloud`): see the rules below |
| Downloading | Only when a file's content has to be copied or opened. The download shows progress and can be cancelled |
| After uploading | A choice per sync: keep the local copy, or release it once iCloud confirms the upload. Releasing makes a backup into iCloud possible without filling the phone |
| Upload state | iCloud uploads on its own schedule after Ferry writes. Browse shows each file as uploading, uploaded or failed. A run counts as done when the files are written, and says so if iCloud is still uploading |
| iCloud's own conflicts | iCloud can keep conflicting versions of a file, out of sight. When the folder is next listed Ferry brings each one out as a file beside the original, named as a conflict copy is (§6.7) with the name of the device that wrote it, `plan (conflict, Laptop, 2026-12-24 14.32).md`, and marks it resolved, so both are seen and both are synced. Listing them in the Conflicts inbox beside Ferry's own is not built |
| Change notices | While Ferry is in front, from two sources, because neither sees everything: iCloud's metadata query, which covers Ferry's own folder and says how far an upload or a download has got, and a file presenter on each folder picked elsewhere in iCloud Drive, which the query does not cover. The app gathers what it hears for a third of a second, tells the core which items changed, and every folder showing one is listed again. In the background the presenters are taken away, so that no other program waits on a suspended Ferry; on coming back every watched folder is listed again. While a row shows a file on its way up or down, Browse also asks about that one file every two seconds, so progress shows even if no notice comes |
| Storage full | Uploads stall. The location shows iCloud's error |

In Browse, an iCloud file has two extra actions: Download Now, for a file that is not on the device and not already on its way, and Remove Download, offered only for a file that is on the device and that iCloud has as it is now. Download Now asks and returns; the row then says how far it has got. Opening a file that is not downloaded needs neither: the core fetches it.

**The app's side** (ARCHITECTURE §9.3) is built and is ⚠ V-24 throughout: **it has never met an iCloud account.** The simulator has none. What is proven is what can be proven without one. Coordination is proven on plain folders: an access the core holds keeps another process's writer waiting until the core gives it back, the core's own accesses never wait for each other, and an access given up while it waits leaves nothing held. The rules that turn the system's answers into what the core is told are proven as arithmetic: a stand-in on disk is proof the content is elsewhere whatever else is said; a file iCloud has not noticed counts as not uploaded, so Remove Download refuses the only copy; a file whose size or date iCloud has not said is left out and never guessed. The whole path, the real core through the same calls with a folder playing iCloud's part, is proven by unit tests and by an interface test (`-FerryICloud pretend`). What rests on Apple's documentation alone: which resource values a file in iCloud reports, that a coordinated read waits for the download, that eviction and `NSFileVersion` behave as described, that the query and the presenter fire, and that every iCloud folder an app can hold has `Mobile Documents` in its path, which is how the app knows one.

**The rules the core keeps.** A folder in iCloud Drive is a device folder (§8.1) that the system also keeps, and the core treats it as one whenever the app's iCloud service says the folder is its own (ARCHITECTURE §7.2). These are built in the core and tested against a stand-in for the service, in the store, in the engine and through the boundary. The app's side of the service, and whether iCloud itself behaves as the stand-in does, are ⚠ V-24: in particular how a file that is not downloaded appears on disk on current systems, what replacing or renaming one does, and how a held-back version is read and marked resolved.

- **A file that is not downloaded is the file it is** (P1, §7). It is listed under its own name with the size and modified time iCloud gives for its content, by a folder's list, by a look at one path, by a walk and by search. It is never listed as the stand-in on disk, never as an empty file, and never left out. A sync that saw it missing would delete the other side's copy; one that saw it empty would replace the other side's copy with nothing.
- **A stand-in iCloud cannot yet describe fails the listing**, as `Unreachable`, worth trying again. It is not skipped. A run over that folder waits and removes nothing; iCloud usually knows a moment later.
- **Nothing is downloaded to find out what changed.** A file whose size and time are what the last run recorded is not read, so a sync over a folder of files that are not downloaded downloads nothing.
- **Reading downloads first.** A read, a copy, an open or a run that has to carry the file asks for coordinated read access, which is granted when the content is on the device. Without a network that is `Unreachable`: the run waits (§5.5), the file is not skipped as missing. A request to such a folder may go fifteen minutes without progress before it is given up, because a download comes before the first byte.
- **Changes act on the file, downloaded or not.** Deleting one that is not downloaded deletes it from iCloud. Renaming or moving one moves it without bringing it down. Writing over one replaces it without bringing the old content down. "Write only if nothing is there", making a folder, a rename and a copy all refuse a name that a file in iCloud has (`Conflict`, `already_exists`).
- **A file in iCloud is never opened in place.** Opening one fetches it through the core to a working copy, as for a server's file (§9.4), because the path on disk may hold no content and may only be read under coordination.
- **Remove Download is refused while iCloud does not have the file as it is now** (`Conflict`, code `cloud.not-uploaded`): the copy on the device would be the only one.
- **A vault kept in iCloud Drive** is read and written through the same rules, since a vault reads through the location under it: an encrypted file that is not downloaded is downloaded when it is needed, and is never a missing entry.
- **Until the app has handed the core its iCloud service**, such a folder is read as a plain device folder, where a file that is not downloaded looks deleted. The app hands it over at start, before any folder is shown or any sync runs.
- A sync's temporary files (§6.6) are written inside the folder, so iCloud may begin to upload one before it is renamed into place. That costs traffic and no correctness. Writing them outside iCloud and moving the finished file in is later work.

### 8.3 SMB

| Item | Rule |
|---|---|
| Settings | Home address, away address, port (445), share, user name, password, domain. With no share named the connection is to all of the server's shares; with one named, to that share (§8.11) |
| Dialects | SMB 2 and 3. SMB 1 is not supported and will not be added |
| Security | Signing is required when the server offers it. Encryption is used when the server supports it; a connection can instead be set to require it, or to use it only where the server demands it. Sign-in is NTLM; Kerberos is not exposed in version 1.0 |
| Guest access | With no account, or as `Guest`. A guest session cannot be signed or encrypted. A named account that the server answers with a guest session is a failed sign-in, not a guest. Works against Samba; not yet tried against the NAS. ⚠ V-01 |
| Share list | A server's shares are listed after sign-in, without the administrative ones. A connection to all shares shows, of those, the ones the account can open (§8.11) |
| Stable ID | The file's index number plus the volume serial number; none on a server that reports no index number. Replacing a file through a temporary name gives the name a new ID, and a server may give a deleted file's ID to a new file, so an ID alone never proves a rename (§6.4). ⚠ V-17 |
| Names | A name SMB cannot carry is refused with the rule it breaks (§6.5): `\ / : * ? " < > \|`, control characters, and a trailing dot or space. A file that a Mac stored under such a name is listed as the server holds it, with the private-use characters macOS wrote |
| Copies | A copy inside one share is made by the server. Between two shares of one server it is read and written by Ferry (§8.11) |
| Times | Set after each upload |
| Large files | Random-access reads and offset writes, which also serve video seeking |
| Change notices | Used later for on-change runs while connected |
| Finding servers | Bonjour browsing through the platform's own API. Needs only the standard Local Network permission on iOS |
| Background on iOS | An SMB transfer needs Ferry running; it can never be handed to the system (§15.1) |

Ferry reaches SMB with its own client and **never through a share mounted by the Files app**, whose bookmarks and folder picking are unreliable (§19.6).

### 8.4 S3

| Item | Rule |
|---|---|
| Settings | Endpoint, region, bucket, prefix, access key, secret key, and path-style or host-style addressing. Path-style is the default. Custom endpoints cover MinIO, Backblaze B2, Wasabi and Cloudflare R2 |
| Listing | Returns size, ETag and last-modified for every object |
| Change detection | Size plus ETag. **The ETag is treated as an opaque tag and never as a hash**, since multipart uploads produce ETags that are not hashes |
| Modified time | Cannot be set: an object's time is when it was uploaded. Ferry stores the source file's time in the object's user metadata for other tools to read, and does not rely on it. The key is rclone's: `mtime` (the header `X-Amz-Meta-Mtime`), holding seconds since 1970 as a decimal with up to nine places and no trailing zeros (`1580608922.468`). rclone reads what Ferry writes and Ferry reads what rclone writes |
| Conditional writes | "Only if nothing is there" and "only over this version" are used where the service honours them, which the probe finds out by trying. Off until probed |
| Reads | A range with an end costs one extra request, to learn the object's size first |
| Errors | A rejected key or signature is a sign-in failure; a refused object or a bucket that is missing or hidden is a permission failure, never "not found"; throttling and a full bucket are quota, the first retried and the second not |
| Rename | Copy then delete |
| Uploads | Multipart above 8 MiB, in 8 MiB parts, four at a time. The service's limits are 5 MiB minimum per part and 10,000 parts. An upload that fails or is abandoned is aborted, so no parts are left to be charged for |
| Folders | S3 has none. A folder exists while something is below it. Empty folders are not created and their absence means nothing. A folder marker left by another tool (a key ending in `/`) is shown as a folder |
| Checksums | Optional and absent on many compatible services. Not relied on |
| Trash | Costs a copy per file; can be switched off per sync (§6.8) |

### 8.5 Google Drive

| Item | Rule |
|---|---|
| Access | The full `drive` scope, which Google classes as restricted |
| Client ID | Supplied by the user (D-10), one per platform. On iOS an iOS-type client for the bundle ID `com.roadwaffle.ferry`. On Android an Android-type client for the same package name and the SHA-1 of the certificate that signed the running copy, with the custom address scheme enabled in the client's advanced settings. ⚠ V-03. **Google takes one such pair in one project only, worldwide, so for a given release only one person can register it.** How other people's Android phones get Drive is not decided ⚠ V-48 |
| Sign-in | The system browser sheet on each platform, with PKCE and no client secret. The code-on-another-device flow cannot grant this scope |
| Consent screen | Must be published as in production, without verification. Left in testing, sign-in expires every 7 days. Unverified apps show a warning to click through and are limited to 100 users |
| Set Up Google Drive | A wizard, not a field to paste into: see below |
| Fallback | A desktop-type client with an optional secret field, for cases where the above fails. Untested on phones. It is also the only type Google lets sign in from a terminal, which is what `make test-drive` uses |
| Identity | Everything is keyed on Drive's file ID. Paths are resolved through a cached tree |
| Change detection | Size plus the MD5 that Drive holds for every binary file |
| Change feed | One token per account, which does not expire. Ferry filters the feed to the sync's folder. Phase 1 lists folders in full; the feed arrives in phase 3 to make a no-change run nearly free. The storage backend already answers it |
| Modified time | Set on upload |
| Uploads | Resumable above 5 MB, in 8 MiB pieces. An upload session lasts a week. An interrupted upload continues from the last byte Drive confirms. A new file is given a type by its extension so Drive can preview it |
| Deleting | Moves to Drive's trash, which Drive empties after 30 days; the question before deleting says so. Only the owner can trash a file; others' files are reported and left |
| Google Docs, Sheets, Slides | Have no file content. Listed in Browse with a link that opens them in the browser; skipped by sync |
| Actions on a Google document or a shortcut | Only what works without content: Open in Browser, Rename, Delete, Get Info, Favorites. Not Copy, Move (the queue refuses it, within one Drive too), Share, Duplicate or Compress: with others selected these act on the others and say how many were left out |
| Shortcuts | Listed as links; not followed |
| Duplicate names | Drive allows them. Browse shows all; sync takes one and reports the rest. Of files, the newest modified. Of folders, the oldest created, because a folder's modified time moves whenever its contents change and the choice must not move with it. A folder is taken before a file of the same name, and a file before a shortcut or a Google document |
| Limits | Two requests at a time per account. Rate-limit replies are retried with growing delays |
| Later | Shared drives and Shared with Me; a no-setup mode on the `drive.file` scope that sees only files Ferry created |
| Names with a slash | Drive allows `/` in a name; a path cannot hold one. Such an item is shown in Browse, skipped by sync and reported, and never renamed by Ferry. A folder containing only such items is not empty |
| Version | Drive's head revision ID, which changes only when content does. Drive has no "write only if unchanged", so Ferry re-reads before replacing (§6.6) |
| Consent declined in part | Google's consent page lets the user untick Drive. Ferry then treats the sign-in as not done and says why |

The client ID lives in the Keychain or Keystore and never in the repository (§25). `docs/guides/google-client-id.md` walks through creating one.

**Set Up Google Drive (D-10, as built on iOS, 2026-12-27).** Add Location, Google Drive opens a wizard whose whole purpose is that nothing is typed and no page of Google's has to be found.

| Part | What it does |
|---|---|
| Why | Two sentences: Ferry needs a client ID of your own, it takes about three minutes, it is free. The longer reason is one tap away |
| Whose Drive | *Only my own*: Google's Personal mode, two steps, nothing to publish, nothing that expires, and only the account that makes the client can ever sign in. *More than one account*: six steps (project, Drive API, sign-in screen, scope, publish, client). The first is the default ⚠ V-36 |
| Steps | Numbered. Each has **one** button that opens the exact page in the system browser, a line or two saying what to choose there, and a Copy button for anything that would be typed (the bundle ID, the app name, the scope). Coming back to Ferry ticks the step and opens the next; a tick can be taken back. The ticks outlive the app being closed |
| The addresses | One table in the code (`GoogleConsole`), each with the page of Google's documentation it was read from, and the date they were last checked. The guide (`docs/guides/google-client-id.md`) is the only other place they are written |
| Publish | On the longer way the 7-day expiry of a sign-in screen left in Testing is said at that step, in the step, with what to press |
| Handing over the ID | Every honest route, and the ID is recognised inside whatever comes with it: the system's paste button (a bare ID, the reversed "iOS URL scheme", or any text holding one); the property list Google offers (`CLIENT_ID`, or `REVERSED_CLIENT_ID`) through the file picker, through Open in Ferry, or shared to Save to Ferry; a `ferry://google-client?id=…` link (§21.3); and a QR code of that link or of the bare ID, read by Ferry's scanner or by the Camera app. A field to type into remains |
| Shown | With its middle hidden and the project number whole: `123456789012-abcd…wxyz.apps.googleusercontent.com` |
| Test | **Sign In to Google and Test** signs in, adds the Drive as a location and lists its top folder. It ends at **Drive connected**, with how many things were seen, or at what exactly is wrong |
| Faults | Told apart as far as Google tells them apart, each with the step that mends it: an unknown or deleted client; a client of the wrong type or for another bundle ID; Personal mode and another account; an Internal audience; an administrator's policy; a sign-in that has expired; the Drive API not switched on; Drive left unticked. When Google refuses on its own page Ferry is told only that the sheet closed: the wizard then lists what those pages say and what each means (Testing with no test user among them) |

- **Ferry cannot make the client.** Google has no call that creates an ordinary OAuth client, and forbids its sign-in in an app's own web view. The wizard says so.
- **A client ID that arrives from outside changes nothing.** A link, a scanned code, an opened or shared file only open the wizard with the ID shown. It is kept (in the Keychain) and used only when the person presses the button.
- **The ID is never in the database, the log, the diagnostic report or a notification.** Tests and pictures use a made-up one.
- **A shared file that is a client ID is not filed.** Shared to Save to Ferry with no place chosen, the parcel is read, handed to the wizard and removed. With a place chosen it is also saved there, as asked.
- **On Android (built 2026-12-29).** The same steps, words and faults, with these differences. ⚠ V-47
  - The browser comes back to `<package name>:/oauth2redirect`, an address fixed when Ferry is built; the one made from the client ID, as on iOS, cannot be declared for an ID that is only known later.
  - The client is of type Android. The package name and the SHA-1 to paste are read from the running copy's own signature. A copy that is not a release from GitHub is told that its client will not do for one. One more step switches on the custom address scheme. A third choice under Whose Drive, *I have set up Drive on an iPhone or iPad*, leaves two steps: the project does for both.
  - A client ID known to be for an iPhone, or of type Desktop or Web, is not taken, and the wizard says which type is needed. A bare ID does not show its type; Google then refuses it, and the list of what its pages say covers that.
  - "Already in use" is explained at the step that registers the pair, before the page is opened: if it was you, use or delete that client; if it was somebody else, Drive cannot be connected on this phone for now.
  - Any app on the phone can call that address. Only an answer that names the state value of the sign-in under way counts, once; anything else changes nothing and shows nothing.
  - Android may end Ferry while the browser is in front. The sign-in is kept in the Keystore store, one at a time, for ten minutes, and is finished when the answer arrives. It is removed when it ends in any way or the screen is left.
  - There is no QR scanner, which would need the camera permission: the phone's own camera reads the code's link.
  - A Google document or a shortcut opens in the browser at Google's own page for it. Deleting from Drive says it goes to Drive's trash. Neither is said on iOS yet.
- A computer has a page for the QR code and the link, `docs/guides/google-client-link.html`: one file that loads and sends nothing. `make ios-client-link-check` has macOS read its codes back.

### 8.6 WebDAV

| Item | Rule |
|---|---|
| Settings | Address, user name, password, and an optional trusted certificate for home servers. Covers Nextcloud. The address is the folder that becomes the location's root; a password inside the address is refused |
| Sign-in | Basic or Digest, whichever the server asks for; Digest when it offers both. Nothing is sent until the server asks. A bearer token is also accepted. Basic over `http://` sends the password in the clear, and the app warns before saving such a location |
| Listing | Size and last-modified always; ETag when the server sends one |
| Change detection | Size plus ETag, or size plus modified time when there is no ETag |
| Modified time | Set where the server allows it, which the probe finds out: the `X-OC-Mtime` header on upload (ownCloud, Nextcloud, rclone), then a `PROPPATCH` of `lastmodified`. The result is always read back, and a server that says yes and does nothing counts as one that cannot. Where it cannot be set, each side's own time is kept in the snapshot, so this is harmless. Times are whole seconds |
| Uploads | To a temporary name beside the file (`.~tmp-…`), moved into place when complete, so a broken upload never leaves half a file. Temporary files are hidden from listings and removed when an upload fails. Can be switched off for a server whose move is broken |
| Conditional writes | "Only if nothing is there", through a move that refuses to overwrite. "Only over this version" is not offered: servers exist that ignore `If-Match` and overwrite |
| Deleting a folder | Only when it is empty. The protocol's own delete would take everything inside |
| Redirects | Not followed. The error says to use the address the server redirects to |
| Space | Read from the server's quota properties when it has them |
| Rename and copy | The protocol's own move and copy |

### 8.7 Certificates for remote stores

Connections to public services are checked against a root list compiled into the app. A home server with its own certificate is trusted by showing its fingerprint on first connection and pinning it once the user accepts.

### 8.8 Tailscale

Ferry relies on the system Tailscale app and does not embed its own (ROADMAP §6).

- **Detection.** Tailscale is treated as connected when a VPN interface on the device has an address in `100.64.0.0/10` or `fd7a:115c:a1e0::/48`. A host in those ranges, or one ending `.ts.net`, is a tailnet host. The address range alone is not trusted on a mobile connection, because carriers use the same range.
- **Home and away addresses.** A connection can hold two addresses for one server. Ferry tries the local one first and falls back to the tailnet one, and a small mark in Browse shows which is in use.
- **As a condition.** "Only when Tailscale is connected" is available on any sync.
- **When it is off.** An unreachable tailnet host with Tailscale disconnected gives "Tailscale is off" and a button that opens Tailscale, not a timeout.
- **Patience.** Tailnet hosts get longer timeouts (60 seconds without progress, against 30), since relayed connections are slower to start.

**As built (phase 3, core).** The app reports the addresses of the device's VPN interfaces with the rest of the device's state (§15.4), and only those: never the mobile interface's, whose carrier may use the same range. Tailscale is *up* when one of them is in a tailnet range, *off* when the app reported and none is, and *unknown* until it reports; unknown is treated as up, so nothing is refused on a guess.

- A connection whose only address is a tailnet host, with Tailscale off, is **not tried**: opening it fails at once with `store.unreachable.tailscale_off`, a sync through it waits as `tailscale_off:<side>` (§16.3), and an unattended wake does not start it until Tailscale is back, with no delay then.
- A connection with a home address and a tailnet away address is tried at home as always. If it does not answer and Tailscale is off, the sync's standing says `tailscale_off:<side>` in place of `unreachable:<side>`.
- Not built: the mark in Browse for which address is in use. Browsing a home-and-away connection away from home with Tailscale off ends as plain *unreachable*, after the ordinary timeouts.
- Ferry links no Tailscale library; all of this is arithmetic on addresses.

**As built (phase 3, iOS app).** The app reads the device's interfaces itself (`getifaddrs`) and reports the addresses of those that are up and are VPN interfaces by name (`utun`, `ipsec`, `ppp`, `tun`, `tap`), each time the network changes and before every wake. A connection is marked by how it uses the tailnet: *Over Tailscale* when its only address is a tailnet host, *Tailscale when away* when it has an away address that is one, and, for the first kind while Tailscale is off, **Tailscale is off**, in Browse beside the connection and on the connection's screen. Nothing says "off" while the state is unknown. Which of two addresses is in use at this moment is not shown: the core does not report it. A sync that waits as `tailscale_off` (§16.3) shows a button, Open Tailscale, which opens `tailscale://`; if nothing answers, the words under it say to open Tailscale from the Home Screen. Ferry declares no query for that scheme and does not ask whether Tailscale is installed. That the scheme opens Tailscale has not been tried on a device. Only an SMB connection has an away address.

### 8.9 Credentials

Passwords, tokens and keys, a private key for SSH among them, are stored in the iOS Keychain and Android Keystore. The core receives them from the app at the moment of use and never writes them to its database or its logs. An exported configuration includes them only when the user asks (§13).

### 8.10 What is known about a connection

Each connection carries one of four states, and the time it last answered.

| State | Meaning | Shown as |
|---|---|---|
| `unknown` | Never reached: nothing has been asked of it yet, by a test or by use. Not a fault | *Not checked yet*. The app does not leave it there: adding a connection, and opening Settings › Locations, ask each connection in this state whether it answers, once, and the answer is recorded as for a test |
| `ok` | The last request sent through it was answered | *Connected*, with how long ago |
| `unreachable` | The last request could not reach it. Waiting, not failed (§16.3) | *Can't reach it*; **Tailscale is off** when the code is `store.unreachable.tailscale_off` (§8.8) |
| `needs_sign_in` | Its credentials were refused, or the Keychain no longer has them | *Needs sign-in*, with Sign In (§16.4) |

**The state follows real use.** It is not the result of the last press of Test: every request Ferry makes through a connection keeps it. Browsing a folder, reading or writing a file, a sync run's scan and its transfers, the probe when a location is added, and the test itself all count the same.

| What happened | What is recorded |
|---|---|
| The server answered: a call succeeded, or a listing or a read delivered something or ended cleanly | `ok`, and the time |
| A failure of kind `auth` | `needs_sign_in`, with the error's code |
| A failure of kind `unreachable`, after the retries (ARCHITECTURE §6.4) | `unreachable`, with the error's code |
| A connection reached only over Tailscale, with Tailscale off, was asked for (§8.8) | `unreachable`, code `store.unreachable.tailscale_off`. It was not tried |
| Any other failure: a missing path, a refusal on one folder, a conflict, a full store, a cancelled request | Nothing. It says nothing about the connection |
| A test that failed for such a reason | Nothing, if anything was known. Over `unknown`, the code is kept (`store.backend.not-built`) |

- A connection that has been added and never asked anything stays `unknown`. Opening its store asks the server nothing.
- One failure is enough to change the state and one answer is enough to change it back. Nothing is averaged or delayed: the state is what the last request found.
- The time it last answered is kept when the state stops being `ok`, so "last connected yesterday" can be said of a server that is away.
- The database is written when the state or its code changes, and otherwise at most once in five minutes per connection while requests keep succeeding, so the time shown can be up to five minutes behind. A test a person asked for always writes its time.
- Recording never fails or slows the request it describes. If it cannot be written, the request is answered as it would have been.
- `ConnectionStateChanged` (ARCHITECTURE §9.7) is published once for each change of state, whatever caused it, and not when only the time is refreshed.
- Changing a connection's settings does not reset its state: the next request does.

**As built (core).** `ferry-ffi/src/reach.rs`, with `ferry_store::layer::Watch` around every store the registry builds for a remote location. Proven with a simulated server behind a real connection: a browse, a sync run, a refused sign-in and its recovery, a server that does not answer, Tailscale off, each unrelated kind of failure, the count of writes, and one event per change. Not run against a real server: that each backend's own failures arrive as `auth` and `unreachable` where they should is each backend's test (ARCHITECTURE §7), and nothing here adds to it.

### 8.11 SMB: all shares, or one share

A server usually offers several shares. An SMB connection is to **all shares** (the default) or to **one share**, chosen when the connection is added and shown when it is edited. The setting is the share's name: empty means all shares.

| Item | Rule |
|---|---|
| All shares | The top of the connection lists the server's shares as folders, and a path begins with a share: `media/films/a.mkv`. One location, added once, reaches every share |
| One share | The connection is that share: its top is the share's top, and a path has no share in it (`films/a.mkv`). For a person who wants only one, and for a server that does not let the account list its shares. The test of a connection returns the shares the server offers, to choose from |
| What is listed | Disk shares only: never `IPC$`, a printer or a device. Of those, only the ones the signed-in account can open. Servers list shares the account may not use (Samba lists every share to everyone), so each is opened to find out, and one that refuses is left out; it does not fail the list. A share that could not be *asked* (the connection dropped) does fail it: a list with a share missing would read as "that share is gone" |
| Hidden shares | A share the server hides (a name ending in `$`, such as `C$`) is listed when the account can open it, marked hidden: it is seen exactly when hidden files are (§17.4). ⚠ V-38 |
| A share not listed | Can still be used by naming it in a path. It answers what the server answers: not found for a share that does not exist, a permission error for one that refuses the account |
| A refused share is remembered | For one minute a share that refused is not opened again by a look at the list, so a server that records refused attempts is not knocked on at every refresh. Naming it in a path always asks |
| A server that will not list | The top answers a permission error, code `store.permission.shares_not_listed`: "The server does not list its shares for this account. Name one share in the connection." Paths that name a share still work. ⚠ V-40 |
| The top holds shares only | Nothing is made, renamed or deleted there, and no file is put there: `store.unsupported.share_level`, "Only shares are here. Open a share first." The store's own words are particular to what was tried ("A share cannot be made here; make folders inside a share."). In a listing a share carries a flag (`is_share`), so an app draws it as a share and offers none of those actions |
| One connection | All the shares of a server are used over one TCP connection and one sign-in. A share is opened (a *tree connect*) the first time it is used and kept. After a drop the next request signs in again and each share is opened again when next used. A share the server closes or removes ends that share only: the next request for it asks again, and the other shares carry on. ⚠ V-39 |
| Share names | Compared without regard to case, as servers compare them: `Media` and `media` are one share. A path comes back spelled as it was asked |
| Between two shares | A rename cannot be one step, and the server's own copy reaches only inside a share. A copy is read from one share and written to the other, refusing a name that is taken, and keeps the file's modified time. A move is that copy and then a delete: nothing at the source is deleted until all of it has been copied, a failure half-way takes away what it had copied and leaves the source whole, and a source file that changed after it was copied is left where it is. Inside one share both are the server's, as in §8.3 |
| Free space | Belongs to a share. The top of all shares has none to report; a folder inside a share reports its share's |
| A sync's folder | Is always inside a share. It is opened as that share alone, exactly as a connection to the one share opens it: the same file IDs (§8.3), renames followed (§6.4), free space, and its own probe when the folder is chosen (ARCHITECTURE §6.3), because shares of one server differ (one read-only, one telling names apart by case). The top of all shares is refused as a sync's folder, code `sync.side.all-shares`: "A sync needs a folder inside a share. Open a share and choose a folder there." |
| Changing all shares to one, or back, or to another share | Changes what every path on the connection means, so a sync could find its folder empty or find another folder of the same name. It is refused while a sync or a vault uses a location on the connection, code `connection.smb.share.in-use`: "Syncs use this connection, and changing its shares would change where they point. Add a new connection for the other shares, or remove the syncs first." With nothing using it the change is made, and the connection's locations show what their paths now mean. Nothing is re-rooted silently |
| The connection's state (§8.10) | A share that refuses the account is a permission error and says nothing about the connection: the sign-in stands and the other shares are in use. This includes a guest refused by a share on a connection to all shares. On a connection to one share a guest refused by that share is still `auth`, so the app asks for an account |
| Testing a connection | To all shares: signs in, lists the shares the account can open and says how many ("Connected to nas.local: 4 shares."). No share has to be chosen first |
| Other servers | A WebDAV address and an S3 bucket are each one place; a connection to those is unchanged |

**As built (core).** `ferry_store::backend::smb::SmbServer` (ARCHITECTURE §7.3) and `ferry-ffi` (`backends.rs`, `registry.rs`). Proven against Samba in the test containers on 2026-12-28, at the store and through the boundary: the top lists four shares to the account and one of the four to a guest; a share whose `valid users` excludes the account is left out and answers a permission error when named (the test stores' `ferry-locked`); two shares used at once over one connection, each opened once, both opened again after a disconnect; a 3 MiB file copied and moved between two shares, and a folder tree moved; a share's folder on the server's connection passing the conformance suite; and a two-way sync on a folder of a share, where a rename made at the top of the server was carried out as one rename on the other side. The rules that need no server (what is left out, the top holding shares only, a move that fails half-way) are proven against simulated shares.

**As built (iOS app).** The SMB form has a picker *Shares* under Test Connection: **All Shares**, which a new connection starts with, and **One Share**, which shows the share's name and, after a test, the shares the server offered. A saved connection that names a share opens as One Share. A server that does not list its shares says so in the test's result, with a button **Choose One Share**; the same button is beside the error when such a location is opened. While a sync or a vault uses a location on the connection (a sync's own hidden folder counts) the picker is disabled and says why.

| Where | What an all-shares top does |
|---|---|
| Browse | A share has its own symbol and is opened like a folder. New Folder, New File, Add, Paste and Sync are absent there; Rename, Move, Compress and Delete are not offered for a share; a drop is refused in words; the line under the list says to open a share. A share can be copied, and marked as a favorite. Info shows the share's used and available space, not a sum of its files |
| Copy and move, and a sync's folder | Shares are rows to open. Choosing is disabled at the top, with "Open a share to choose a folder.", and there is no New Folder. In the new sync form a tap on such a location opens it, where a tap on another uses all of it |
| Free space | Shown inside a share, for that share; the top shows none |
| The share sheet and the one-tap sync's destination | The top is not offered, since nothing can be put there |

### 8.12 A computer over SSH

Any computer that lets a person in over SSH is a connection: its files and a terminal. The apps call it **Computer over SSH**.

| Item | Rule |
|---|---|
| The computer's key | Before anything about the person is sent, the computer proves which one it is. Its key is shown as the fingerprint `ssh` shows, and accepted once. With no accepted key every use is refused, `store.ssh.host-key.unknown`; with another key than the accepted one, `store.ssh.host-key.changed`. Neither is tried again by itself, and a changed key at the home address does not lead to the away address. What the computer may learn first is that somebody speaks SSH: no user name, no password, no path |
| Several keys on one computer | The accepted key's type is asked for first, so that a computer that gains a key of another type is not "changed". Certificates of computers are not asked for |
| Signing in with a password | The password also answers a computer that asks in its own words, when it asks one hidden question. A second question is not answered: `store.ssh.sign-in.more` |
| Signing in with a key | Ferry makes Ed25519 keys, and reads Ed25519, ECDSA and RSA keys in the forms of OpenSSH, PKCS#8 and PEM. A passphrase is asked for once, when the key is read; the key is then kept without it, as a password is (§8.9). Not read: an old PEM key that has a passphrase, unless it is RSA locked with AES-128-CBC, and an ECDSA key in PKCS#8 that spells its curve out in numbers, as the `ssh-keygen` of macOS writes it. `ssh-keygen -p -f <key>` turns both into the form of OpenSSH |
| A way the computer does not take | The computer is asked what it takes before anything secret is sent: a password is not sent to one that takes keys only (`store.ssh.sign-in.method`) |
| A refused sign-in | **Tried once.** Servers ban an address that tries too often. The refusal is remembered until the connection is changed, a person tests it, or the app starts again. A computer that says goodbye in place of an answer has refused. A line that merely breaks while the answer is awaited is `unreachable`, and the second time in a row counts as a refusal |
| One connection | Everything on one computer, every location and every terminal, uses one connection and one sign-in. It is made when first needed and made again after it was lost |
| Two addresses | Home and away, as for SMB (§8.8). Only an address that does not answer leads to the other |
| Where paths begin | The home folder, `/`, or a folder of the person's choice. Changing it changes what every path means, so it is refused while a sync or a vault uses the connection, `connection.ssh.folder.in-use`, for the reason §8.11 gives |
| The way to the files | The first that works, found by itself and then kept with the connection (next row): (1) the SFTP server the computer offers; (2) its `sftp-server` program, started by Ferry where it is installed and not offered, or where start-up files print over the offered one; (3) the computer's own commands. Nothing is installed or changed there. Which one it is stands in the connection's details and in its test: `sftp`, `sftp-program`, `commands`. Everything below holds for all three, except where it says otherwise |
| Another way may be another place | Many a NAS shows its SFTP users a root of their own: `/photo` there is `/volume1/photo` for a command, and a path that exists in both may be two folders. So the way that was found is written into the connection's settings before anything is done over it, and every later connection, process and background run begins with it. `sftp-program` and `commands` may take each other's place by themselves: both are run by the account's shell, in the same folder of the same disk. **Between SFTP and those two nothing changes in silence, in either direction.** SFTP that is offered and does not start is `store.ssh.files-failed`, unreachable and tried again. When the known way is refused, or gone, and another works, it is `store.ssh.files-another-way`: nothing is read, written or deleted until the known way is back or a person accepts the other. Ferry does not try to prove that both are the same place: once the known way is gone there is nothing left to compare with. Accepting leads the connection elsewhere (§6.19): every sync on it begins with a first run that shows its plan, and copies, moves and deletions that had not finished are ended. A connection from before the way was kept takes the first that works, unless a sync remembers files there: until 0.13.0 that was over SFTP, so SFTP is its way. A way that a later Ferry wrote and this one does not know, read from a backup, counts in the same manner: where a sync remembers files it is asked about, and otherwise it is as if none was known. On iPhone and iPad **Use the Other Way** stands wherever the error is met, with what it means above it: in the folder, also under what is shown from last time, on the screen of a sync, in the connection's details, and in the alert of anything else that failed for it. From a sync's screen the sync then runs at once, and its first run asks |
| Moving to another folder | `mv` copies from disk to disk without saying so, and a cut line would leave half of it under its real name. Both folders are therefore asked for their disk first: its number (`stat`), and its device and mount (`df`). They have to agree in all that is known; where neither program answers it counts as another disk. Then the caller copies, as between any two disks. GNU's newer `mv` is also told never to copy |
| No way | `store.ssh.no-files`, only when none of the three works: no `sftp-server`, and no shell or one without `find`, `mv`, `rm`, `mkdir`, `rmdir`, `cat`, `dd`, `chmod`, and `stat` or `ls`. A computer that answers every command with something of its own, such as a menu, is one of them, and is known by its silence after ten seconds. Asked again after 30 seconds, so a connection added for its terminal finds its files when there are some |
| The computer's own commands | The account's shell only starts `/bin/sh`, which reads what it is to do from its input; no other shell ever sees a path. **Nothing is believed before its end was seen:** a request is one compound command, so that half of one does nothing, and an answer counts only with its command's status and an end mark made up by chance for the connection. A listing that stops early is an error and never a shorter listing |
| Writing with commands | Small files inside the command, others through `scp`, or `cat` where there is no `scp`; always to a new temporary file. Then it is put on the disk, its size and its checksum (`cksum`, or `sha256sum`) are compared with what was sent, and it gets its name: a new file by a hard link, which the disk refuses when the name is taken, and a replacement by `mv` inside one folder, which is one step. Where the disk has no hard links, a new file's name is looked at and then given by `mv -n`; between the two lies a moment |
| Reading with commands | `cat`, or `dd` for a part of a file. Not `scp`: it would start a program and a sign-in shell for each file, and promises no more |
| What commands cannot tell | Where neither `stat` nor an `ls` with seconds exists, the store says it has no modified times, and a sync compares sizes (§6.20). Without `touch` times cannot be set, without `cksum` and `sha256sum` only the size is checked, without `df` there is no free space. A disk whose `dd` cannot flush has the file when the system writes it |
| Links | Shown, not followed (§6.3). Every folder on the way to a path is looked at first, so a path cannot leave its location by a link. The place where a location begins may itself be a link, since a person named it. Between the look and the use another program on the computer could put a link there; SFTP has no way to close that gap |
| Writing | To a temporary file beside the real one, `.~tmp-…`, put on the disk where the server can, its size checked, then moved into place. A lost connection leaves the old file whole. A temporary file that could not be removed is removed when the connection is back |
| Replacing a file | In one step where the server has `posix-rename` (OpenSSH has). Elsewhere the store says its writes are not atomic, and the old file is moved aside before the new one comes and removed after: never deleted first |
| An answer that did not come | Is a failure, `unreachable`, whatever may have happened on the other side. It is never called done |
| Permissions | A replaced file keeps its permissions, and nobody who may not read it then can read the new content before: its temporary file, and that of a copy, is never open to more people than the file will be. Its owner becomes the signed-in account, and special bits (setuid) are not carried over |
| Times | Whole seconds, from 1970 to 2106 |
| Why a command failed | Is read from the system's own text at the end of its message, in English, which every command is told to speak: full, read-only, not allowed, taken, too long, another disk. A message that is not known is said to be unknown. What the computer printed is never shown |
| "Failure" | Is all SFTP says for a full disk, a name that is taken, a folder that is not empty, and more. Ferry then asks: what is there, how much room is left, whether the disk can be written. What it cannot find out it says it does not know |
| Another disk of the same computer | A move there is a copy and then a delete (§9.2), and a sync's trash and renames reach over in the same way (§6.8). The mounted folder itself stays where it is |
| Dropbear | Works as OpenSSH does, with OpenSSH's `sftp-server` beside it or without: a router with nothing but Dropbear and BusyBox gives its files through its commands |
| Copying | By the computer itself where it can (`copy-data`, OpenSSH 9 and later; `cp`, compared afterwards, with commands), without the file crossing the line |
| Names | Any name of up to 255 bytes that is UTF-8. Another is left out of listings; a folder that holds one cannot be deleted, because it is not empty |
| Terminal | The account's own shell, started in the folder it was opened from. A path becomes part of a command in one place in the code, proven against real shells. A folder that is gone leaves the shell in the home folder, with the shell's own message. The account's start-up files run after that and have the last word: `/etc/csh.login` of Alpine ends in `cd`, so `tcsh` there always starts at home |
| A terminal nobody reads | Makes the computer wait. Memory does not grow. Closing a terminal hangs up, as closing its window does |
| What carries a terminal | **The first that works, with no question: mosh, tmux over SSH, SSH alone.** One setting for each connection: Automatic (the default), mosh, tmux, or a plain shell. A chosen way is where the trying begins, and what follows it in that order is still the way out. A connection of 0.13.0 keeps what its switch for mosh said: on is mosh, off is tmux, which is the way without mosh. A value that this version does not know, as in a backup of a later one, is Automatic. Why a way does not carry it is a code with words (`terminal.mosh.…`, `terminal.tmux.…`), and never an error |
| mosh | Lives through sleep and a change of network. Ferry starts `mosh-server` over SSH, in the folder asked for, and talks to it from then on over UDP, at the address SSH reached. The client is Ferry's own (`docs/handoff/ssh-mosh.md`). What runs in it is a plain shell, no tmux |
| mosh does not work | The next way carries the same terminal. The reasons: no `mosh-server` there, no UTF-8 locale, it did not start, or nothing came back over UDP within three seconds (five where mosh was chosen). That UDP brought no answer is remembered for the address for an hour, or until the network changes, so that not every terminal waits for it. What was typed meanwhile is kept and runs once |
| mosh and silence | After six seconds without a word the terminal says since when it waits. What is typed is kept and sent later. `mosh-server` ends by itself a week after the last word, so that an app the system ended leaves no shell there for ever, and a minute after its start if no client comes |
| mosh, what is different | No history to scroll back in: the computer sends screens. The shell's status is not known at the end. The key is used for one session, is never kept, and no session goes on after the app was ended |
| tmux: which session | **Open Terminal** goes on with the session last used that nobody has open, Ferry's or the person's own; is there none, a new one. "Last used" is when somebody last typed in it or opened it, by the computer's clock: what was left on another device a minute ago comes before what was left here yesterday, and a program that prints all day does not come first. **Open Terminal Here** goes back only to a session Ferry made for that very folder; a person's own may be anywhere by now. **New Terminal** makes one. A terminal that had a session goes back to that one, whoever has it open. Two terminals are two sessions, also when they are opened at once. A session that is gone is replaced by a new one, `terminal.tmux.was-gone` |
| tmux: names | `ferry`, or `ferry-photos` for a folder, and `-2` when that is taken; letters and digits only. For which folder Ferry made one stands in an option of that session, `@ferry_folder`, by name and not in the clear |
| tmux: what Ferry changes | Nothing of the person's: no file, no option of the server, none of a session Ferry did not make. On a session of its own it sets `@ferry_folder`, and `destroy-unattached off`, without which a person's own setting would end it when the line is lost |
| tmux: one session in two places | Nobody is thrown out. From tmux 3.2 on, a session that is open elsewhere keeps the size it has there, and Ferry shows the part around the cursor, until the person chooses **Fit to This Screen**. Older ones cannot do that: to 3.0 the smaller screen decides, from 3.1 the one last typed in; when Ferry leaves, the size comes back |
| tmux: the line is lost | The terminal is `Reconnecting`, and the program goes on. Ferry tries at once and after 1, 3, 7, 15 and 30 seconds; then it waits for a reason: the app in front, another network, or the person. Coming back to the app asks the computer with four seconds of patience, so a dead line is not waited for. A busy line is not a dead one: while anything comes in, or an upload gets room again, the answer is waited for and nothing is broken off. A refused sign-in, another fingerprint and everything else that trying again does not mend end it at once, with the error |
| tmux: what was typed while the line was down | Is sent once it is back when everything before is known to have arrived. Otherwise it is dropped and `terminal.typed-lost` says so: behind half a command that did or did not arrive, it could run something nobody wrote. Nothing is ever sent twice |
| tmux: a terminal left behind | When the line dies out of reach, the computer does not hear of it, and tmux counts that terminal for a long time. Ferry notes each terminal it has by process, terminal and time, on this device only, and takes its own dead ones away when it comes again, also after the app was ended. Where the dead one stands is where the person was, even if they changed the session in tmux itself |
| tmux: scrolling back | With tmux's copy mode, over a second channel, so it works with any settings. What is typed next goes to the end first. In a program that fills the screen the lines become arrow keys; one that asks for the mouse gets the wheel. Before tmux 2.4 it moves by whole pages |
| tmux does not carry it | No tmux; no UTF-8 locale; a server of another version, as after an update while sessions run, which a `tmux attach` by hand may still reach; or it does not start. tmux is looked for where the login shell finds it, then in `/usr/local/bin`, `/opt/homebrew/bin` and the like. Where a start-up file starts tmux for every shell, the terminal is a plain one, and that tmux is in it: never one inside another |
| tmux, leaving and ending | Closing a terminal leaves the session running. Ending it is a call of its own. When tmux ends the terminal itself, `left_running` tells a session that was left from one that has ended |
| The clipboard | A program on the computer can ask to put a text on the clipboard. Over mosh the wish reaches the app apart from what is shown; over SSH and tmux it is among the bytes. Neither is done without the app deciding it |
| What is typed or shown | Is never logged, kept, or put in an error |
| Secrets in memory | The password and the private key are wiped when Ferry lets go of them, and the keys the SSH library holds wipe themselves. Not wiped: the copy of the password the library makes to send it, and the copies made when a secret crosses between the app and the core |
| File IDs, a feed of changes | SFTP has neither: a rename on the computer is found by comparing (§6.4) |

---

## 9. File operations

Everything the user does by hand in Browse runs through one queue in the core.

### 9.1 Operations

| Operation | Rule |
|---|---|
| Copy, move | Inside one store, uses the store's own copy or rename. Across stores, streams through the phone in 1 MB pieces, so memory use does not grow with file size |
| Rename, new folder, new file | Immediate. A name that is taken is refused, never replaced. Changing only the case of a name is a rename |
| Duplicate | A copy beside the original under a numbered name (`notes 2.md`). It runs in the queue like any copy, because a folder can be large |
| Import | Files and folders from outside every location (picked in the system's picker, dropped on the app, sent from another app) are copied into a folder. It is one job in the queue like any copy, with the same progress, pause, cancel and name-clash question; a folder comes with everything in it. The sources are never changed or removed. Into a vault the content is encrypted on the way and the names of what is being imported are held in memory only, so such a job does not outlive the app closing |
| Delete | Permanent after a confirmation that states the count, and for a folder how many files it holds and how much (*12 files, 34 MB.*). A server that is slow to answer does not hold the question back: the numbers come into it when they are known. On Drive, the store's trash is used. Sync deletions are different and always go to the sync's trash |
| Compress | Creates a zip beside the selection |
| Extract | Extracts a zip into a new folder beside it |
| Open a zip | A zip opens as a read-only folder. Only the index at the end of the file is read, in 256 KB ranges, so nothing is downloaded whole or extracted to look inside; this works on any store that can read a range of a file. Shown in the apps for device zips first; remote zips in the apps, and zips with passwords, are later work |
| Verify | Compares two folders by content and reports differences. Changes nothing |

### 9.2 The queue

- Each job shows in a Transfers sheet with progress, pause and cancel.
- Two jobs run at once; the rest wait.
- A name clash asks once: replace, keep both, or skip, with an option to apply the answer to the rest of the job.
- A job interrupted by the app closing shows as interrupted and can be resumed. Files already copied in full are skipped by comparing size and modified time.
- A move across stores deletes each source file only after its copy is verified. So does a move to another disk of the same store, which begins as a rename and learns from the store that it cannot be one.

### 9.3 Opening and editing remote files

1. Opening a remote file downloads it to a working folder in app storage that the system does not purge.
2. The viewer or editor works on that copy.
3. Saving uploads it with a precondition on the version that was downloaded.
4. If the remote file changed in the meantime, the save is refused and Ferry offers: save as a conflict copy, overwrite, or discard.
5. Working copies with no unsaved changes are removed after 7 days.

**Where a working copy is.** With the app's own data, where the system clears nothing and no other app can look, and left out of the device's backup. Until 0.13.0 it was in the caches, which iOS and Android may clear when space is low, unsaved changes and all; those copies move at the first start, each whole and in one step, the changed ones first. Two things stay in the caches: a working copy of a vault's file, which is decrypted and goes when the vault locks (§10.5), and a file unpacked from an archive to look at.

**A file edited in memory is saved from memory.** A text of any size that the editor holds is handed to the core a piece at a time (8 MB at most, two waiting at once) and the pieces go straight into the store's own write, with the same precondition and the same three offers as step 4. Nothing is written to the device on the way. This is the only way an edited file inside a vault is saved: a working copy of it on disk would be the decrypted file, sitting in app storage for as long as the upload takes. Until the save is complete the file in the store is the old one, whole; a save that is given up, or cut off, or ends short of the length it promised, leaves it so. Whether the file changed underneath is known before the first piece is sent, so a long text is not uploaded only to be refused.

### 9.4 Search

Search looks for names under the current folder. It walks the store and streams matches as they are found; folders already in the listing cache answer first. Searching file contents, and a persistent index, are later work.

### 9.5 Playing media from remote stores

The system video and audio players need an address they can seek within. The core runs a small web server on the loopback address only, protected by a random token for each session, that serves any location with range requests. The player is given that address. This lets video on SMB, S3 or inside a vault play without downloading the whole file. It is the same serving code as the web shares (§12), and it is needed from phase 2.

- **The address** is `http://127.0.0.1:<port>/_ferry/play/<token>/<name>`. The system picks the port. The token is 256 random bits and stands for one registration, which holds one store and one path. Nothing in the address is used to build a path, so no address reaches any other file. The name is the file's own, there because players read a file's type from it; it is compared with the registered one and otherwise ignored.
- **The address is a secret.** Any program on the device can connect to the loopback address, so knowing the address is the whole check. The app hands it to the player and nowhere else: it is never logged, shown or copied.
- **Lifetime.** The app registers a file when the player opens and releases it when the player closes. A registration also ends by itself after 15 minutes without a request or a renewal, and 12 hours after it was made whatever happens. Playback counts as use; a paused player makes no requests, so the app renews while the player is on screen. When a vault locks, a location is removed or the app lock engages, the registrations concerned end at once, responses in progress are cut off, and nothing of the file stays in memory.
- **The listener** opens when the first file is registered and closes 30 seconds after the last registration ends. It listens on 127.0.0.1 only. On iOS a listening socket may not survive the app being suspended (§12.7); when the app returns to the screen the core checks the listener and reopens it on the same port, so the addresses still work. Not yet tried on a device.
- **Answers.** `GET` and `HEAD` with single ranges, a validator and conditional requests, as §12.3 describes for shares. A range with no byte of the file in it gets 416. Several ranges in one request get the whole file, which the standard allows.
- **Refusals.** A forged, expired or revoked token and a wrong name all get the same 404, so the answer does not say which. A request whose `Host` is not `127.0.0.1:<port>` or `localhost:<port>` is refused, which stops a web page in a browser on the device from reaching the server through a name of its own (DNS rebinding). Any method but `GET` and `HEAD` is refused. There are no listings.
- **Nothing is kept.** Every response says `no-store`, so a player does not write a vault's film to its disk cache. The core keeps up to 8 MB of recently read blocks in memory, which is what makes opening and seeking quick on a slow store, and drops a file's blocks when its registration ends.
- **Failures.** A store that fails before the first byte gives an error status. One that fails part-way is asked again from the byte reached, twice; after that the connection is closed short, so a player sees an incomplete file and never a wrong one.
- **Limits.** One address is one file: a playlist whose parts are separate files (HLS, DASH) does not play this way. A file whose size the store does not report plays but cannot be seeked. A store that cannot read a range is read from the start on every seek.

### 9.6 Thumbnails

| Source | Method | Phase |
|---|---|---|
| Device files | The system thumbnail service, called by the app | 2 |
| Drive files | Drive's own thumbnails: the picture Drive drew of the file (`thumbnailLink`), asked for when a thumbnail is wanted and never while listing, at the size wanted, at most 1 MiB. The app's thumbnail maker is not called for it. Built against the fake Drive; that the link takes a size as its last part (`=s256`) is taken from Drive's documentation and ⚠ V-03 until it has met Google. A file Drive has no picture of goes on to the rows below | 2 |
| Remote JPEG | For the small size, the core reads the first 128 KB of the file and takes the preview a camera stored inside it (EXIF), carrying the picture's orientation over to it. Built, and proven against made-up files; ⚠ V-16 is still open for real cameras' files and for HEIC, whose preview is found differently and is not read yet | 2 |
| Other remote pictures of at most 4 MB | Fetched whole, once, and handed to the app to reduce: JPEG, PNG, GIF, WebP, HEIC, BMP, TIFF | 2 |
| Larger remote pictures with no preview inside, or asked for at the large size | A type icon. Fetching up to 20 MB on Wi-Fi is later work | 6 |
| Remote video and documents | A type icon | |

Thumbnails are cached on disk, keyed by location, path, size and version or modified time, in two sizes: 256 and 1,024 pixels. The cache is capped at 500 MB by default and drops the least recently used first. Requests are cancelled as rows scroll off screen. Thumbnails of vault files are kept in memory only.

**What "Remote thumbnails" does.** The setting (§18) decides whether anything is fetched for a thumbnail over the network: the store's own picture, the preview inside a photograph, and a small picture taken whole. It covers files on a server and in a vault that is kept on a server or in iCloud Drive. *On Wi-Fi only*, the default, means a network known to be Wi-Fi or a cable; on mobile data, on a network the system does not name, and before the app has reported one, nothing is fetched. *Always* fetches on any network. *Never* fetches on none, Wi-Fi included. A Wi-Fi network that is another phone's hotspot counts as Wi-Fi, because the app reports it as that.

- A thumbnail already in the cache is always shown, and the pictures of files on the device are always made. A file a person opens is fetched whatever the setting says.
- A thumbnail that may not be fetched is not a failure and not "this file has none". The request waits, the row shows the type icon, and when Wi-Fi is back or the setting changes the picture is fetched for the rows still on screen, without the folder being opened again. A waiting request takes no place from the ones that can be made.
- A fetch that is running when the network changes to mobile data, or when *Never* is chosen, is stopped, and starts again from the beginning when it is allowed.

**A store's own picture is never used for a file inside a vault.** What a store drew of an encrypted file is a picture of noise, and a picture it had of the plain file would be the plain file outside the vault. Whatever a vault is kept on, its thumbnails are made from content the vault decrypted, while it is unlocked; locked, every thumbnail call answers `Locked`. Drive's token is sent with a thumbnail request only to Google's own hosts, whatever the link says.

**Which rows ask.** A row asks for a thumbnail when its file is of a kind the app can draw (a picture, a film, a PDF, an office document). Where the location's store makes pictures of its own files, every file asks, whatever its kind: that is how a document on Drive gets its picture, and it costs no download. A folder never asks; nor does a damaged file (§10.4), which is never read; nor does a file in iCloud Drive that is not on the device, because making its picture would bring the whole file down for a row someone scrolled past. It gets its picture once it is downloaded.

**How sharp, on iPhone and iPad.** A picture fills a square, so its shorter side counts: of a phone's screenshot the 256 pixel thumbnail has 118 dots across, where a medium icon on an iPhone shows 312. In medium and large icons of a file on the device or in iCloud Drive, a picture with more than a tenth too few is therefore drawn from the 1,024 pixel one, once its cell has been on screen for a moment; while the folder is scrolled quickly the small one is enough, and it is there first. It is cut down to what the square shows before it is kept in memory. A file on a server or in a vault gets no larger one in medium icons, because that could cost a transfer. When there is no large one, the small one is shown.

**On Android** the app draws pictures, films and PDFs with the system's own decoders; there is none for an office document, which shows its type icon unless its store draws it. Of a file on the device the 1,024 pixel thumbnail is asked for from medium icons on. When there is no large one, as for a large photo on a server, the small one is shown.

**A thumbnail never costs more than a bounded fetch.** For a file that is not on the device the core fetches at most 128 KB of a JPEG's head, or a whole picture of at most 4 MB, and nothing at all for any other file; what it fetched is handed to the app, which draws the thumbnail from it, and is discarded when the app answers. For a plain remote location it is handed over as a temporary file in the caches. For a file inside a vault it is handed over in memory and never written anywhere, and the thumbnail made from it is kept in memory only. A store that cannot be reached fails the request, which is not remembered: the row asks again when it is next on screen.

The core decides when a thumbnail is made and keeps what was made; it does not make pictures in phase 2. Three are made at once. The highest priority goes first and, among equals, the request made last, because the rows asked for last are the ones on screen. A request nobody waits for any more leaves the queue, or is stopped if it had started. One thumbnail is kept for each file and size: a new version's replaces the old one's. A failure, and "this file has no thumbnail", are not cached. Vault thumbnails are held in at most 32 MB of memory and dropped when the vault locks. The time a thumbnail was last used is recorded to the hour.

### 9.7 The queue's rules, exactly

What §9.1 to §9.4 leave open, as built in `ferry-ops`.

**Jobs**

- A job is planned before it works: the selection is walked and counted, so progress has a total from the first byte.
- Up to four files of a job transfer at once (two on mobile data), and the cap is counted for each connection across all jobs, so two jobs on one server share it. Both numbers are settings (§18), from 1 to 8 and from 1 to 4; anything else that is stored counts as the nearest of those. A job that is running follows a change of the network or of the setting from its next file on: with more, more files start at once; with fewer, the files in flight are finished first and no new one starts until there is room. This is the number of files in a job; how many jobs run is fixed at two (§9.2), and a sync has its own numbers (§5.5).
- **On mobile data a large job asks first.** A copy, a move or an import that would send and receive more than the setting "Ask before large transfers on mobile data" (§18, 100 MB) asks once it has counted its files and before any of them moves: how much, that it is mobile data, Continue or Cancel. The size is what crosses the network: nothing for a copy inside the device or one a server makes itself, once for an upload or a download, twice from one server to another. A folder in iCloud Drive counts as on the device, because what iCloud moves is the system's to manage. **When a server does not say how large a file is, the job asks whatever the rest comes to**, and says "at least". The answer holds for that job until the app is closed; after that a resumed job asks again, and says "at most", since files it copied in full are skipped. While it waits, the question goes away by itself and the job goes on when Wi-Fi is back or the setting no longer asks for it. A job that is already carrying files when the network becomes mobile data is not stopped. Not asked about: opening a file, saving an edited one, comparing, compressing and extracting, and syncs, which have their own rules (§5.4, §6.14). A network the app has not reported, and a Wi-Fi network that is a phone's hotspot, are not taken for mobile data.
- A job ends as *done* only if every item was handled. An item that fails (unreadable, refused, in the way) is reported and the job carries on with the rest; it then ends as *failed*, carrying the first failure, and can be resumed to try the failures again. A failure that says the store itself is unusable (sign-in, unreachable, full, locked) stops the job at once.
- Pause stops a job after the pieces in flight; cancel does the same and the job cannot be resumed. Neither leaves a partial file under a real name.
- **Resume runs the job again from the top** and skips what is already done: a file at the destination with the source's size and modified time is taken as copied. Where the store cannot keep a modified time (S3), the size must match and the destination's own time must fall within the job's lifetime, less five minutes of slack; this is the one place the queue compares two clocks. There is no journal of single files. **A move does not delete on that guess alone**: two files of one length made in the same second pass it, whatever they hold. Before a resumed move deletes a source file because its copy "is already there", the two are compared, by their content hashes where both stores report one and otherwise by reading both. If they differ, the file there is not the copy and the name-clash rule applies; where there is no name left to try, the item fails and the original is kept.
- The report of a job (what failed and why, what a verify found different) is kept in memory for the last 50 jobs and is gone after a restart. The job's row, its counts and its first error are in the database.

**Names that are taken**

- A folder meeting a folder merges; clashes are then settled file by file.
- A file meeting a file follows the job's rule: ask, replace, keep both, skip.
- A file is never replaced by a folder, nor a folder by a file. Under *replace* such a pair is refused and reported; under *skip* it is skipped; under *keep both* the newcomer takes a numbered name. This holds at every depth of the tree.
- *Keep both* numbers from 2: `notes 2.md`, `notes 3.md`; a folder is numbered whole (`Photos 2`).
- A move onto itself does nothing. A copy onto itself is a duplicate.

**Writing safely**

- Where a store would show a half-written file, the bytes go to `.<name>.~tmp-<id>` beside the target and are renamed into place (§6.6). Where the store can check, the write carries a precondition: nothing there, or the version that was seen.
- Replacing on such a store moves the old file to `.<name>.~old-<id>`, renames the new one in, and only then deletes the old. At no moment is there neither.
- A call that fails may have done its work (a lost reply). After a failed step of a replace the store is asked what is there before anything is undone.
- If the connection dies in the middle, the old file can be left under its hidden name. A resumed job puts it back before it carries on; and whenever a folder is listed while no job is at work, a `.~old-` file whose own name is free gets its name back, and one whose name is taken (the replace had finished) is removed. Both hidden names are never listed and never found by search.
- A resumed replace that finds the `.~old-` file of its own earlier attempt still there, with the target in place, removes it and replaces again: the earlier replace had finished and only its last step, removing the old file, was lost with the connection.
- **Nothing is left under a hidden name once a job has ended.** A hidden file a job could not remove when it meant to is remembered and removed when the job ends. A resumed job, in each destination folder it enters, first settles the hidden names that carry its own job number: a temporary file is removed, an old file is put back or removed as above. That costs one listing per folder, and only a resumed job pays it. A job's temporary file that no job will ever resume (the app was deleted and restored, the database was lost) is removed when its folder is listed, once it is a day old and no job is at work.
- After each file the size is checked, and the content hash wherever the destination reports one (computed while streaming, so nothing is read twice). The source is looked at again after the copy; a file that changed while it was copied is copied once more, and reported if it changes again.
- A move inside one location is a rename. Across locations each source file is deleted only once its copy has been seen, whole, at the destination; emptied folders go last, deepest first.
- Recursive delete removes files first, then folders deepest first. Interrupted, exactly the files reported as deleted are gone.

**Archives**

- An entry's name is used as a path only if it is a plain relative one. An entry with `..`, a leading slash, a drive letter, a backslash path that climbs, or a NUL in its name is refused and reported, never repaired. So is a symbolic link, and so is an encrypted entry.
- An entry that unpacks to more than its declared size is cut off as corrupt, and nothing of it is kept.
- Names are read as UTF-8 when the bytes are valid UTF-8, whatever the archive's flag says, and otherwise as code page 437.
- A zip is written as a stream straight into the destination and appears under its name only when complete. Sizes of 4 GB and more, and more than 65,535 entries, use the zip64 form. Files already compressed (pictures, video, audio, archives, office documents) are stored, not deflated again.
- With no destination given, a zip is named after the one item selected (`Photos.zip`) or `Archive.zip`, and an extract goes into a new folder named after the zip; both take a numbered name if theirs is taken. Extracting a selection puts the chosen items at the top of the destination.

**Listing**

- A folder that was listed before is shown at once from the cache and checked in the background; an event says whether it changed. A list younger than 5 seconds is not checked again. Everything `ferry-ops` changes drops the cached folder it changed.
- When the store cannot be reached the cached list is shown with the reason. A folder never listed has nothing to show, and says why.
- Sorting by name ignores case and accents and reads runs of digits as numbers. Folders come first in either direction when that setting is on.
- The hidden-files switch is remembered for each location, on its root.

**Opening and saving**

- A device file is opened where it is; nothing is copied.
- A remote file is fetched to `working/<id>/<name>`, so a viewer sees its real name. Opened again unchanged, it is not fetched again. A working copy with unsaved changes is never fetched over, and never removed by the seven-day clean-up.
- Files up to 1 MB can cross the boundary as bytes, in both directions; a save of those carries the same guard.
- The conflict copy a refused save offers is named as in §6.7, with the time in UTC.

Proven against the simulated store with failures injected at every call, and against real files in a temporary folder. Not yet run against a network store.

---

## 10. Vaults

Ferry reads Cryptomator vaults in phase 1 and writes them in phase 3, using its own Rust implementation of the published vault format (D-04). A vault is a location that wraps another location, so a vault on SMB, Drive, S3 or the device all work the same way, and "decrypt to the local file system" is an ordinary mirror sync. The reverse direction is an encrypted backup: sync a device folder into a vault that lives on S3 or Drive, and Cryptomator on a desktop can open the result.

### 10.1 The format

Format 8, current since 2021 ([architecture](https://docs.cryptomator.org/security/architecture/), [vault layout](https://docs.cryptomator.org/security/vault/)).

| Part | What it is |
|---|---|
| `masterkey.cryptomator` | Two 256-bit keys, wrapped with a key derived from the password by scrypt |
| `vault.cryptomator` | A signed settings file: format version, cipher choice, name-shortening threshold |
| File names | Encrypted with AES-SIV, bound to the parent folder's ID, stored as `.c9r` |
| Folders | Flattened under `d/`. Each folder's real location is a hash of its encrypted ID |
| File contents | A header holding the file's own content key (68 bytes with AES-GCM, 88 with AES-CTR and HMAC), then 32 KiB chunks, each with its own nonce and authentication tag (28 bytes more per chunk with AES-GCM, 48 with AES-CTR and HMAC). An empty file is the header alone |
| Long names | An encrypted name longer than 220 characters, `.c9r` included, is replaced by `<Base64 URL form of its SHA-1>.c9s`, a folder that holds the full name. That is any name over 146 bytes of UTF-8 |

### 10.2 Why not Cryptomator's own libraries

Cryptomator's Java and Swift libraries are AGPL, and its apps are GPL. Linking any of them would force Ferry under the same licence, and GPL code on the App Store is contested ground. Writing from the specification keeps Ferry's licence a free choice. Three third-party Rust implementations exist; none is audited. [oxcrypt](https://github.com/agucova/oxcrypt) is the most complete and is MPL-licensed. Ferry does not depend on it and nothing is taken from it. It was meant to be a second opinion in tests; that is not in place, because it is not published on crates.io and the core admits no git dependencies (§27). The second opinion that does run is the official one: Cryptomator's own command-line tool makes the fixture vaults Ferry reads, and reads the vaults Ferry writes (ARCHITECTURE §13.3).

### 10.3 Unlocking

1. Read `vault.cryptomator`, a signed token. Read its key reference, which must name `masterkey.cryptomator`.
2. Read the master key file. Derive the wrapping key from the password with scrypt, using the salt and cost stored in the file.
3. Unwrap the encryption key and the MAC key with AES key wrap. A wrong password fails here.
4. Verify the token's signature with the two keys joined together. Check the format is 8. Read the cipher choice and the name-shortening threshold.
5. Refuse anything unrecognised with a clear message: an older format, the newer UVF format, or a vault managed by Cryptomator Hub.

| What is found | Answer |
|---|---|
| The password is wrong | `Auth` |
| No `vault.cryptomator`, and a `masterkey.cryptomator`: a vault older than format 8 | `Unsupported`, with advice to open it once in Cryptomator, which migrates it |
| A `vault.uvf` | `Unsupported`: the Unified Vault Format (§10.8) |
| A key reference that is not `masterkeyfile:masterkey.cryptomator` (Cryptomator Hub, or unknown) | `Unsupported`, said before any password is tried |
| A format other than 8, or an unknown cipher choice, in correctly signed settings | `Unsupported` |
| Settings signed with other keys, changed after signing, or with no signature algorithm | `Corrupt` |
| A master key file that is missing or damaged | `Corrupt` |
| A master key file that asks scrypt for more than 256 MiB of memory | `Unsupported`: a phone cannot be made to spend that on someone else's say-so |
| None of a vault's files | `NotFound`: the location is not a vault |

The password is normalised to Unicode Form C before use, as the official apps do, so a password typed on another keyboard still unlocks. The settings token accepts HS256, HS384 and HS512 and nothing else.

### 10.4 Reading and writing

| Task | Rule |
|---|---|
| Find a folder | Encrypt its folder ID with AES-SIV, hash with SHA-1, encode in Base32. The first two characters and the remaining thirty give the path under `d/`. The root folder's ID is the empty string |
| Decrypt a name | Remove `.c9r`, decode Base64 URL form, decrypt with AES-SIV using the parent folder's ID as associated data |
| Tell files from folders | A `.c9r` entry that is a file is a file. One that is a folder containing `dir.c9r` is a folder, and that file holds its ID. One containing `symlink.c9r` is a link, which Ferry lists but does not follow |
| Long names | A `.c9s` folder holds the full encrypted name in `name.c9s` and the content in `contents.c9r`, `dir.c9r` or `symlink.c9r`. The folder's own name must be the hash of what `name.c9s` holds |
| Names | Stored in Unicode Form C, so either form of a name finds the one entry. Names that differ only in case are different entries. Ferry creates no name longer than 255 bytes, the most any common file system holds, so the official apps can always show what Ferry wrote |
| What is not the vault's | Anything in a vault folder that is not `<name>.c9r`, `<name>.c9s` or `dirid.c9r` (a `.DS_Store`, a note) is ignored, never listed and never deleted. A folder holding such a file is not empty and cannot be deleted. The one exception is what Ferry's own interrupted writes left there (see "Write a file"), which is Ferry's to remove |
| **An entry that cannot be read** | **The listing fails as `Corrupt`; the entry is never left out.** A name that does not decrypt for the folder it is in (damaged, moved in from another folder, a sync service's conflict copy), a long name without its `name.c9s`, a damaged folder pointer. An entry left out of a listing looks deleted to a sync, which would then delete the other copy. Browsing can ask for such entries to be skipped instead |
| **A vault unlocked to skip unreadable entries** | **No sync runs through it.** Skipping is chosen when the vault is unlocked, for looking through a vault that a sync service has littered, and holds until it is locked or unlocked again. While it holds, every listing of the vault may be short, and a name that is missing cannot be told from a file that was deleted: a mirror would remove the other side's copy, a two-way sync would remove it from every device (P1). So a run with a side in such a vault, or in a folder of it, ends before it plans, as *waiting* (§5.5), with the detail `locked.skipping_unreadable:hub` or `locked.skipping_unreadable:target`; Preview says the same and plans nothing; nothing is read from or written to the vault. Nothing is wrong with the sync and nothing needs approving. Unlocking the vault the ordinary way ends the skipping, whether or not it was locked in between, and the next run goes ahead by itself. If the vault does hold an unreadable entry, that run then fails as `Corrupt`, which is the truth |
| **What else is refused while a vault skips** | **Whatever deletes on the strength of a listing, between runs as in them.** Settling a conflict looks at both sides afresh and trashes the losing copy; emptying a sync's trash, and deleting a sync together with its trash, remove for good; leaving a folder out and removing its copies deletes without trash what matches the hub. Each is refused before anything is read or changed when the hub or a target concerned is in such a vault: `Locked`, code `sync.locked.skipping_unreadable`, the same reason a waiting run gives. The conflict stays open, the trash stays listed, nothing is left out. Leaving something out while keeping its copies deletes nothing and is allowed, as is restoring one file from trash. A sync's record, a conflict's record and a question about a location say beforehand that this is so, so the app disables the controls and says why (ARCHITECTURE §9.7): the three choices of a conflict, Empty in a sync's trash, "Remove Sync and Empty Its Trash" (which is not offered), and "Remove the Copies" in Don't Sync This. Each carries a note that names the vault and offers Unlock Without Skipping; Put Back and Keep the Copies stay. A refusal that arrives anyway is said in its own words, not as "This is locked". The app asks again whenever a vault locks or unlocks. Unlocking the vault the ordinary way ends it |
| **A file that is not whole** | **Listed as damaged; never left out, and never the listing's failure.** An encrypted file too short to hold a header, or ending inside a chunk, is not a file of the format: a sync service or another program was cut short while writing it. Its name decrypts, so it has a place in the listing; it has no size and no content. It is listed as an entry that is not a file (kind *other*, marked damaged), whether or not unreadable entries are skipped. Browse shows it, and it can be renamed, deleted or written again; reading it is `Corrupt`. Copying, moving, duplicating, compressing, downloading or opening it (which is what sharing does) is refused by name before a byte is asked for, `Corrupt` with code `store.corrupt.damaged`: in a job over several items that one item fails and the rest are done, and a copy of a folder that holds one leaves it out and says so (`damaged`). The row says it is damaged, so the app offers Delete and greys out the rest. A sync does nothing at its name on either side and reports it (`damaged`), so a good copy elsewhere is neither deleted nor overwritten. One such file does not make its folder unlistable. Ferry's own writes do not leave one (see "Write a file") |
| **A folder whose contents are missing** | **`Corrupt`, never "an empty folder".** The pointer exists and the place under `d/` it leads to does not. Only where the location underneath cannot hold an empty folder at all is this read as empty |
| Half-made things | A `.c9r` or `.c9s` folder with no `dir.c9r`, `contents.c9r` or `symlink.c9r` in it is what an interrupted change leaves. It is not listed, and the next write of that name uses it. Every change of several steps is ordered so that stopping at any step leaves the entry whole or invisible |
| Read content | Decrypt the header to get the file's content key. Decrypt 32 KiB chunks; each is bound to its chunk number and the header's nonce, so chunks cannot be reordered or moved between files |
| Read a range | Decrypt only the chunks that cover it. This is what makes video seeking and partial reads work |
| Size of a file | Calculated from the encrypted size; the file is not read |
| Write a file | New random content key and nonces every time, encrypted as it streams; nothing is held whole in memory. **A file is under its vault name only when it is whole.** Where the location underneath has whole writes (S3, Google Drive) it is written in place. Where it would show a partial file (a device folder, SMB: ARCHITECTURE §6.3) the encrypted bytes are written beside the name, as `<stored name>.~tmp-<time>-<random>`, and renamed into place; replacing a file moves the old one to `<stored name>.~old-<random>` for the length of two renames and puts it back if the second fails. Neither name ends in `.c9r` or `.c9s`, so neither is an entry of the vault, to Ferry or to any reader of the format (⚠ V-10 for the official apps). The small files a long name, a folder and a link are made of are written the same way. A write that fails, or is dropped because the vault locked or its job was cancelled, removes its temporary file. A process killed in mid-write leaves it: a listing of the folder removes one that is a day old, and deleting the entry or the folder removes it at once. A process killed between the two renames leaves the old file aside and nothing under the name; the next listing of the folder puts it back. A listing made at any moment of a write is whole: without the new file, or with the old one |
| Create a folder | New random ID. Create its folder under `d/` with the `dirid.c9r` backup file the official apps write, then `dir.c9r`, which is the step that makes the folder exist |
| Rename | A file in the same folder: rename the encrypted file. Moved to another folder: the name is re-encrypted for the new parent; content is untouched. A folder: only its pointer is renamed; its ID and contents stay, so renaming a folder is one step however much it holds |
| Copy | Never by copying encrypted bytes. Two files with the same content key could have chunks exchanged between them unnoticed, so a copy inside a vault is a read and a write |
| Delete a folder | Only when empty. Its folder under `d/` first, then its pointer: the location underneath refuses to remove a folder that something was just written into, which is the one check that cannot be raced |

Both cipher choices are supported for reading and writing: AES-GCM, the default for new vaults, and AES-CTR with HMAC, used by older ones.

A vault inherits the abilities of the location under it, with these changes. It never has a content hash, a copy inside the store, or a change feed, because all three would speak of encrypted bytes and encrypted paths. It always has empty folders and case-sensitive names, whatever is underneath, because a folder is a pointer file and names that differ in case encrypt to unrelated names. Its names are limited to 255 bytes and by nothing else. A folder's stable ID is its vault folder ID, which survives a rename.

### 10.5 Keys and locking

- Keys exist only in the core's memory, in buffers that are wiped when released. They never cross to the app.
- A vault locks after 10 minutes without use by default, when the app locks, and when the user locks it. Locking drops the keys at once: every later call answers `Locked`, and a read or write under way stops within one 32 KiB chunk. Unlocking again carries on for whoever held the vault.
- The password can be kept in the Keychain or Keystore behind biometrics. That is off by default.
- **Unattended sync into or out of a vault needs the vault unlocked.** A per-vault switch, off by default, keeps the password available to background runs without biometrics. The app explains the trade when it is switched on.

Ferry itself leaves nothing decrypted on disk. Thumbnails of vault files are kept in memory only. Working copies of vault files are saved back and wiped when the vault locks. Files the user syncs out of a vault into a device folder are ordinary files, by the user's choice, and default to private storage (§19.6).

**Nothing that names a file inside a vault is written to the device in the clear.** A name says a good deal by itself, so the rule covers names as well as content, and it shapes how a vault behaves in Browse:

| In an ordinary location | Inside a vault |
|---|---|
| A folder's listing is kept in the database, so it opens at once and when offline (§9.3) | Listings are held in memory for a minute and never stored. A locked vault shows nothing, not a remembered list |
| Each folder remembers its own sort and view | One sort and view serves the whole vault: a folder's own would put its path in the database |
| Any file or folder can be a favourite | Only the vault's top can be. Anything deeper is refused, and says why |
| Opened files appear under Recents | They do not |
| A PDF opens where it was left, and can have bookmarks (§22.10) | Where it was left is held in memory until a vault locks. No bookmarks |
| Thumbnails are cached on disk | In memory only, and dropped when the vault locks |
| A film can go on in the system's small window when Ferry is left (§22.1) | It cannot, whatever the app lock says: it pauses. Paused in that window, Ferry may be suspended, and could not close it when the vault locks |
| A copy, move or delete is recorded with its paths, and a later launch can pick it up where it stopped (§9.2) | The job's paths are kept in memory: its record holds its kind, its two locations and its counts, and no path, on either side. This launch shows and runs it as any other. After a restart it is listed as failed, "the file names were not kept", and is started again by hand; what it had already copied is skipped as usual |
| A sync records every path it tracks, so the next run can tell what changed | **The same: a sync into or out of a vault records the paths it tracks, in the clear, in the app's private database.** A sync cannot work otherwise: this is the one exception to the rule, and it is the user's choice to make |

When a vault locks, its listings, thumbnails and loopback addresses go at once, its working copies are wiped (an edit that another app made in one and that was not yet saved back is lost), and its finished jobs leave the Transfers list.

**An open file closes with its vault.** Whatever locks it (the user, ten minutes without use, the app lock, removal), every viewer that shows a file of the vault closes, in every pane and at once, with what stands over it: the page list, the file's details, the share sheet, a slideshow. So does a zip of the vault that is open as a folder, and what a search in the vault has found. Nothing is asked first. The folder underneath shows the locked state, with one line more: "The file that was open here was closed when the vault locked", or, after the ten minutes, "The vault locked because it was not used for a while. The file that was open here was closed." With the app lock the files close before the app has the core's word, so that nothing of them is there when the lock screen goes. A screen that the vault was locked in, such as Settings, stays.

**Text that was not saved outlives the lock, in memory only.** Someone who writes in a vault's file and answers a message meanwhile finds the text again. So Ferry's own editor keeps it in the app's memory while the vault is locked, decrypted as it was typed: this is the one thing of a vault's files that stays there. It is never written to the device. While the vault is locked nothing shows it, and the vault's folder says that a file has unsaved changes, not which; where no folder of the vault stands under the viewer, a short message says that they are kept. Once the vault is unlocked and the file opened again, the editor has the text as it was left, unsaved; saving makes the usual check (§9.3), so a file that changed meanwhile asks what to do. The text goes when it is saved or discarded, when the vault is removed, and when Ferry ends.

**Reading counts as use.** The core counts what is asked of the vault, and a file that has been opened asks for nothing more. So while a viewer shows a file of a vault, the app tells the core that it is in use, by asking for the file's details: `stat` reaches the vault each time and is answered from nothing kept. It does so when the person does something in the viewer (a touch, a page turned, a key, text typed, VoiceOver's focus moved) while a film or a sound plays, and while a document is read aloud or scrolls by itself; at most once a minute, or once in a tenth of the vault's time where that is shorter. A page that lies open untouched is not in use: the vault locks, and the page goes.

### 10.6 In the app

- A vault appears in Locations with a lock. Unlocking asks for the password once; it can then be kept in the Keychain behind Face ID.
- **The vault screens state that Ferry's implementation is unaudited**, where vaults are created. The notice is all there is: nothing is switched on or typed to acknowledge it (the owner's decision, 2026-12-28: "the warning is enough"; New Vault had a switch, "I will keep a second copy…", until then). Create is offered as soon as the name, the place and the two passwords are in order.
- Sharing an unlocked vault over the built-in server gives a laptop a decrypted view without installing Cryptomator, and the share stops when the vault locks.

**A vault met while browsing (after 0.4.0).** Through 0.4.0 a vault was noticed only at the top of a location, when the location was added or its detail screen was opened; a vault further down had to be made a location of its own first. Now any folder of any location is recognised as a vault when it is opened.

| The folder's listing holds | The folder says, at its top | And offers |
|---|---|---|
| `vault.cryptomator`, `masterkey.cryptomator` and the folder `d` | **This folder is a Cryptomator vault** | **Unlock** |
| `masterkey.cryptomator` and `d`, no `vault.cryptomator` | A vault of an older format: open it once in Cryptomator | Nothing |
| `vault.cryptomator` and only one of the other two | A vault with a part missing, naming the part | Nothing: Ferry does not guess |
| The same three, and the vault is already in Ferry | **This folder is a vault in Ferry**, with its name | **Open**, or **Unlock and Open** |
| One of the names among other things | Nothing: a file that merely has the name is not a vault | |

- **The signs are read from the listing the screen already has.** Entering a folder costs no request it did not cost before. The settings file is read, and the vault looked at properly (`detect_vault`), only when Unlock is tapped.
- **Unlock is one flow**: the folder becomes a hidden location of its own (the same kind a sync's folder is, §6.21; nothing is created on the storage), the vault is added there under the folder's name, and the unlock sheet of §10.3 asks for the password, with its offer to keep it behind Face ID. Unlocked, the vault's inside is shown in place of the encrypted names.
- **A wrong password adds nothing.** The sheet says so in its own words; if it is closed with the vault still locked, the vault this flow added is taken out of Ferry again. The encrypted files are never touched either way, and the password is never shown or written to a log.
- **In the listing above**, a folder known to be a vault carries the vault's mark: known because the vault is in Ferry, or because the folder was opened and seen to be one since the app started. Nothing is asked of the storage to find out. A probe per visible row (one existence check of `‹folder›/vault.cryptomator`) was considered and left out: it is one request per row on S3, Drive and SMB alike, for something opening the folder says for nothing.
- A vault opened this way is a vault like any other: skip-unreadable, damaged rows, lock-after and its use as a side of a sync are unchanged. Add Existing Vault in Settings remains, for a vault at the top of a location, and its text points here for one further down.
- No change to the core was needed: `add_sync_folder`, `detect_vault` and `add_vault` already compose.

### 10.7 Phasing

1. **Read (phase 1).** Unlock, list, read and mirror down. Tested against vaults made by the official command-line tool, including long names and both cipher choices. Fixtures from the official desktop and mobile apps are still to be added; they need a person.
2. **Write (phases 1 and 2).** Create, modify, rename and delete inside a vault: in the command-line tool in phase 1 and in the iPhone and iPad app in phase 2. Moved forward from phase 3 at the owner's request on 2026-12-22. The check is a round trip: Ferry writes, the official app reads, and the reverse (⚠ V-10). Until a person has run it with the official apps, the vault screens carry the unaudited notice (§10.6) wherever a vault is created or written, and advise keeping a second copy.
3. **Create (phases 1 and 2).** New vaults from Ferry, in format 8, on the same schedule.

The core's code for all three exists and is tested as of phase 1 (ARCHITECTURE §13.3); the phases say when the apps offer each. The half of V-10 a machine can run passes: the official command-line tool, which carries the desktop app's libraries, opens vaults Ferry created with either cipher, lists and reads everything Ferry wrote, changes the vault, and Ferry reads the result (`make vault-official`). The half that needs a person, the desktop, iOS and Android apps doing the same, is open.

### 10.8 Not in version 1.0

Changing a vault's password, recovery keys, Cryptomator Hub, and the UVF format. UVF was declared final in December 2026; the cipher layer is built so a second format can be added.

### 10.9 What the format does not protect

These are properties of vault format 8, the same in every app that reads it. Ferry states them and does not paper over them.

- **How much, and what shape.** File sizes, the number of files in each folder, the times of changes, and the shape of the tree can be read from the encrypted vault. Names and contents cannot.
- **A file cut short at a chunk boundary.** Each chunk is sealed with its position, not with the file's length. If whole chunks are removed from the end of an encrypted file, what is left reads as a shorter file. A cut anywhere else, a chunk removed from the middle, chunks reordered, or a chunk from another file, is detected.
- **Which content belongs to which name.** A file's content is not sealed to its name. Someone who can write to the vault's storage can exchange two encrypted files' contents, or put back an old version of a file, without the key.
- **Folder pointers.** `dir.c9r` is not encrypted or signed. Someone who can write to the storage can point a folder at another folder's contents. Pointed at nothing, it reads as `Corrupt` (§10.4).

The engine's own rules cover what these leave open for a sync: a first run never deletes, the snapshot is the reference for what changed, and deletions beyond the guard stop the run (§7).

---

## 11. Git and GitHub

Git arrives in phase 5. A repository is a location like any other: a working copy in Ferry's storage that Browse, the editor and other apps can all use. The core and the `ferry` command do everything below; ARCHITECTURE §7.9 says how.

### 11.1 Scope

| In version 1.0 | Later |
|---|---|
| Clone, with a shallow option for large repositories; deepening later is supported | SSH keys |
| Fetch, pull by fast-forward or rebase, push | Stash, submodules, large-file storage |
| Create and switch branches | Interactive rebase |
| Stage, commit, view history and diffs | Merge-conflict editor |

- **Library.** libgit2, which is GPLv2 with a linking exception that permits use in an app under any licence. gitoxide is pure Rust but cannot push or merge; revisit when push lands.
- **What Ferry refuses to open:** a bare repository, one with its files elsewhere (`core.worktree`), a linked worktree, and a folder inside a repository. No hook, filter or other command that a repository names is ever run, and no settings outside the repository are read.
- **Where repositories live.** By default in a `Repositories` folder in the app's visible storage, so the Files app and other apps can reach them. A repository can also be cloned into any device location. **It is a place wherever it is kept**: also inside another location it is listed in Browse, under its own name and with its branch, and its menu opens the repository, where it is renamed and removed.
- **A clone that is whole is always listed.** Ferry notes a clone before it begins. If Ferry is ended after the files are in place and before the repository is listed, the next start lists it, with its sign-in, and so does the next clone. Only the folder of that very clone is taken in, never another of the same name. If the drive or the keys cannot be reached at that moment, it is done at a later start. If the location was removed meanwhile, the files stay and are not listed.
- **Remotes.** HTTPS only in version 1.0. Any host that accepts a user name and token works: GitHub, GitLab, Gitea, a home server. Pull request features are GitHub only.
- **Identity.** Author name and email are settings, with a per-repository override. They default to the GitHub account's name and its no-reply address.
- **Large files.** On GitHub a file over 100 MB is refused before it is committed, because the push would fail with the commit already made. A repository that uses large-file storage (LFS) can be read and pulled, but a changed file that belongs in it is not committed.
- **Discarding a change can be undone.** Before a file is put back, its present version is kept inside the repository, and the staged one if that is another, for as long as the trash is kept (§6.9: 30 days unless changed). The question before a discard names what is lost. Restoring keeps what it replaces in the same way. A file that another program saves during a discard or a restore stays as that program left it.
- **Switching branches takes changes along** and never overwrites one. If the other branch would replace a changed, staged, new or ignored file, the switch is refused with the file's name and nothing is touched.
- **Line endings and file modes** are left as git's defaults. The executable bit cannot be set on iOS and is preserved from the index.
- Browse shows the current branch in the title bar and marks changed, new and conflicted files with badges, using the same badge slots as sync state.

### 11.2 The Sync button

A repository has a single Sync button. It is deliberately the same gesture as syncing a folder.

1. Fetch from the remote.
2. If files have changed, stage everything not ignored and commit. The message is a template, by default `Update from {device}: {count} files`.
3. If the remote has new commits and there are no local ones, fast-forward.
4. If both have new commits, rebase the local ones onto the remote. If that conflicts, undo the rebase and offer one safe exit: push the work to a new branch and open a pull request.
5. Push. The first push of a new branch sets its upstream. **Nothing is ever force-pushed.**

- **A branch syncs with the branch of the same name on the server, and no other.** One made with `git checkout -b feature origin/main` is recorded as following `main`; what is made on it goes to `feature`. A branch that belongs to another remote than the repository's is refused.
- **If somebody pushes in between,** the steps are done again, four times at most. A file edited during a run is committed too, not overwritten.
- **If a file is edited while others are being written,** everything goes back to the commit before, and the edit is then committed there and merged. Going on without that file would later undo what others had changed in it.
- **If history on the server was replaced** (somebody else forced a push), or the branch was deleted there, the button stops and says so. It neither follows the replacement nor brings the branch back. A server that never had a branch gets the first push, and so does one at an address that was changed.
- **If a server had branches and now has none,** the button stops and says so too. Somebody may have removed the history on purpose, because of a password in it for example. Only a push that a person asks for sends it again.
- **Cut off at any point,** by the system or a flat battery, nothing committed or edited is lost, and the next use of the repository finishes or undoes what was begun.
- **The way out** puts the local commits on the new branch, here and on the server, and returns the old branch to the server's state. The new branch is then the one checked out. If the push fails, everything is as it was. A name that the server already has is refused.
- **What Ferry itself is writing is not committed:** its temporary files and backups (§6.6), or a file that is gone for the moment because its replacement is being put in place.
- **Two names that differ only in case,** in a commit made on another system, cannot both be on a device that takes them for one. Sync is refused and says so, and so is a commit, because it would remove one of the two.
- **A file that another program saves while Ferry replaces it** is kept, whichever way it is saved, also when Ferry ends at that moment. It goes back to its place and the whole move is undone. If a newer file is there already, it goes beside it as `name (kept by Ferry)`, which then shows as a new file. The log says how many there were, never which. One case is not kept: Ferry was ended during a move that changes a `.gitattributes`, and before it finishes that move, another program saves a text file that differs from the committed one in one thing only: every line of it now ends as on Windows. Git itself writes such files, so the two cannot be told apart.
- **What remains of that.** A file that is replaced or removed is looked at one last time and then deleted. A program that has kept the old file open since before Ferry moved it, and writes to it after that look, loses that write. The look and the deletion are 3.5 µs apart in Android's app storage, 29 µs on a Mac, and 1.7 ms on Android's shared storage (medians of 2,000 on a busy computer; the longest was 0.38 s, on shared storage). After the deletion there is no limit: such a program goes on writing to a file without a name, as with any program that saves by replacing.
- **Nothing is looked for or changed through a link.** When a folder of the repository is a symbolic link by now, because a branch has one there or somebody made one, its files count as gone from the repository. What the link leads to is left alone, also when it holds the same as the commit, and also when the link appears while Ferry works.
- **On a USB drive or SD card formatted as exFAT, a save during a move can be lost.** exFAT has no rename that refuses to replace a file, so Ferry looks first and then renames, and a file saved between the two is gone. In a test that saved a file at every moment of a switch it was 4 or 5 of 600. The phone's own storage and a Mac's disk have that rename.
- **What Ferry cannot look at is never taken for deleted.** If a folder may not be opened, nothing is committed, discarded or switched, and Ferry names the file.
- **If the note of a cut-off move is damaged,** nothing can finish that move, and every change is refused as damaged (`git.corrupt`). Files that were waiting for its end are put beside their places by themselves, once each, and told of as below: the advice to copy the changed files and clone again then covers them too. Nothing is replaced or removed. A note that only cannot be read at the moment changes nothing at all.
- **A switch of branches that Ferry was ended in the middle of is finished as soon as the repository is looked at,** not only by the next change: until then its folder is half of one branch and half of the other, and shows changes nobody made. Only what Ferry's own note of the switch says is finished, by the same steps and the same looks as at the next change. What somebody did since then stays, and the switch is undone around it: a file they wrote, a version they only staged, and a deletion.
- **One deletion cannot be told.** A file that only the new branch has may be missing because somebody deleted it after the cut, or because Ferry had not put it there yet. It is there again once the switch is finished, a sync of that folder then carries it on, and nobody is told. If the switch is undone instead, a file that only the old branch has comes back in the same way.
- **Looking never touches what another git is doing.** While an `index.lock` or a `HEAD.lock` is there, however old, a look changes nothing, and it never removes one. The same when a merge, a rebase or a conflict is under way, and when another branch, or none, is checked out by now. The repository is shown as it is and looked at again the next time. If somebody committed meanwhile on the branch where the switch began, the switch is undone: the folder is as that commit has it, and nothing of the other branch is left for a Sync to commit. The next change or Sync waits for a merge, rebase or conflict to end (`git.state.…`) and touches nothing until then; if another branch at the same commit was checked out, it undoes the switch and leaves that branch checked out. A note that Ferry 0.9.0 or an older one wrote does not name the branch it began on, so a look leaves such a switch alone, and the next change undoes it. If the folder cannot be written now, a later look tries again, at the earliest half a minute after one that failed.
- **Whose lock it is.** A change or a Sync removes an `index.lock` only if Ferry was ended while it wrote the index itself, or if the lock is more than an hour old and was made after Ferry was cut off. Any other one means that another git is at work (`git commit -a` holds it while its editor is open), and the answer is `git.busy`. The locks of HEAD, of branches and tags, of `packed-refs`, `config` and `FETCH_HEAD`, which git holds for milliseconds, are removed if they were made after the cut and stand still for two seconds. `shallow.lock`, which git may hold through a whole fetch, goes at once if Ferry was ended while its own fetch wrote it, and otherwise after the hour, whoever made it: while it is there no fetch that receives something succeeds. A lock of any other name stays: Ferry makes none.
- **A file that another app saves or deletes while Ferry looks** makes git's library give up the whole look. Ferry looks again, six times in all within about a third of a second, and then says `git.busy`: somebody else is at work. Nothing was changed by then, and a run that began by itself is tried again later.
- **A slow look is slow once.** After a sync of the folder wrote many files again, the first look reads them all. Ferry then lets the index remember what they look like, in the background, so that the next looks are quick. This changes nothing that git shows, and it is left out while another git holds a lock, during a merge or rebase, and while a switch waits to be finished.
- **What is left of a switch that git was used during.** Ferry undoes a switch only if the branch where it began is still checked out and has only gone forward. Three cases stay as they are. After `git commit --amend` the old commit is no longer part of the branch, and after a new branch was made and committed to, another one is checked out: Ferry then ends the switch and touches no file, so files of the branch it was going to can remain and show as changes, which the next Sync would commit. And `git commit -a` in a folder that is half switched commits the other branch's files itself; that commit stays.
- **What another git stages while Ferry works stays staged.** Ferry reads files before it writes the index, which can take seconds. If the index has changed by then, Ferry starts again from the new one, five times at most, and then answers `git.busy`. Discarding takes back only what was staged when it began. If the index stays busy after the files were discarded, the discard has succeeded: what was kept can be brought back, the file shows as staged, and discarding it again unstages it.
- **What remains of that.** If Ferry was ended in the very moment before or after it wrote the index, a lock that another git made since is taken for Ferry's. If Ferry 0.9.0 or an older one was ended while it wrote the index, its lock has no mark, and changes answer `git.busy` until it is an hour old: nothing says sooner that no git is at work. Up to 0.9.0 even looking at a repository could leave one: libgit2 writes the index after a look by itself, unless it is told not to, and now it is. When a change meets one after Ferry was cut off, the log says how old and how large it is, how long after the start of that change it was made, and whether the process of that change has ended, and no name. A `git commit` whose editor is open holds no lock unless files or `-a` were given: Ferry may then finish a switch under it, and git refuses the commit (`cannot lock ref 'HEAD'`). What was staged for it stays staged.
- **The person is told,** on the repository's screen, until they dismiss it, also if the app ended before they read it. A file that comes while they read is told of afterwards. The words, in every app: *Another app saved “notes.md” while Ferry was changing this folder. Nothing was lost.* If it went beside a newer file: *There was a newer file already, so that version is now “notes (kept by Ferry).md”.* If Ferry 0.8.0 or 0.8.1 left it and did not keep its name: *Ferry found a file that another app saved while Ferry was changing this folder. Its name was not kept, so it is now “File kept by Ferry”.* For several: *Another app saved 3 files while Ferry was changing this folder. Nothing was lost.*, with **Show Files** for their paths, and *Now “…”* under one that went beside. The buttons are **OK**, which dismisses it, and **See Changes**.
- **One answer that a repository is not there alarms nobody.** A run that began by itself looks again after 2 seconds before it says so, and the log keeps which part was missing. A person who taps Sync is answered at once ⚠ V-49.
- **Known limits.** A run that is cut off can leave prepared files in `.git/ferry` until the next use, which cost space only. Restoring a discarded file loads it into memory whole, and the list of branches a server sends has no limit; neither was measured with very large ones.
- A repository in a state the button cannot handle, such as a rebase left half-finished by another tool, shows the state and offers only to open the folder.
- On a remote that is not GitHub, the exit from a conflict is to push to a new branch only.
- During an unattended auto-sync a conflict pushes nothing: the repository is marked as needing attention and a notification is sent.

### 11.3 Auto-sync

Auto-sync runs the same steps a short time after a file is saved in Ferry, or on a schedule, using the sync trigger system. It is off by default for each repository.

- **When:** some seconds after the last change (5 to 3,600), every so many minutes (15 at least), or daily at a time.
- **After a change** a run starts only if there is something to commit or push, so what git itself writes starts nothing. A change made while Ferry was closed is carried at the next opening or background run.
- **The conditions of a sync hold** (§5.4), as set for all syncs: Wi-Fi only means no mobile data here too.
- **A server that cannot be reached** is tried again after fifteen minutes and is not reported. What needs a person, such as a conflict or a refused sign-in, is reported once a day at most.

**Git as a sync source.** A repository's working copy can be the hub or target of an ordinary sync. Notes kept in git can then be mirrored into another app's folder. The `.git` folder is always excluded (§6.12), even when the sync asks for `.git` folders (§6.14), if one of its sides is, holds or is inside a repository Ferry looks after.

### 11.4 GitHub

- **Sign-in** uses GitHub's device flow: Ferry shows a code, you approve it in a browser, and no client secret exists to leak from a public repository. The device flow needs a client ID for a GitHub OAuth app; a client ID is a public value, not a secret, and is compiled in. Pasting a fine-grained token works too.
- **What the sign-in asks for** is one permission, `repo`: reading and writing all of the account's repositories, public and private. That is broad, and the sign-in screen says so. GitHub offers nothing narrower that can push to a private repository and open a pull request. A fine-grained token is the way to allow only some repositories; it needs Contents and Pull requests (read and write), and Commit statuses (read) to show checks. A push that changes `.github/workflows` needs a permission Ferry does not ask for: GitHub refuses it and Ferry says why.
- **Tokens** are in the platform's secret store and nowhere else: not in the repository's address or settings, the database, the log or an error. A token found in a repository's address is moved there and taken out of the address. A token goes only to the server it was given for: a redirect to another server is refused, and changing a repository's address to another server drops its sign-in.
- **Repositories:** list yours and clone with one tap.
- **Pull requests:** list, read the description and comments, see check status and changed files, and open a new one from the current branch.
- Reviewing and merging stay in the GitHub app or the browser, one tap away.

---

## 12. Built-in server and web shares

Ferry runs one small server that speaks two protocols over one list of shares: HTTPS for browsers and WebDAV for mounting as a network drive. It lives in the shared core and arrives in phase 6 on both platforms. The same server, on the loopback address, plays remote media from phase 2 (§9.5).

### 12.1 Shares

A share is one folder or one file, from any location, published under a short name. Several can be active at once. A share is created from Browse: long-press a folder or file and choose Share on Network.

| Setting | Choices | Default |
|---|---|---|
| Shown as | **Listing:** a browsable index Ferry generates. **Site:** the folder's own `index.html` is served as a website | Listing |
| Access | Anyone who can reach the phone, a password, or a secret link | Password |
| Writing | Read-only, or uploads allowed | Read-only |
| WebDAV | Also mountable as a drive, or browser only | Browser only |
| Hidden files | Left out, or included | Left out |

Any location can be shared. Sharing an S3 folder turns the phone into a bridge.

### 12.2 Addresses

| Address | Serves |
|---|---|
| `/` | The entry page. Lists open shares and password shares; secret-link shares are never listed. If a Site share is marked Home, that site is served here instead |
| `/<name>/...` | A share. A folder path gives a listing or, for a Site share, its `index.html`. A file path gives the file |
| `/<name>/...?zip` | A folder as one zip download, streamed |
| `/s/<token>/...` | A secret-link share. The token is 128 random bits |
| `/dav/<name>/...` | The same share over WebDAV, where the share allows it |
| `/_ferry/shares.json` | The list of visible shares, so a custom Home page can link to them |
| `/_ferry/assets/...` | The listing page's own styles, scripts and icons, compiled into the app |
| `/_ferry/play/<token>/<name>` | One file for the system media player (§9.5). Answered only by the loopback listener, never on the network |

The default port is 8443, a high one. Whether the standard ports are available on iOS is uncertain and nothing depends on it (⚠ V-14).

A share's name is 1 to 64 letters, digits, `-`, `.` or `_`. It does not begin with `.` or `_`, and it is not `s` or `dav`, so no share can take the place of one of the server's own addresses.

### 12.3 Behaviour

- **The entry page** is the one address to hand out.
- **Listings** sort by name, size or date, show thumbnails, and offer a whole folder as one zip download. Video and audio play in the browser with seeking. Markdown is rendered.
- **Files** are served with range requests, a validator derived from size and modified time, and the right content type.
- **Listing shares treat shared files as untrusted.** HTML and SVG files are served with a sandboxing header so a script inside one cannot use the visitor's sign-in to read other shares.
- **Site shares** serve files exactly as they are, scripts included, with caching switched off so an edit shows on reload. A site sits under `/<name>/`, so its links must be relative. Only the Home site sits at the root.
- **Uploads**, where a share allows them, are a drop area on the listing page. They go to a temporary name and are renamed when complete. **An upload never replaces a file**; a clash gets a numbered name. A size limit applies, 2 GB by default.
- **Paths** are resolved by the storage interface inside the share's root. Parent-folder steps are refused and links are not followed.
- **Hidden files** are left out of listings and refused by address unless the share includes them.
- **Limits.** 32 connections at once. The server stops after 60 minutes without a request by default.
- **Every request** is logged (capped at 1,000 rows) and sent to the app as an event.
- **Announcing.** While running, the server is announced on the local network through the platform's own Bonjour or network-service API. On Android 17 this needs the local network permission.

### 12.4 Access

| Kind | Mechanism |
|---|---|
| Open | No check |
| Password | HTTP Basic authentication, which browsers and WebDAV clients both support. Ferry generates the password, 20 characters, and shows it in the app beside the address. It is kept in the Keychain so the app can show it again |
| Secret link | Knowing the address is the check |

Passwords are only sent over HTTPS, or over plain HTTP if the user has switched that on for a network. Five wrong passwords from one address pause that address for a minute.

### 12.5 Managing shares

Shares are managed on a Sharing screen in the app **and nowhere else** (D-17). Nothing reachable from the network can change what is shared.

- One switch for the server and one per share.
- The addresses in use (local network, `.local` name, Tailscale), each as text and as a QR code.
- A live list of recent requests: which device fetched what.
- An auto-stop timer: 60 minutes without a request, by default.
- Which networks to listen on: local network, Tailscale, or both.

### 12.6 HTTPS and certificates

The server uses HTTPS by default. The difficulty is not encryption but trust: a browser only accepts a certificate without complaint if something it already trusts vouches for it.

| Certificate | What the browser shows | Setup | Phase |
|---|---|---|---|
| Ferry's own authority, not installed on the visiting device | A warning on first visit. Ferry shows the certificate's fingerprint to compare | None | 6 |
| Ferry's own authority, installed | No warning on devices where the authority is installed | Install one profile on each of your own devices, once | 6 |
| Your own certificate | No warning | Import a certificate and key for a name you control | 6 |
| Let's Encrypt by DNS challenge | No warning, on any device | A domain you own and an API token for its DNS provider | Later |

- Ferry creates its own certificate authority on first use, an ECDSA P-256 key valid for 10 years. The private key is kept in the Keychain or Keystore.
- The server's certificate is issued by that authority, valid for 90 days, and reissued automatically when it nears expiry or when the phone's addresses change. It names the phone's `.local` name, its current local addresses, and its Tailscale address and name when present.
- Ferry exports the authority as a profile and a QR code. On iOS, installing a profile is followed by a second switch under Certificate Trust Settings; the app's instructions say so.
- **WebDAV clients are stricter than browsers.** Windows refuses an untrusted certificate outright. To mount a share as a drive, install the authority or use plain HTTP on a trusted network (⚠ V-15).
- TLS 1.2 and 1.3 only. Plain HTTP can be switched on per network for old devices that cannot handle the certificate.
- Traffic over a tailnet is already encrypted, so plain HTTP on the Tailscale address is not exposed on the wire; HTTPS still matters there because browsers restrict some features on plain HTTP.

### 12.7 Limits

- **On iOS the server runs only while Ferry is on screen.** iOS suspends an app's listening sockets as soon as the user leaves it. Ferry shows a Serving screen that keeps the display awake and says so plainly, and a banner in Browse says so while anything is being served.
- **On Android it keeps running** behind a notification that shows the address and a Stop button.
- **Reachability over Tailscale** is expected and needs a device test (⚠ V-14).

---

## 13. Configuration export

An export is one JSON file with a format number. It holds accounts, connections, locations, syncs with their filters and exclusions, favorites, vaults, web shares, repositories, settings and the Google client IDs. It never holds snapshots, history, recents or caches. The format number is its own integer, not the app version (§24).

| Item | In the export | On import |
|---|---|---|
| Connections | Everything except secrets | Each asks for its password or sign-in on first use, unless secrets were included |
| Remote locations | In full | Ready |
| Accounts | Name, login and what they were allowed | Each asks for its sign-in, unless secrets were included |
| Device folders | A name and a note of where the folder was | Each must be picked again; paths do not carry between devices. Until then nothing opens it, and its syncs wait and say so (`folder_not_picked`). **Ferry's own folder is the one that is here**, whatever its path, and the folders in it that syncs use are made |
| Vaults | Name, the location of the encrypted files, when it locks. Its password only if Ferry keeps it and secrets are included | Locked. Without the password it is no longer kept, and the person types it |
| Syncs | In full, without what they learned from their runs | Switched off. The first run is a first run, and deletes nothing (§7) |
| Favorites | In full | Ready |
| Web shares | In full | Disabled |
| Repositories | Remote address, branch and how it signs in | Offered for cloning, until one with that address is here |
| Settings | Those that were changed, but for what belongs to the device: its name, App Lock and its fallback | Those not set here. One that has another value here changes only when it is chosen |
| Google client IDs | Always, each under its kind of device: iPhone and iPad, Android, computer | The one for this kind is used. The others are kept, and go into the next export |
| Secrets | The user's choice: in or out | With them, ready. Without, each is asked for on first use |

A passphrase is offered, and on to begin with. With one the whole file is encrypted in the `age` format. It can be skipped, with secrets in the file too (the owner, 2027-01-01); the switch then says that anyone who can open the file can use them. Nothing is hand-built, and the file can be opened with the standard `age` tool.

**Without secrets the file names each one that will be asked for**, SSH keys included. A vault's password that the secret store does not give out while nobody is there is left out and named the same way; any other failure of the secret store ends the export, so that nobody counts on a copy that lacks something in silence.

**Importing is two steps.** First a look, which changes nothing: every item, whether it is new or here already, what it needs, what it will ask for, and which folders must be picked. Then the chosen items come in, with what they need.

- **What is here stays as it is.** An item that is here already is used and not doubled. A new item whose name is taken is called "NAS (2)", and the look says so beforehand.
- **Here already** means: the same kind of account with the same login; a connection that reaches the same place as the same person (§6.19); a location with the same path on the same connection or vault; a device folder that came from the same location of the same installation, and Ferry's own folder, which every installation has; a vault in the same location; a sync with the same first folder and the same other folders; a web share or favorite of the same path; a repository with the same address.
- **All or nothing.** The database takes everything in one transaction. Secrets are stored before it, and removed when anything fails; after a crash, at the next start.
- **An item that makes no sense** (a server without an address, a schedule that cannot be) is marked with the reason and cannot be chosen. The others can.
- **Picking a device folder** is refused when a sync would then have one of its folders inside the other (§6.12).

**A computer's export also carries its setup file** (§28.4) as it stands, in a field of its own that other devices pass over. The file says more than the rest of the export: entries that wait for something, the computers a sync is for, every time at which a repository syncs, folders by `~`. It holds no secret, and is none of this tool's settings. On another computer:

- What is in the file and nowhere else is one more item of the list, and can be taken or left like the others. What is taken is written into the `ferry.toml` that is there, under its new name if the name was taken. An entry that is there already is not changed.
- **A folder that exists here under the same path is picked without asking**; with `~`, that is the same folder of this person's home. Any other waits for `ferry location pick <name> <folder>` or the screen (§28.8), and is written into the file only then.
- A repository is cloned with `ferry repo clone --restored <name>`, and `--into <folder>` says where.
- A sync comes in with `enabled = false` and without what it learned, as everywhere.

An export from a phone opens on a computer and the other way round. ⚠ V-57: on a real phone this has not been tried.

**The file is taken for a stranger's.** At most 16 MB; a passphrase that would take more than 256 MB of memory to check is refused; a file with a higher format number is refused, and says that it needs a newer Ferry; names, paths and addresses are checked as if somebody had typed them. Ferry writes the file under another name first and then moves it, with mode 0600 where there are modes.

### 13.1 Phone to phone

A QR code cannot hold a configuration; it holds about 3 KB. The sending phone instead serves the export once on the local network, encrypted with a one-time key, and shows a QR code holding the address and the key. The receiving phone scans it and fetches the file. Both phones must be on the same network or tailnet. Sharing the file by any other means and opening it in Ferry is the fallback.

### 13.2 Copies made by themselves

The app writes the same file into a folder the person chose (ROADMAP §4.8). What the core says about it:

- **When:** a copy is due when something in the export changed since the last one, or a password or sign-in was replaced, and the last one is a day old. A run, a file opened or a token renewed by itself is no change.
- **The name:** `ferry-backup-anns-iphone-3fa9c1-20270101-091500.json`, with `.age` behind it when it is encrypted: the device's name, six digits that tell two devices with one name apart, and the local date and time.
- **The last five stay.** Only after the new copy is in its place are older ones removed, only those of this device, and never the last one. Two devices can share a folder.
- **The passphrase** for these copies is kept with the other secrets. It is never in an export and never shown again.

### 13.3 The screens

**As built on iPhone and iPad.** Settings › Backup has all of it on one screen.

- **Where.** iCloud Drive (`Backups` in Ferry's own folder there, no picking), a folder from the system's picker, or a folder of a location of Ferry's that is no vault. Choosing one switches the copies on, and when nothing more is needed the first is made at once. Stop Backing Up leaves the copies that exist. The place is kept on the device and is not in the export: another device cannot use this one's leave to open a folder. The two switches are settings (§18) and travel.
- **The passphrase** is typed twice, in place. Back Up Now keeps it and makes the copy, one tap for both. With passwords in and no passphrase there is one line and no question.
- **By itself:** each time Ferry comes forward and is unlocked, and at the end of each background wake. Not in the background for a folder that is open to Ferry only while it is on the screen (§19.6). After a copy that failed Ferry rests an hour before it tries by itself. It says nothing either way: when the last one was made, and why one failed, are on this screen.
- **Into the folder:** copied beside under a hidden name, then moved into place. Older copies go only when the new one has been seen there.
- **Share a Copy** writes one among the temporary files for the share sheet and removes it when the sheet closes. It does not count as a backup.
- **Restore from a Backup** is on Welcome's first screen, in Settings › Backup, in the menu of a backup in Browse (the way for one on a server), and for a file ending in `.age` opened in Ferry. A plain `.json` is not claimed: Ferry would be offered for every JSON file. The file picker comes up at once. What is new is chosen; choosing an item takes what it needs with it, and taking one out takes out what needs it. Settings are one line for those not set here, and one, not chosen, for those set to something else.
- **The passphrase that opened the file** is kept for this device's own copies when none is kept yet, and the screen says so.
- **Left to Do** lists, each with its button: folders to choose, passwords and sign-ins to give, repositories to clone, syncs to turn on. It is worked out from what is there, so what is done anywhere else goes from it too. It stays in Settings › Backup until it is empty; anything but a folder can be removed from it. Folders inside Ferry's own storage, on the device or in iCloud Drive, are found again without asking.
- **A sync whose folder was not chosen** says so on its row and its screen, off or on, with Choose Folder in the place of Sync Now.

---

## 14. Security and privacy

The brief allows a relaxed implementation with one fixed rule: **nothing secret in the repository** (§25). This section says what Ferry protects and what it does not.

### 14.1 What is protected against

| Threat | Protection |
|---|---|
| A lost or stolen phone | The system's file encryption; the optional app lock; vaults that lock |
| Someone on the same network | TLS to every store that offers it; SMB signing; pinned certificates for home servers; HTTPS and passwords on web shares |
| A visitor to a web share | Access limited to the share's folder; read-only by default; untrusted files sandboxed; nothing on the network can change settings |
| A hostile file | Files are never executed. HTML is previewed with scripts off until the user switches them on for that file |
| A public repository | No credentials, client IDs or signing keys in it. Client IDs are entered by the user; signing keys live in CI secrets |

**Not protected against:** a compromised operating system, a server operator who alters files that are not in a vault, and analysis of traffic volume.

### 14.2 Where secrets live

| Secret | Stored | Available |
|---|---|---|
| Store passwords, keys and tokens | Keychain or Keystore, this device only | After the first unlock following a restart, so background sync works |
| Vault password, if kept | Keychain or Keystore behind biometrics | Only with the user present |
| Vault password with unattended sync on | Keychain or Keystore, this device only | After first unlock. Off by default |
| Certificate authority key | Keychain or Keystore, this device only | After first unlock |
| Vault keys | Core memory only | While the vault is unlocked |

Secrets are never stored in the database: a `secret_ref` column holds the name of a Keychain or Keystore item. The database, logs and caches use the system's default file protection, which also allows background work after the first unlock.

### 14.3 App Lock

- Off by default. When on, it asks for Face ID, Touch ID or fingerprint, with the device passcode as fallback (D-16).
- It guards the interface. It is not a second layer of encryption.
- It applies after a set time away: immediately, or 1, 5 or 15 minutes.
- When it applies, vaults lock, and the app's preview in the app switcher is blanked. Android blocks screenshots while locked.
- Scheduled syncs still run while locked. Shortcuts actions that only run syncs still work; actions that reveal file names or content require unlocking.
- On iOS the server stops when the app leaves the screen, locked or not. On Android a running server continues behind its notification.

**A PIN of Ferry's own.** A setting, Use a PIN…, replaces the passcode fallback with a PIN of Ferry's own, six digits or more, so that someone who knows the phone's passcode still cannot open Ferry. Biometrics remain the quick way in. The core checks the PIN against a salted scrypt hash kept in the Keychain or Keystore; the PIN itself is never stored. After five wrong tries Ferry waits one minute, and the wait doubles with each further try, up to an hour. **There is no reset:** a forgotten PIN means deleting and reinstalling Ferry, which removes its own storage and saved sign-ins and leaves picked folders and remote stores untouched. The setup screen says so before the PIN is set.

What the iOS app does, in the cases the paragraph above leaves open:

- **A PIN is 6 to 12 digits**, the ten ASCII digits only.
- **The record** is a version, the scrypt cost (N 16384, r 8, p 1), a 16-byte random salt and the 32-byte hash, kept as a Keychain generic password that is readable only while the device is unlocked and never leaves the device (`kSecAttrAccessibleWhenUnlockedThisDeviceOnly`). It is not in the database, so a restored backup has the setting and no record.
- **The count of wrong tries is kept beside the record** and written *before* the PIN is checked, so ending the app in mid-check costs a try and never gains one. Closing Ferry or restarting the device does not shorten a wait. Setting the clock back restarts the wait; within one run of the app a clock that cannot be set guards it too. A right PIN, or Face ID recognising its user, forgives the count.
- **Biometrics stay the quick way in**, with no device passcode behind them. When the set of enrolled faces or fingerprints changes, Ferry asks for the PIN once before it trusts them again.
- **Only the PIN changes the lock.** Switching the lock off, choosing a new PIN, and going back to the device passcode each ask for the PIN first; Face ID and the device passcode do not serve. Switching the lock off removes the PIN.
- **The setting says PIN and there is no record** (a restored backup, a Keychain that was cleared): the device passcode stands in, the setting goes back to it, and the lock screen says so once. A record found with the setting off (Ferry deleted and installed again) is removed at launch.
- **Nothing of the app is drawn until the lock has been decided** at launch: the cover stays up while the settings are read.

**The app checks the PIN, not the core** (not yet as this section first said; a question for ROADMAP §3). The core has no call for it yet. The app's check sits behind one protocol (`PinVerifier`) so that it can move; until it does, a second platform would have to repeat the rules above rather than share them.

**The core's check, as built.** The core has the calls (`pin_state`, `set_pin`, `check_pin`, `remove_pin`, `forgive_pin_tries`, `discard_pin_record`) and keeps the rules above itself: 6 to 12 ASCII digits; scrypt at N 16384, r 8, p 1 with a 16-byte random salt and a 32-byte hash; the count written before the PIN is looked at; no wait for the first five wrong tries, then one minute, doubling to an hour (1, 2, 4, 8, 16, 32, 60 minutes); a try made during a wait is not looked at and is not counted; a clock set back restarts the wait, and a clock set forward within one run of the app does not end it; a right PIN forgives the count; only the PIN changes or removes the PIN. The record and the count are two entries in the platform's secret store, `app.pin` and `app.pin.tries`, which the app gives the protection named above; they are never in the database or the log. A record that cannot be read is treated as no record. `discard_pin_record` removes a record without the PIN and is refused while the app lock is on: it exists for the record a deleted and reinstalled Ferry finds at launch. What stays with the app: biometrics and when they are trusted, what happens when the setting and the record disagree, and the cover drawn at launch. Until the app calls these, the check that runs is the app's own.

**What the Android app does.** It calls the core's check, and:

- **While it is locked nothing of Ferry is composed,** and what was open is kept to be drawn again. A cover alone is not enough: menus, dialogs and sheets are windows of their own and would stand above it. They are made invisible the moment Ferry is left.
- **The picture in the list of recent apps is blank whenever App Lock is on,** locked or not. Android 13 and later have a switch for that alone, and screenshots are blocked only while locked. Android 12 has none, so with App Lock on it blocks screenshots all the time.
- **A new or removed fingerprint or face** is known by a key in the Keystore that such a change makes useless.
- **Without a screen lock on the phone App Lock cannot be switched on.** A PIN of Ferry's own is chosen only once it is on, and goes with it. If the screen lock is taken away later, Ferry says so and offers to open with App Lock switched off: whoever could take it away could do as much.
- **Keyboard shortcuts** do nothing until it is unlocked.

### 14.4 Privacy

- No analytics, no crash reporting service, no advertising, no account.
- Ferry contacts only the stores the user configures, and GitHub and Google when those features are used.
- The log stays on the device until the user exports it. Logs contain paths and error codes. They never contain credentials, tokens, vault keys or file contents.
- Notifications never include file names from a vault.

### 14.5 Dependencies

- Every dependency's licence is checked in CI (`make core-deny`). Permissive licences and MPL-2.0 are allowed. GPL and AGPL are refused. LGPL is allowed only where it can be met on both platforms, which today means the Android editor component (§22.2).
- Known vulnerabilities are checked in CI (`make core-audit`).
- The cryptography comes from maintained libraries: RustCrypto for vaults, `rustls` for TLS, `age` for exports. **Ferry writes no cipher of its own.**
- Ferry's vault implementation is unaudited, and says so (§10.6).

### 14.6 The log

The core keeps a log so that a problem can be reported: a rotating text file in Ferry's own support folder, never in a synced folder and never sent anywhere. Diagnostics exports it to a file the user chooses to share, and can clear it.

- **Bounded.** Ten files of 2 MB at most, 20 MB in all, and nothing older than seven days.
- **What a line is.** A time in UTC, a level, an area and a message: `2027-01-15T08:00:00.123Z info sync: run 14 of sync 3 (scheduled) ended done`. Things are named by their number (sync 3, vault 1, location 7), never by the name a person gave them.
- **Never in it, at any level:** credentials, passwords, tokens, signed addresses, vault keys, the content of any file, and the name or path of anything inside a vault (§10.5).
- **Paths are written only at the Detailed level** (the Log detail setting, §18): the path of each file a sync moves or fails on, within its location, outside a vault only. At Normal the log holds no path and no file name: results, counts, codes and numbers.
- **Two guards, because one mistake should not be enough.** Nothing that writes to the log is given a secret to write. And every line passes a scrubber first: it knows every secret that has gone into or come out of the secret store and every password handed to the core in this process, and replaces any of them with `[redacted]`; and it replaces whatever follows a credential-shaped marker (`Authorization:`, `password=`, `X-Amz-Signature=`, `upload_id=`, `access_token` and the like) whether it knows the value or not. A test gives the core secrets, makes it log them on purpose, and reads the files.

---

## 15. Background sync

Android can match FolderSync's nightly sync. **iOS cannot promise it:** no app may run on a schedule of its own choosing, so Ferry combines every mechanism iOS offers and reports honestly what ran.

### 15.1 iOS

| Mechanism | What iOS allows | Ferry uses it for |
|---|---|---|
| Background processing task | Minutes of work at a time the system picks, usually overnight on power. No guaranteed frequency (⚠ V-07) | The nightly run |
| Background refresh task | About 30 seconds, when the system picks | Checking change feeds; small syncs |
| Background transfer session | Uploads and downloads continue while the app is suspended. HTTP only, one request per file | S3 and Drive transfers. Not SMB, not WebDAV |
| Continued processing task (iOS 26) | Work started by the user in the app carries on in the background with a system progress display. Developers report it ending when the device locks | Sync Now on a large sync |
| Shortcuts automation | The user's own automation runs Ferry's Sync Now action at a time, on power, or on joining a Wi-Fi network | The most dependable nightly trigger, set up from a guided screen. Ferry requires iOS 27 (D-14), where the action can run past the 30 seconds an ordinary background action gets (⚠ V-08) |
| Files app location (later) | The system itself asks Ferry to fetch and upload | Files that other apps open through Ferry |

Two design consequences:

- **HTTP stores sync better in the background than SMB.** An S3 or Drive transfer can be handed to the system and completes with the app suspended. An SMB transfer needs Ferry running. A nightly SMB sync therefore depends on the processing task or a Shortcuts automation.
- **The core and the app split the work.** In the foreground the core does its own network I/O. In the background on iOS it plans the run and hands HTTP transfers to the system's transfer session, then records results when woken (ARCHITECTURE §9.4).

**The app never pretends.** Each sync shows when it last ran and why a scheduled run did not: waiting for Wi-Fi, waiting for power, or not given time by iOS. If a sync has not run for longer than its schedule allows, it shows as Overdue and a notification offers to run it now.

**As built (phase 3, iOS).** All five mechanisms of the table are in the app; none has yet run on a phone, so every "iOS allows" above is still Apple's word and not Ferry's (⚠ V-07, V-08).

- **Asking.** While any sync has a schedule or is owed a run, Ferry keeps one background refresh request and one background processing request with iOS, both with the earliest time the core named (§15.4); the processing request asks for a network and for power when the core says the work wants them. It asks again at the end of every wake, when Ferry goes to the background, and whenever a sync is made, changed or removed. When nothing is scheduled or owed, both requests are withdrawn. Ferry asks for both because either may be the one iOS grants.
- **A wake** is §15.4 whichever task it is. A refresh, and a Sync Now pressed on a notification, tell the core a deadline of 25 seconds; a processing task and a Shortcuts action name none and rely on the system's expiration handler, which cuts the runs off (`expire`). Afterwards the app takes the core's notices (§21.4), files what the share extension left (§21.6), hands eligible files of syncs left `out_of_time` to the system (§15.5), asks for the next wake, and records the wake.
- **Background Activity** (Settings › Diagnostics) is the record: for each wake, what woke Ferry (refresh, processing, a Shortcuts action, a notification, the button on that screen), when, for how long, the allowance, the network and power at the time, each sync that ran and how it ended, each that waited and why, whether iOS cut it short, and what was asked of iOS next. The newest 400 are kept, on the device only. The screen also says whether Background App Refresh is on for Ferry, lists the requests iOS now holds, and has a button, Test Background Sync, that runs a wake exactly as a background task would. Its text can be shared; it names syncs and holds no path, address or file name.
- **On Android** the line is written before the work begins, so a wake that Ferry did not live through is listed too, and the next start adds why Android ended Ferry. It also names what another app asked for (§21.3), the phone's battery limits for Ferry, and when Android means to wake it next.
- **Sync Now** in the app shows a Live Activity (§21.5) and, when Ferry leaves the screen with the run still going, asks for a continued processing task (identifier `com.roadwaffle.ferry.sync.now.<sync id>`) and reports the run's progress to it. Through 0.4.0 the task was asked for as the run began; its display covered the top of the screen while the app was in use (§16.1, the status strip; unverified on a device, a ROADMAP §3 row is asked for). If iOS refuses the task the run goes on as before, for as long as the app is given.

### 15.2 Android

| Mechanism | What Android allows | Ferry uses it for |
|---|---|---|
| WorkManager periodic work | Runs as often as every 15 minutes, with conditions for network, charging and idle. Scheduled times are approximate: Android decides the minute | Every scheduled sync |
| Foreground service | Long transfers with a visible notification. Data-sync services are capped at 6 hours in 24 on Android 15 and later | Large runs |
| Folder watching | Notifies the app when files change (⚠ V-11) | On-change sync while the app is open |

Reliability on Android depends on exempting Ferry from battery optimisation. The app asks once, explains why, and checks the setting when a scheduled run is missed. A permanently running watcher is not used; it would need a service that Android caps.

### 15.3 Side by side

| Trigger | iOS | Android |
|---|---|---|
| Manual | Yes | Yes |
| On open | Yes | Yes |
| On change | While the app is open | While the app is open; otherwise at the next periodic run |
| Every 15 minutes | No | Yes |
| Nightly | Most nights; dependable with a Shortcuts automation | Yes |
| Named Wi-Fi, charging and Tailscale conditions | Yes | Yes |

### 15.4 One wake

However the system wakes Ferry (a background task, a Shortcuts action, a timer while the app is open), the app does the same three things: tells the core the device's state (network, Wi-Fi name, power, Low Power Mode, Tailscale addresses) and the time zone, asks the core to **run what is due until a deadline**, and waits for the report. The core decides everything else.

- **Order.** Syncs that are owed a run are started longest owed first, two at a time. A sync held by a condition, awaiting approval, already running, not yet due for another try (§5.7) or unable to run in the background (§5.8) is not started; it is listed in the report with its reason.
- **The deadline.** The app passes the time by which the system wants the work finished. The core keeps back a tenth of the window, between half a second and three seconds, to stop cleanly, and starts no run with less than four seconds left. With no deadline it runs until everything due has been tried.
- **Stopping.** When the deadline comes, or the system's expiration handler says so sooner (`expire`), every run is cut off at once. A transfer under way stops; what had finished is in the snapshot; a temporary file is removed or left to be resumed. The run ends as **waiting**, detail `out_of_time`, not as failed: nothing went wrong, and the next wake carries on from the snapshot (P6). Promise P1 does not depend on the stop being clean, and the scenario tests cut runs at every operation.
- **The report** names each run started and how it ended, each sync left waiting and why, whether the wake was cut off, how many notices wait (§21.4), and **when to ask to be woken next**: the earliest of an owed run's next try and the next scheduled firing, with whether that work wants power and a network. The app passes this to the system as the earliest begin time of its next background task.

A wake with nothing due costs one read of the database and opens no store.

### 15.5 Files the system transfers by itself

iOS can carry out a single upload or download while Ferry is suspended, or not running at all. Ferry uses this for the one case where it pays and is safe: **a new file, between a folder on the device and S3 or Google Drive.** Everything else waits for a run. ⚠ V-07, V-08, V-32: built in the core and in the iOS app; it has run on no device. In a simulator the app's session code has carried a file the core handed over to a local S3 server, through a session of the ordinary kind (the last paragraph of this section).

- **Which files.** Only what a run would copy *now* as a new file: the sync is on and not running, its conditions are met, no guard holds its plan and nothing waits for approval, and the path holds nothing on the receiving side. An edit, a deletion, a rename, a conflict, a folder and a file of unknown size are never handed over. The device's side must be a plain folder: not a picked folder (its access ends with the app), not one iCloud keeps, not a vault. Nor is the server's side a vault.
- **The request.** For S3, a pre-signed address good for 12 hours; an upload carries the condition that the path be empty, where the service honours it. For Drive, an upload is a resumable session's address (a week); a download carries an access token (stated as good for 45 minutes). S3 files over 5 GiB are not handed over. The request is the only thing that leaves the core, and it is a permission: it is in no log and no database row.
- **Done means verified.** When the system says a transfer ended, the core looks at both files, holding the pair as a run would. The file counts as in step only if the source is still the file that was planned (size, time, version) and the destination holds a file of that size, and with the same content hash where both sides give one. A download is left by the system in a temporary place; the core puts it in place itself, at a path that must still be empty, with the source's time. The record of the transfer and the snapshot row are written together, **once**: the system may report twice, or after a restart, and the second report changes nothing.
- **Anything else is "failed", and costs nothing.** No answer, an error status, a file that changed meanwhile, a path that was taken, a request that expired: nothing is recorded, and the next run sees the two sides as they are and treats the file like any other (P1, P6).
- **A run and the system never work on one sync at once.** Before any run of a sync starts, whatever the system still holds for it is taken back, and the run starts only when the system has said each transfer is stopped; if it cannot say so, the run is refused (`transfers.system.busy`) and nothing is touched. Scheduled, on-change and background starts do not interrupt: they leave the sync alone while the system holds its files (waiting, reason `handed_over`). A person pressing Sync Now does interrupt.
- **Limits known and accepted.** On an S3 service without conditional writes, a file created at the same path by someone else while the system uploads is replaced; the verification then records Ferry's file as in step. This is the same window a run has between its check and its write, held open for longer. A transfer the system finishes after its sync was removed is not known to the core, and its file is simply found by the next sync that looks.

**As built in the iOS app (phase 3).** One background `URLSession`, identifier `com.roadwaffle.ferry.transfers`, made at every launch straight after the core starts. An upload is an upload task from the file; the request is sent exactly as the core gave it, and its address and headers are in no log, as the core's are not. Each task carries the transfer's number, which is all a later launch needs to report it. A download is moved out of the system's temporary place inside the delegate call, to a staging folder in Application Support, and its path is given to the core only for a 2xx answer; what a server sends with a refusal is deleted. The core is told of each end **once**, and not of an end it asked for by cancelling. After a launch the app compares what the core believes the system holds with the session's own tasks and reports the lost ones with no status. When iOS relaunches Ferry for the session's events, the system's completion handler is called only after every end has been told to the core. A transfer handed over on Wi-Fi does not move to mobile data; one handed over on mobile data may use it. Files are handed over at the end of a wake that left a sync `out_of_time`, eight at most after a refresh and sixty-four after any other wake.

Proven: with a fake session, the rules of this paragraph (unit tests); with a real `URLSession` of the default configuration in a simulator, that a real S3 server accepts the core's request as sent, that the bytes arrive and that the core verifies and records them. Not proven: the background configuration, a relaunch for its events, Drive, and anything on a device (⚠ V-32).

---

## 16. The apps: structure and screens

Both apps use the platform's standard components: SwiftUI on iOS, Compose with Material 3 on Android. They pick up the current system look, Dynamic Type, dark mode and accessibility without custom work. The only custom component on each platform is the code editor. Android follows the iOS design one phase later, and differs only where the platform does (§20.5).

### 16.1 Navigation

| Device | Navigation |
|---|---|
| iPhone | A tab bar: Browse, Syncs, Recents, and Settings set apart at its end. Search is in each tab's title area |
| iPad | One sidebar that holds everything (locations, favorites, Recents, Syncs and each sync, in that order) beside the place it shows; it opens and closes. No tab bar. Several windows, drag and drop, and keyboard shortcuts |
| Android phone | A bottom bar with the same three places, and Settings |
| Android, any window 640 dp wide or more (an unfolded phone, a tablet, a phone on its side) | The iPad's one sidebar, with everything in it, and no bar. See "On Android" below |

**One sidebar on iPad, and everything in it (after 0.4.0).** There is no tab bar on an iPad at full width. 0.3.0 had two sidebars side by side in Browse; 0.4.0 had one sidebar under a tab bar along the top; now the sidebar is the only navigation, in every orientation and at every Split View width that is wide enough for a sidebar at all. Narrower than that (Slide Over, a third of the screen), the iPad shows what an iPhone shows: the tab bar and its stacks. No system control can summon a second sidebar.

| In the sidebar | Tapping it |
|---|---|
| **Locations**, first, with Add Location and New Vault | The folder, in one or two panes |
| Favorites, under the locations. The heading is there with none too, over a line that says how to add one | The folder or the file |
| **Recents** | The Recents screen, at full width |
| **Syncs**, with one line about all of them ("2 need a look") and a count when any needs a look | The Syncs screen, at the full width beside the sidebar |
| Each sync beneath it, with its status mark and one button: run, stop, or review a run that stopped to ask. The list folds away | The sync's own screen. The button acts without leaving where you are |
| New Sync | The New Sync sheet |
| Recent Folders, last | The folder |

- **The order is Locations, Favorites, Recents, Syncs** (2026-12-28, the owner's). Syncs and Recents headed the sidebar until then. An iPhone's Browse home is as it was: Favorites, Locations, Recent Folders; Recents and Syncs are tabs there.
- **Every row replaces what the rest of the window shows**, from every kind of screen and without Back: a location or a favorite shows the folder at its top, Recents shows Recents, Syncs the list, a sync its own screen at its top (also when its history or a run was showing). The sidebar and the place beside it are two plain columns, each place with an ordinary navigation stack; they are not the system's split view (§27, 2026-12-28).
- **A running sync's row carries a ring round its Stop square**: an arc that goes round while the folders are still being compared, then the part done, by bytes where the plan has any and by files otherwise. It never goes back and is full only at the end. The strip, the list of what is syncing and the sync's own screen show the same figure; VoiceOver hears the percentage, or "Working out what to do".
- **Where you are is marked** in the sidebar: the place, the sync, or the location and favourite a pane shows.
- **It closes** by the button at its top, and the content takes the whole width. **It opens** by the same button, which is then at the leading end of the content's top bar on every screen (and in the middle of an empty pane), by a swipe in from the leading edge, and by Control Command S, which also closes it.
- **Each window remembers** whether its sidebar was open, which place it showed, and whether the list of syncs was folded, across launches.
- With two panes the sidebar behaves the same; closing it is how two panes get the room.
- Settings and the alerts button are in the bar at the top of the sidebar.
- Option Command 1, 2 and 3 go to Browse, Syncs and Recents (§22.8).

**On Android (after 0.8.1).** The same sidebar, with the same rows in the same order, and each leads to the same screen. The width of the window decides, not the kind of device, and nothing is ever narrower than 360 dp, the small phone every screen is made for.

| The window | It shows |
|---|---|
| Under 640 dp: a phone, a folded phone's outer screen, a small part of a split screen | The bottom bar, and each screen whole |
| From 640 dp: 280 for the sidebar and 360 beside it. A Fold unfolded is about 750 to 850 | The sidebar beside the place. It is 36 % of the window, never under 280 dp nor over 320 |
| At least 480 dp high as well | What an iPad shows in a sheet (Settings, Add Location, New Sync, New Vault, Transfers, a copy's destination) is a card of at most 560 by 720 dp. Lower than that, and on a phone, it is a whole screen |

- **Folding, unfolding, turning and resizing lose nothing**: the place, how far it is scrolled, what is selected, a half-filled form, a file being shown. The screens are the same ones at every width, and Android does not start Ferry's screen anew for a change of size.
- **Half open.** Like a book, the sidebar ends at the fold when that leaves both parts wide enough. Like a laptop, what stands in the middle of the window (a question, a card, an empty folder's button) moves to the upper half, clear of the fold. Lists run through it: they scroll.
- **Back.** What a row of the sidebar shows has no Back button, since nothing is above it. Android's own Back returns from Recents, Syncs or a sync to the folder shown before, and from the top of a folder leaves Ferry.
- **It opens and closes** by its button and by Ctrl Alt S. There is no swipe from the edge: that is Android's Back.
- **When nothing was chosen yet**, a wide window shows what it showed last, or else the first location.
- **At its top** the transfers button is there while something is copied and when a copy failed, with the number that failed.
- Text and forms are at most 680 dp wide, in the middle of what is beside the sidebar.

**Two panes (2026-12-29, the owner's; for iPhone, iPad and Android).** Each pane is a whole Ferry: "treat them as a full version of the window". Built on Android and, the same day, on iPhone and iPad; where those differ is said below the list.

- **Whatever is opened in a pane stays in it**: a folder, a picture, a film, a sync, a repository, a search, a form. Each has its own way back, and nothing done in one moves the other. With one pane a file being shown fills the window, as before; with two it fills its pane.
- **The sidebar is there once**, and so is a phone's bottom bar. They work on the **pane in use**: the one last touched, or the one with the keyboard's focus. A line along its top marks it. Back, the keyboard's keys and a tapped notification go to it too.
- **Side by side or one above the other.** The person chooses, from the divider's menu: Arrange Automatically, Side by Side, One Above the Other. The choice is remembered apart for a window that is higher than wide and for one that is wider than high, so an upright phone and one on its side can differ. Automatic is side by side from twice 360 dp, and otherwise one above the other.
- **No pane is smaller than it can be used**: 360 dp wide side by side, 220 dp high one above the other. A choice that does not fit gives way to the one that does. Where neither fits, and while the keyboard needs the room, the pane in use has it all; the other waits as it is, and a button in the bar brings it back.
- **The divider** is dragged to give one more room; tapped twice it makes them even; tapped once it opens the menu, which also has Swap Panes, Enlarge This Pane and Show One Pane. Its place is remembered for each arrangement. Half open, the panes part at the fold.
- **Turning, folding, swapping, enlarging and dragging the divider lose nothing**: a film plays on, a list stays where it was. After a relaunch both panes are back, each where it was.
- **Show Two Panes** is on Browse, in a folder's menu, on a file being shown and at the top of the sidebar. The new pane begins at the same folder. Either pane can be closed.
- **Between them:** Copy to "‹folder›" and Move to "‹folder›" in an item's menu and for a selection, where ‹folder› is the one the other pane is in; Open in Other Pane for a folder and for a file Ferry can show. A name that is taken is asked about as always.
- **Dragging:** an item is held and then moved; held and let go it opens its menu. Within a location it moves, onto another it is copied. A folder's row, the rest of a list, and a location, favorite or recent folder in the sidebar take it. Onto the folder it is in, onto itself and into itself, nothing happens. Near its edge a list scrolls, and a folder that is held over opens. Files dragged in from another app are copied. Files dragged out go to another app as copies, which reads them when it wants them: one on a server is fetched only then. A folder stays within Ferry on Android.
- **Two can play at once.** Ferry asks the system for the sound once for all its players; a call pauses them all. With two panes each player has a button that silences it.
- Where the width is only enough for the panes, the sidebar comes over them when it is asked for and goes again; the choice to keep it open is not touched.
- Keys on Android: Ctrl Alt P one pane or two, Ctrl Alt O the other pane, Ctrl Alt Enter enlarge or show both, Ctrl Alt C and Ctrl Alt M copy and move the selection across. On iPhone and iPad they are the same letters with Control Command, and E for Enter (§22.8).

**Two panes on iPhone and iPad: where they differ.** Everything above holds, except:

- **Least sizes are 320 by 280 points**: 320 is the narrowest iPhone's screen, and 280 leaves some four rows under a pane's bar. An upright iPhone's two panes are one above the other; on its side they are side by side. They are counted without the status bar, the camera's edge, the tab bar and the keyboard.
- **In a pane under 480 points high** what is not a row gives way: search is a button in the bar, titles are small, the folders above are behind the title instead of on a path's line, and a folder's sync has its line only when it waits for the person.
- **The pane that waits is named in a row at the foot**, above the tab bar or the keyboard, and not by a button in the bar: tapped, it is back. The cross beside it closes it.
- **The tab bar goes** while the pane at the window's foot shows a file, or both do side by side; closing the file brings it back.
- **What stays in the pane** with two: a file, a repository, Transfers, New Sync, a sync's settings, and the connection and vault forms. A short question (a name, a folder to choose, Get Info, sharing) is the system's sheet over the window, as is Settings. With one pane they are all the system's sheets, as before. Going to another place with a form open asks first.
- **Beside each other the keyboard takes the same from both**, so both stay. One above the other, both stay on an iPad while each keeps its least height.
- **Dragging uses the system's own drag and drop**, which also offers a file to other apps. (Not yet tried from a pane.)
- **The sidebar never lies over the panes**: with it open, what is left decides how they stand.
- **Each window remembers its own panes**, and two windows of Ferry on an iPad each show their own place.

**The status strip (after 0.4.0).** What is syncing is said in one line at the foot of the window. Nothing Ferry draws, and nothing it asks the system to draw while it is in front, comes down over the top of the screen.

| Where | The strip is |
|---|---|
| iPhone, and an iPad window with a tab bar | The tab bar's accessory (`tabViewBottomAccessory`): docked above the bar by the system, which moves it with the bar and keeps it clear of the keyboard |
| iPad, sidebar open | The foot of the sidebar |
| iPad, sidebar closed | A pill at the bottom-leading corner, in an inset: the content's last row scrolls above it |

- **One line**: the mark, *Syncing Photos · 34 of 120*, a stop button, and a thin line of progress along the bottom edge. Several runs at once are *Syncing 3 folders* with what they have done between them; their stops are in the sheet.
- **A tap opens Syncing Now**: each run with its progress and Stop, and Show All Syncs.
- **The mark is a small ferry crossing a waterline**, as far across as the run is along, and back and forth while how far there is to go is not known. With Reduce Motion it does not move, and the line of progress says it alone.
- **Endings are quiet.** For three seconds: *Photos: synced 12 files*, *Photos: nothing to sync*, or the reason it is waiting. A run that needs the person (*Photos is waiting for you. Nothing was changed*, *Photos needs a look*) stays until it is tapped, which opens that sync.
- **VoiceOver** is told when a run starts and how it ends, at low priority and without the focus moving.
- **The Syncs entry shows activity**: its icon in the tab bar and in the sidebar changes while anything runs. Its badge counts only what needs the person: runs waiting for approval, and conflicts.
- **A folder shows its own sync**: under the path bar of a folder a sync carries, *Syncing…*, *Synced 5 minutes ago*, *Sync needs approval* or *Not synced yet*; the line opens that sync, and with several the one it speaks of; and on the row of a folder that is a sync's side, a turning mark while that sync runs.
- **The system's own progress display is not asked for while Ferry is in front.** The continued processing task (§15.1) brings a system display down over the top of the screen. Through 0.4.0 Ferry asked for it when the run began, with the app in front, so it covered the very controls in use. It is now asked for when Ferry is leaving the screen (the scene goes inactive) with a run a person started still going. Unverified on a device (a ROADMAP §3 row is asked for): whether iOS grants the task at that moment has not been tried on a device; if it does not, such a run has only the ordinary time after leaving, as it did whenever iOS refused the task.
- Transfers never used a banner: their ring in the folder's bar is unchanged.

**Settings is in the tab bar (after 0.4.0).** Wherever there is a tab bar (iPhone, and an iPad window too narrow for the sidebar), the gear is its last item, set apart from the three places the way the system sets a search tab apart (`Tab(role: .prominent)`, new in iOS 27). No screen's top bar carries a gear, which leaves each bar to its own controls.

- **It is not a place.** Tapping it presents the Settings sheet over the place that was showing. That place stays selected, and closing Settings returns to it: nobody lands on an empty page.
- Every other way into Settings is unchanged: a link, a quick action, a notification, a screen that sends the person to one of its pages.
- The alerts button stays in Browse's top bar, where it was.

### 16.2 Screens

| Screen | Holds |
|---|---|
| Browse home | For an install past Welcome, until it is closed, a card with the two Use All of … offers (§8.1). Favorites (in an order you set; they also appear first in every copy, move and sync-target picker), Locations with reachability and Tailscale marks, recent folders. Add Location |
| Folder | The file list in the chosen view; a path bar that copies the full path on long press; view, sort and select controls; search; a New menu. Banners for offline, serving, and a sync in progress. A folder whose listing has the signs of a Cryptomator vault says so at its top and offers Unlock (§10.6); a folder a sync carries says how its sync stands (§16.1); the "…" menu and a long press on a folder offer one-tap sync (below) |
| Viewer | One file, by type. Swipe to the next file (not from or to an SVG, which the editor shows; in a PDF as §22.10 says). Slideshow for media |
| Editor | Text with highlighting, line numbers, find and replace, Markdown preview |
| Transfers | Running and finished jobs, with pause, resume and cancel |
| Add Location | Choose a kind, fill its form, test, pick a starting folder. Found servers are offered first, then this device's places, the servers and accounts, and a Git repository last |
| Connection detail | Addresses, sign-in, test, shares on the server, remove. A computer over SSH (§8.12) also shows its fingerprint, where it begins, how its files are reached (SFTP; SFTP, started by Ferry; the computer's own commands), and the public half of its key with Copy and Share. Opening the screen asks the computer for the way to its files, unless its sign-in was refused |
| Terminal | A computer over SSH, in the pane it was opened in. See below |
| Syncs | Each sync with its last result, next run and Sync Now. Conflicts and Problems at the top when there are any |
| New Sync | One screen: both folders, each chosen by one tap from a list that is already open, and **Start Syncing**. Everything else has an answer already and is behind Options or on the sync's screen afterwards. See below |
| Sync detail | Status, Sync Now, Preview Changes, History, Problems, Trash, Not Synced, Reset, Edit, Remove Sync |
| Choose What Syncs | The sync's folder tree with a switch and a size on every folder |
| Plan preview | What a run would do: counts by action, the list, sizes. Approve or cancel |
| Run detail | One run's result, file by file |
| Conflicts | Open conflicts. Each shows both versions side by side, a line comparison for text, and three choices. The list gives each conflict's places, sizes, dates and choices; a conflict's own screen gives the two versions side by side (one above the other on a narrow screen) with a preview of each, which is newer, a button to open either, the line comparison when both are text, and the same three choices |
| Problems | The files a sync cannot carry across (§6.5), each listed once with the reason, where it is, when it was first seen and what to do about it, and a way to the folder it is in. One sync's, or every sync's grouped by sync |
| Trash | A sync's trash by date, with restore and empty: grouped by place and by the day each file went in, newest first, with Put Back for one entry or for a whole day |
| Recents | First Continue Reading, the PDFs under way (§22.10); then recently opened files and visited folders |
| Vault sheets | Unlock; create; vault settings |
| Repository | Branch, changed files, Sync, history, a file's changes; commit sheet; branch switcher; clone |
| Pull requests | List, detail with comments, checks and changed files, new pull request |
| Sharing | The server switch, shares, addresses with QR codes, recent requests, certificate setup |
| Share editor | The five settings of a share |
| Settings | The groups in §18 |
| Nightly sync guide | Steps for a Shortcuts automation on iOS; battery exemption on Android |
| Move to another phone | Export, and the QR code hand-over |
| Diagnostics | Self-test, the database's state, and a **diagnostic report**: a page of text about this copy of Ferry and the state it is in (version, device model, system, the core's state, the database, the self-test's results, and how many locations, connections, vaults and syncs there are, of which kind and in which state, with the codes of what failed). It is shown in full before it is shared, and holds no name, path, address, user name or file content. It is what an error's advice points to (§22.4). **The core keeps no log yet**, so there is no log to export and no log detail to set; neither is offered until there is. Storage used by caches and trash: later |
| Welcome | Three steps on first launch (§22.3). The third, *Your files*, has Use All of iCloud Drive and Use All of On My iPhone (§8.1), one tap each and neither needed; the step stays, so both can be taken, and Skip for Now becomes Continue |
| Lock | Shown when the app lock applies |
| Help | The built-in manual (§22.5), with search. About, with version, build and licences |

**The next file (on Android after 0.10.0, on iPhone and iPad after 0.12.0).** A swipe goes to the next file in the order of the folder, over every file Ferry can show and past none; under the name, or at the foot, stands which of how many it is. The files are those of the folder as it was last listed, with its order and its hidden files as it shows them, so no server is asked, and it is the same from a folder, a favorite, Recents, Continue Reading or a search, and after the app was ended. A picture that was made larger is moved about by the finger, and a swipe goes on only from its edge. A film or a sound begins when its page has come to rest, so only one plays. A long press on a file in Favorites or Recents has Show in Folder.

| On iPhone and iPad | |
|---|---|
| Passed over | Folders, a damaged file, one that is not on this device, a zip; and what the editor shows (text, source code, Markdown, HTML, an SVG), which opens by itself. So it is from the folder too |
| The folder was never listed, or not since the file came | On this device or in iCloud Drive it is read now. On a server it is not asked about: the file opens alone |
| In an unlocked vault, whose lists are kept nowhere for longer than a minute | The vault may have to be asked for the list |
| The list takes longer than a second | The file opens alone. The list is read while the file is asked for, so a file is not held up by it otherwise |
| The file is gone | It says so, and offers to remove the row from Recents or Favorites |
| It is in a locked vault, or the server does not answer | It says so, with the next step: unlock, sign in, try again |
| Text that is not saved is open in that pane | It is asked about first |
| A zip among the favorites | Opens as a folder, as from its folder |

**Show in Folder, on iPhone and iPad (after 0.12.0).** On a file in Recents, Continue Reading and Favorites, and on a search hit, by a long press. It opens the folder in the same pane, scrolled to the file, in whichever view the folder has: however far down the file is, and with the hidden files shown on that screen if it is a hidden one (the location's switch stays as it is). The file is marked by a tinted ground and heavier letters until something is opened, and VoiceOver goes on from it. A slideshow comes to the picture; a file it does not show is shown in the list. A file that is no longer there is said so in a line. It is not offered for a file in a locked vault or in a location that is gone.

**New Sync, as built (after 0.4.0, D-19).** From "I want these two folders kept the same" to "it is syncing" is three taps on one screen: a place under *Sync this*, a place under *With this*, Start Syncing. From a folder's menu in Browse (**Sync This Folder…**, §17.1) the first is already given. Before, it was nine taps over five screens and ended at a plan to approve. Once something was chosen or typed, a swipe or a tap beside the sheet no longer closes it; Cancel does, and an untouched one still closes either way (after 0.8.0).

| Thing | Answer already given |
|---|---|
| Name | Made from the two folders: "Photos and NAS"; "Photos" when both are called that or the other is a private folder made for the sync |
| Mode | Two-way |
| When | When Ferry opens and when files change, and whenever it is started by hand. No schedule. The app's conditions |
| Review the first run | Off (§6.10) |

- **Tapping a place takes all of it.** A second button on its row goes inside, for a folder further down, with the picker's own New Folder.
- **A chosen side folds to one row** with Change. A second target is Add Another Folder….
- **Options** is one pushed screen: name, mode, when, and every option the sync's Edit screen has, the first-run switch among them.
- **Skip Folders…** is one pushed screen, and optional: the folders inside the first folder, each with a switch, all on, and a folder deeper down by opening the one above it. One switched off is skipped from the start (§6.15). One that has a `.syncignore` skipping it already is shown off. Nothing is written before Start Syncing.
- **Start Syncing saves the sync, closes the sheet, shows the sync's own screen and starts the run**, so the run is seen from its first moment. If the run stops to ask, its plan is shown at once, with the reason in words and numbers (§6.9).
- An overlap that cannot be (a folder with itself) is said under the second side and Start is unavailable.

**One tap (after 0.4.0).** A folder's menu in Browse, both the "…" menu of the folder on screen and a long press on a folder's row, syncs that folder with no form at all when Ferry already knows where this person syncs to.

| The folder | The menu offers | One tap |
|---|---|---|
| Is a side of a sync | **Sync Now**, with how the sync stands beneath it (*Up to date · 5 minutes ago*, *Needs approval*); **Stop** while it runs. Then **Sync to Another Folder…** | Runs the sync from where the person is. Only a run that stops to ask takes them to its question |
| Is inside a side of a sync | **Sync Now**, *Part of "‹sync›"* | Runs that sync |
| Is on a server, and Ferry's own folder is a location | **Sync to Ferry on My iPhone** (or iPad), then **Sync to Another Folder…** | Makes the sync and starts it |
| Is on this device, and a destination is known | **Sync to ‹destination›**, then **Sync to Another Folder…** | Makes the sync and starts it |
| Anything else that can be a side | **Sync This Folder…** | New Sync with this side filled in (above): two more taps |
| Cannot be a side | The reason, in the item's place, unavailable: a locked vault, a folder Ferry keeps for itself (`.ferry`), a folder that already holds another sync's side (§6.12) | Nothing |

- **The destination** is a place and a folder in it: the one chosen in Settings › One-Tap Sync ("Where “Sync to …” Goes"), or, with nothing chosen there, where the last sync made in New Sync went (its second folder's place and the folder that holds it). A folder on a server always comes down to Ferry's own folder, which the Files app shows (§19.6). A vault's inside is never sent anywhere by one tap.
- **The other side is `‹destination›/‹this folder's name›`**: made if it is not there, used if it is. The sync is two-way, runs when Ferry opens and when files change, and is named after the folder.
- **One tap never starts a dangerous run.** A folder of that name that already holds different files, or files with nothing in common, is exactly the case the first-run rule asks about (§6.10): the run stops before changing anything and its question is shown. One tap is refused, and New Sync offered instead, where the result would put a folder into itself, or into or over another sync's side.
- **What it did is said at the foot of the screen**: *Syncing Photos to NAS › Photos*, with **Options** (the sync's settings) and **Cancel**, for eight seconds. Cancel stops the run and removes the sync it just made; what was already copied stays where it is, and the notice says so.
- Command R runs the sync that carries the folder on screen (§22.8).
- Taps from "this folder" to "it is syncing": nine in 0.4.0 (five screens, ending at a plan to approve), three in New Sync, two from a folder's menu with nothing known, **one** with a destination known.

**A computer over SSH, on iPhone and iPad (§8.12).** *Add Location › Computer over SSH* asks for three things: address, user name, and a password or a key. What is typed after `ssh` works as the address too (`sam@nas.local:2222`, `ssh://…`, `ssh -p 2222 sam@nas.local`): what it says besides the host goes into the fields it belongs in when the field is left, and a password in it is refused. Under **Options**: port, away address, where it begins (the home folder, the whole computer, another folder), and what the terminal uses (Automatic, mosh, tmux, a plain shell). Computers that announce SSH on the network are offered like file servers; one that offers both has a row for each, saying which it is.

- **The fingerprint comes first.** Before a name or a password is sent, Ferry shows which computer answered, in words for somebody who never saw a fingerprint, with the line to type on that computer to compare. Connect goes on with what was asked for: after Add, the location is added with no second tap.
- **Another fingerprint than before** stops everything. The sheet shows both, names the harmless reasons (its system was installed anew; the address now belongs to another computer) and the other one, and Connect stays unavailable until *I know why it changed* is switched on. Wherever it is met (a folder, a terminal, the connection's screen) the way there is **Compare Fingerprints…**, never Sign In.
- **Keys.** Make a New Key; Choose a Key File; Paste, with the system's own button, which reads the clipboard only when it is tapped. A passphrase is asked for when there is one, and not kept. The public half can be copied and shared at any time, and **Copy the Line That Adds It** gives one line to paste into a terminal on a Mac or a Linux computer. The private half is never shown. The public half of a key given by mistake is named as that.
- **A terminal and no files.** When the computer takes the sign-in and gives no files, the form says so, with what to switch on, and offers **Add It for the Terminal**. Its folder then says the same and leads on with **Open Terminal**.

**The terminal, on iPhone and iPad (§8.12).**

| Thing | What it does |
|---|---|
| Opening | **Open Terminal** in a location's menu, **Open Terminal Here** in a folder's "…" menu: only on a computer over SSH. It opens in the pane the person is in, over the folder, so a folder and a terminal, or two terminals, stand side by side |
| Going back | Leaves it running. Open Terminal leads back to it; New Terminal, in its menu, begins another, and the menu lists the others that run. Close Terminal asks once while it is connected, for what runs in it ends. Over tmux the menu says what really happens instead: Leave It Running, with no question, and End Session…, which asks |
| Keys | A row under the terminal, in each pane its own: esc, tab, ctrl, the arrows, and <code>&#124;</code> `~` `/` `-`. Ctrl is for the next key; two taps lock it. An arrow repeats while it is held. Show Keys in the menu hides the row, for a hardware keyboard, which has Control, Option as Meta and the arrows itself |
| Text | As large as the system's footnotes until it is pinched or changed in the menu, 7 to 32 points, one size for all terminals. Two sets of colors, for light and dark, each readable on its background |
| Pasting | Several lines are shown before they are sent, unless the program asked to be told of pasted text. One line is sent without its line end, so that nothing runs by itself |
| Links | Opened after asking, with the whole address: `http`, `https` and `mailto`, and nothing else |
| The clipboard | A program on the computer can neither read it nor change it: a wish to change it (OSC 52) is asked about, and a refusal holds for that terminal |
| Title | The one the program sets, cut to one plain line of 80 letters; until then the location's name |
| The end | The screen stays and can be read and copied. Under it stands why, in words, and **Connect Again**, which goes on below what was there |
| Leaving Ferry | iOS stops an app, and with it its SSH connections, soon after it is left. Ferry asks for the short time iOS gives. Over tmux and mosh the terminal goes on when Ferry is back, with no tap. Over SSH alone it says that it ended, and the first time, where the computer has no tmux, what tmux would do |
| What carries it | In small letters under the title: `SSH`, `mosh`, or `tmux · ` and the session's name. Why it is not mosh or tmux is a quiet line that a tap takes away: on Automatic once for a connection, and again only when the reason is another; where mosh or tmux was chosen, each time |
| tmux | In the terminal's menu: **Sessions…** (the sessions, when each was last used, which are open elsewhere; a tap shows one here, a swipe ends it after asking), **New Session**, **Fit to This Screen** where a session has the size of another screen, **Leave It Running**, **End Session…**. A finger, a trackpad and VoiceOver's three fingers scroll back in tmux. While the line is down, a quiet line says that Ferry connects again and that what runs there goes on; when it has stopped trying, **Connect Now** is beside it |
| mosh | When nothing is heard from the computer: one quiet line, "No word from the computer for 12 seconds", and the session goes on. There is no scrolling back: mosh sends the screen and not what went before it |
| Privacy | Nothing typed or shown is logged, kept, or part of what a window remembers. App Lock covers it like everything else, in the app switcher too, and behind the lock no key reaches the computer |
| VoiceOver | The screen is one element whose value is its text; what a command prints is spoken once it is quiet |

### 16.3 Sync status as shown

A sync shows one of these, **never a bare failure for something that is only waiting**.

| Status | Meaning |
|---|---|
| Up to date | The last run finished and nothing has been reported since |
| Syncing | A run is in progress |
| Done, with problems | Finished, with skipped or failed files listed under Problems |
| Waiting | A condition is not met. The condition is named: Wi-Fi, power, Tailscale, the server, a locked vault, a vault unlocked to skip unreadable entries (§10.4) |
| Needs approval | A guard stopped the run. The plan is ready to review |
| Overdue | A scheduled run has been owed for longer than its margin (§5.7). Shown with Sync Now, and with what it waits for when that is known |
| Failed | The run could not proceed: sign-in rejected, store full, or an internal error |

Every sync also carries a small label, "Syncs in background" or "Syncs when open", so the difference is never a surprise (§19.6).

**What a waiting run carries.** The reason is a code in the run's detail, and in the detail of each pair that waits, and the words are made from it:

| Detail | Waiting for | Shown as |
|---|---|---|
| `offline` | Any network | Waiting for a network |
| `not_on_wifi` | Wi-Fi, when the sync's conditions ask for it | Waiting for Wi-Fi |
| `wrong_wifi` | One of the sync's named networks. A network whose name cannot be read is not one of them | Waiting for one of its Wi-Fi networks |
| `not_charging` | Power | Waiting for power |
| `no_tailscale` | Tailscale | Waiting for Tailscale |
| `low_power` | Low Power Mode to end | Waiting for Low Power Mode to end |
| `out_of_time` | The system to give Ferry time again: the run was cut off at a background deadline (§15.4) and carries on at the next wake | Paused, continues later |
| `unreachable:hub`, `unreachable:target` | A side that does not answer | Waiting for the server to answer |
| `tailscale_off:hub`, `tailscale_off:target` | Tailscale to be connected: the side's server is reached over the tailnet, and Tailscale is off (§8.8). Known without trying the server | Tailscale is off, with a button that opens Tailscale |
| `locked:hub`, `locked:target` | A vault to be unlocked (§6.18) | Waiting for "Papers" to be unlocked, with Unlock on the row and on the sync's screen |
| `locked.skipping_unreadable:hub`, `locked.skipping_unreadable:target` | A vault to be unlocked the ordinary way: it is unlocked, to skip the entries it cannot read, and no sync runs through it (§10.4, §6.20 rule 24) | Waiting for a vault to be unlocked without skipping; the sync's screen offers Unlock “Papers” Without Skipping, which is the ordinary unlock |

The first six are conditions known before a run starts (§5.4), and the first that is unmet is the one named. The others are found by opening each side, and name the side after a colon. A code is read from its first part, so whatever knows only `locked` shows a vault to unlock, which is right for the last row too; the finer reason is what lets the words say that the vault is open and why the sync still waits. `VaultStatus.skipping_unreadable` says the same of the vault itself, and the vault's row reads "Unlocked, skipping damaged files". `error_words` (ARCHITECTURE §5.1.1) has a sentence for the last three, side included, which the command-line tool prints under the code (§24.6); it has none for the six conditions, whose words are the app's.

**As built in phase 2**, the app shows Up to date, Syncing, Done, with problems, Waiting, Needs approval and Failed from this table (Failed under the words "Could not run"), and three more that the table does not have: *Not run yet* for a sync with no run, *Stopped* for a run the user stopped, and *Off* for a sync that is switched off. Overdue is not shown: nothing runs a sync while Ferry is closed, so nothing can be late (phase 3). For the same reason no sync is labelled "Syncs in background" yet. The label reads "Syncs when open" for a sync with the on-open trigger, "Runs on a schedule" for one with only a schedule, which the command-line tool alone can set and which runs when it falls due while Ferry is open, and "Runs when you start it" otherwise. The app never unlocks a vault to skip unreadable entries (it always passes `skip_unreadable: false`), so in the app the last row can only be met when something else unlocked the vault that way; its words and its button are tested as words and have not been used against such a vault.

**As built in phase 3 (iOS).** The row is made from the core's standing (§5.8), not from the last run alone. *Overdue* is shown, with Sync Now on the row and on the sync's screen, and with what the sync waits for when the core knows; with nothing to blame the sync's screen says that iOS has not given Ferry time, and what makes that likelier (leaving Ferry in the app switcher, Background App Refresh, power overnight, a Shortcuts automation). A sync that is owed a run and not yet late reads *Due*. Three more reasons a sync waits have words: `handed_over` ("iOS is finishing its transfers"), `retry_later` ("Waiting to try again", with the time) and `foreground_only` (with the core's reason). The label is now one of: *Syncs in background* (a schedule, on-change or the Shortcuts trigger, and the core says the sync can run in the background), *Syncs when open* (the same triggers on a sync the core says cannot, or on-open alone), and *Runs when you start it*. The sync's screen has a section that says when it runs, when its schedule next asks for a run ("Due" for a time not in the future), and under which conditions.

### 16.4 States every list handles

| State | Shows |
|---|---|
| Loading | The last known contents at once, from the listing cache, with a progress mark. A blank spinner only when nothing is cached |
| Empty | One line saying what belongs here and one button that adds it |
| Offline | The cached contents, dimmed, with a banner naming the reason: no network, Tailscale off, server not answering |
| Needs sign-in | The connection's name and a Sign In button |
| Locked vault | An Unlock button |
| Error | What failed, on which item, and what to do next. The error code is under Details |


**On Android (0.12.0).** The banner of an offline folder gives the reason in the words a failure has everywhere, then *Showing what was here last time.*, and Try Again; where the sign-in was refused, Sign In is in it too. It stands over the list and does not scroll away. A place that takes no writes offers no New Folder, New File or Add Files. What a folder adds up to is one line under the list: *12 items · 2 hidden · 4.3 GB available · Read-only*. The room left is asked for when the folder opens and when it is refreshed, and never waited for.
### 16.5 Places left out of Browse

A location is a folder on a store, and some locations exist only because something else needed one. Listing them beside the places a person added makes the list longer and says the same thing twice, so two kinds are left out:

| Left out | From | Who knows | Why |
|---|---|---|---|
| A folder that is a side of a sync | Every list of places: Browse, the destination picker, the sync folder picker, Locations in Settings. Always | The core. `add_sync_folder` makes the location, marks it `hidden`, records the location and path it stands for, and removes it when no sync uses it | The folder is already reached through the location it is in. It is not a place of its own |
| The location holding a vault's encrypted files | Browse, the destination picker and the sync folder picker, while the vault exists | The app, which notes the locations New Vault made (`app.vault_storage_locations`) and never guesses from a name or a path | Its contents are ciphertext. The vault itself is the place to open (§10.5). The folder is still reachable through the location it is inside, where it looks like what it is |

In the sync folder picker a vault that is unlocked opens like any place: all of it can be a side, and so can a folder inside it.

A hidden location is never shown by its own name. Wherever a sync's side is named, it is named as what it stands for: the location, then the path, as in "NAS › Photos/2026". A file opened from such a side, a conflict's version for instance, says the same.

**Show Vaults' Encrypted Files**, in Settings › Files and Transfers, lists the locations that hold vaults' encrypted files. It is off by default. It does not list the folders of syncs: there is nothing to do with one that the location it is in does not offer.

Locations in Settings shows every location that is not hidden, vault storage included, because that is where a location is renamed and removed.

---

## 17. File actions, marks and views

### 17.1 Actions

Actions appear in three places with the same names: a long-press menu, the selection toolbar, and on iPad the keyboard and pointer menus.

**A long press never also opens the row (after 0.8.0).** On a row that opens with a tap and has a menu, a finger that was down for half a second or longer, or one the menu took, opens nothing, however late a busy device hears of it and however late the row acts on it. What counts is the touch's own times, and no limit by the clock: what a long press set off is refused until another touch, or until the app has come round to new work twenty times; after a scroll, for 0.35 s at most. Only the finger's own doing is refused: a pointer's click, a key, VoiceOver, Switch Control, Voice Control and Full Keyboard Access open the row at once, however soon after a finger. iOS does not tell an app how long its own menus wait: with Settings › Accessibility › Touch › Haptic Touch at Slow, a press longer than half a second and shorter than that wait does nothing.

| Action | Applies to | Note |
|---|---|---|
| Open | Files | In Ferry's viewer or editor |
| Open In, Share | Files | Hands the file to another app. Device files open in place, so the other app's edits come back and sync |
| Copy, Move | Any selection | A folder picker that opens in the folder the selection is in, with the folders above it behind Back. **Locations**, in its bar, goes in one tap to the list: favorite folders, then recent folders, then every location. Something shared to Ferry from outside starts at the list |
| Rename, Duplicate | One item | |
| Delete | Any selection | Confirms with the count |
| New Folder, New File | A folder | New File offers text, Markdown and HTML |
| Compress, Extract | Selection; zip files | |
| Open Terminal · Open Terminal Here | A location, and a folder, on a computer over SSH | A terminal on that computer, in the same pane (§16.2). Not offered anywhere else, nor in a vault |
| Get Info | One item | Size, dates, kind, full path with copy, sync state, and a checksum on request |
| Add to Favorites | Folders and files | |
| Mirror to On My iPhone… (or iPad) | Remote folders | Creates a mirror sync to the device with default triggers and conditions, and asks one question: where to put it |
| Sync Now · Stop | A folder a sync carries | Runs that sync, or stops it; says how the sync stands (§16.2, One tap) |
| Sync to ‹destination› | A folder no sync carries, when where to is known | Makes a sync with a folder of the same name there and starts it: one tap (§16.2) |
| Sync This Folder… · Sync to Another Folder… | Any folder | New Sync (§16.2) with this folder as its first side: the other side and Start are all that is left. Through 0.4.0 this was Keep in Sync and was offered for remote folders only |
| Don't Sync This | Items inside a sync | On a folder: one tap. It writes the file of §6.15 on the side being browsed, keeps the copies, and says so in a line with **Undo** and **Remove Copies**. It asks first only when the folder is in several syncs and the answer would differ. On a file: excludes it, and asks whether to remove or keep the copies, with the space removing would free |
| Sync This Again | Excluded items, skipped folders | Deletes the file that skips the folder, or includes the item again |
| Share on Network | Folders and files | Creates a web share |
| Download Now, Remove Download | iCloud items | |
| Copy Link | Any item | A Ferry link to the item (§21.3) |
| Show in Files | A folder or file the Files app shows: in Ferry's own folder or its iCloud folder | Opens the Files app at Ferry's folder (§19.6). Not offered for a private folder, a vault or a server. Also on a location's row, a sync's place and in Get Info |

### 17.2 Marks on a file

Each has a symbol and a spoken label; **none relies on colour alone**.

| Mark | Meaning |
|---|---|
| Synced | Matches the other side as of the last run |
| Waiting to upload, waiting to download | Changed, not yet synced |
| Conflict | Has an open conflict |
| Not on this device | An excluded item, shown as a placeholder. Opening it goes to the source |
| Kept, not syncing | Excluded, with the copy kept |
| Skipped | Sync cannot handle it; the reason is under Problems |
| In iCloud and not downloaded; downloading, with the percentage; download failed; not uploaded yet; uploading, with the percentage; upload failed | iCloud's own state (§8.2), shown beside any sync mark. A file that is on the device and that iCloud has wears none. Each is a symbol with a spoken label, and Get Info says the same in words, with iCloud's own reason for a failure |
| Changed, new, conflicted | Git state, inside a repository |

**Where the sync marks come from.** Every row of a folder that is a side of a sync, or is inside one, carries its mark when it is listed; the hub's rows as well as a target's. *Synced* and *waiting to upload* are read from what the last run recorded about the file (its size, time and version), so they cost no request to any store and are the same offline: a file as the last run left it is synced; one that has changed since, or that no run has seen, is waiting. In the target of a mirror a changed file is *waiting to download*, since the hub's copy will replace it, and a file only the target has gets no mark, since a mirror leaves it alone. A file the sync's filter leaves out is *skipped*. *Conflict*, the placeholders and *kept, not syncing* come from comparing the two sides (§6.16). What a mark cannot say without a run is that the other side changed. With several targets a hub's row shows the most urgent mark any of them gives.

Whether a row is a favourite is likewise on the row, so its menu can say Remove from Favorites.

### 17.3 Placeholders in Browse

Inside a sync's target folder, excluded items sit in their normal place in the list, dimmed and marked Not on This Device. A folder placeholder opens into the source location at the same path. The path bar then shows the source's name with a marker, and going back returns to where the user was. A file placeholder opens from the source. **The user is never told to go and find the file somewhere else.**

### 17.4 Views, sorting and search

| View | Shows | Best for |
|---|---|---|
| List | Name, size, date, sync mark; sortable | Default everywhere |
| Icons | Thumbnail grid, three sizes | Photos and scans |
| Tree | Folders expand in place; columns on iPad | Projects and repositories |
| Slideshow | Full-screen swipe through media | Photo folders |
| Two panes | Two whole Ferrys in one window, a folder in each or anything else; drag between them (§16.1) | Moving files between locations |

- The view is remembered for each folder, with a default in Settings.
- **Sorting:** by name, date, size or kind, ascending or descending, folders first by default. Remembered with the view.
- **Hidden files:** names beginning with a dot, and files flagged hidden or system on SMB. Shown dimmed. One switch in the view menu, remembered for each location, with the default (on) in Settings.
- **Extensions are always shown.**
- **Search** covers names under the current folder and streams results as they are found.
- **Tree.** A folder is listed only when it is opened, 200 entries at a time with a Show More row, so the cost of a tree is the part on screen. Everything inside is sorted, and its hidden files shown, as the folder on screen is. Select chooses among the top rows only; a row at any depth has the same actions by long press as in a list. A folder that cannot be listed says so in its place, with Try Again, and the rest of the tree stands.
- **Slideshow.** Pictures and films only; the screen says how many other files the folder holds. Swipe, or let it play: a picture stays for 2, 4, 8 or 15 seconds (4 unless changed; one setting for the app), a film plays to its end and then the next begins, and after the last comes the first. Full Screen hides everything but the picture and a tap brings the controls back. The device does not sleep while it plays.

**On Android (2027-01-01).** The same Tree and Slideshow, with the pace as the same one setting (`app.slideshow.seconds`). A picture's time counts from when it is on the screen, not from when it was asked for, and only the next picture is fetched ahead, only while it plays. A film that cannot be played is passed after the same time. A slideshow closes when its vault locks.

### 17.5 Ferry's own files in a synced folder

**No name Ferry writes into a person's folder says which app wrote it** (decided 2026-12-28): a folder on a server is not marked as one this app is used with. The names are `.sync-trash`, `.syncignore`, `.<name>.~tmp-<id>`, `.<name>.~old-<id>` and `.~probe-<id>`, defined in one place in the core (`ferry_store::own`). A sync writes nothing to say which folder is which (§6.19).

The top folder of a side of a sync may hold `.sync-trash`, where the sync's runs put what they replace and remove (§6.8). To a listing it is an ordinary hidden folder, and hidden files are shown by default (§17.4). A folder of that name that a person made themselves, in a folder a sync then uses, is not taken over: a run adds its dated folders beside what is there, and Trash lists, restores and empties only what the database recorded, so nothing of the person's in it is ever removed. It is, like every `.sync-trash`, never synced.

- **It is not shown in a folder's list**, whatever the hidden-files switch says. The core does not leave them out of a listing: it marks the row (`BrowseItem.is_ferry_internal`) and the app leaves it out, so a count, a search or a tool that wants them can still have them. **A search hit is marked exactly as its row is in its own folder**: Ferry's own, the sync mark, the favourite flag and damaged, so a search with hidden files included marks a trash and everything in it, and the app leaves them out by the one test it uses for a folder. When hidden files are not shown, a page also says how many of the rows it left out are Ferry's own (`hidden_ferry_own`), so "3 hidden" need not count them. The mark is on `.sync-trash` at the top of a side, and on everything inside it, whether the folder is reached as the side or through the place it is in (§6.21).
- **The file actions cannot change it.** Deleting, renaming, moving, writing over, saving to, or copying, importing or making anything into one is refused before anything is done, with `Conflict`, code `files.ferry-own`: by the queue's calls and by the calls that act at once. A duplicate is a copy made beside the original, so nothing in a trash can be duplicated; a zip is not made in a trash; and nothing is extracted into a trash, nor an archive with a `.sync-trash` at its top into the top of a side. As with a copy, the check is of the destination folder and of the names that land at its top, before the job starts; an archive or a copied folder that carries such a name deeper down, into a folder above a side, is not looked into. The built-in server only reads (§9.5), which is allowed; when shares that accept writes are built (§12) their routes take this rule. Emptying the trash by hand would leave the sync's Trash screen listing what is no longer there. What a run trashed is looked at, restored and emptied from the sync's Trash (§6.8). Reading one is allowed.
- **Only while a sync uses the folder.** When the sync or the target is removed, its trash is what it looks like: files a person may want to look into and delete. It is then listed unmarked, as a hidden folder, and deleted like any other.
- **A folder that contains a side** can be deleted, renamed or moved as a whole, as it always could; the sync then finds its folder gone and stops at its guards (§6.19).
- **`.syncignore` is the user's file** (§6.10), not Ferry's: it is listed, edited and deleted like any other.
- **The names of a write in progress are never listed**, as §9.7 says: `.<name>.~tmp-<id>`, which holds a file while it is written, and `.<name>.~old-<id>`, which holds the file a replace is about to remove. They are left out of every folder's list and of search, whatever the hidden-files switch says, and neither is ever synced (§6.14): the queue, the listings, search and the engine go by one definition of the two names. A `.~old-` file left by a replace that was cut off between its two renames may be the only copy of what was being replaced, so a run never carries it to the other side as a new file, never deletes it, and, unlike an old `.~tmp-` file, never cleans it away. They exist only while the work that made them runs. One left behind when that work was cut off is still not listed, and nobody has to find it and delete it: a `.~old-` file is put back under its own name, or removed if that name is taken, the next time its folder is listed while no job is at work; a `.~tmp-` file is removed by the job when it is resumed, by a sync's next run once it is 24 hours old (§6.6), or when its folder is listed once it is a day old and no job is at work (§9.7).
- **A probe's scratch folder is an ordinary hidden folder.** `.~probe-<id>`, at the top of a location while it is probed (ARCHITECTURE §6.3), is removed by the probe; so is `ferry-conformance-<id>`, which only the test suite makes. Neither is ever synced (§6.14). One left behind by a crash is listed like any other folder and can be deleted. The probe's test file holds the five bytes `probe`.

### 17.6 What follows an item

Some things are kept of a file or folder by its path: a favorite, a place in Recents, and where a PDF was left with its bookmarks (§22.10). They belong to the item, not to the path.

- **A rename or a move made in Ferry takes them along**, into another folder or another location, of a folder with everything below it. By whole names: "Notes" does not take "Notes 2". A favorite that bears its item's name bears the new one, and keeps its place in the list.
- **Of an item that was replaced** by the one moved, nothing is mixed in.
- **Into a vault nothing follows**, since its names are not written down (§10.5): the favorite is gone. A place in Recents does not follow into a location left out of Recents.
- **A deletion takes them with it**, once the item is seen to be gone. A delete that failed leaves them.
- **A copy has none** of its own.
- Every list of favorites on screen is told at once, by the event that a change made by hand sends.
- What another app, another device or a sync renames is not followed: the path is then one that is not there.

---

## 18. Settings

Every setting lives in the core's database and travels in a configuration export. Per-sync, per-vault, per-share and per-repository options are edited on those items' own screens and start from the defaults here.

| Group | Setting | Default |
|---|---|---|
| General | Device name, used in conflict copies and commit messages | The device model; asked at first launch |
| Appearance | Theme | Follow the system |
| Appearance | Accent color | The system's |
| Appearance | Default view; icon size | List; medium |
| Appearance | Folders first | On |
| Appearance | Show hidden files | On |
| Appearance | Decorative Animations (§22.6) | On |
| Files and Transfers | Show Vaults' Encrypted Files (§16.5) | Off |
| Sync defaults | Mode for a new sync | Two-way |
| Sync defaults | Triggers for a new sync | Manual and on open |
| Sync defaults | Conditions | Wi-Fi only |
| Sync defaults | Conflict rule | Keep both versions |
| Sync defaults | Trash kept for | 30 days |
| Sync defaults | Mass-change guard | 25% |
| Sync defaults | Size limit on mobile data | Off |
| Sync defaults | Leave synced copies out of the device backup | On |
| Sync defaults | Tell me when a scheduled sync is overdue | On |
| Notifications | A run needs approval; a conflict was raised; a run failed or a connection needs sign-in; a sync is waiting for a locked vault | On, each (`notify.needs_approval`, `notify.conflict`, `notify.run_failed`, `notify.locked_vault`) |
| Notifications | A run finished normally | Off (`notify.run_finished`) |
| Transfers | Files at once in a transfer (§9.7) | 4 on Wi-Fi, 2 on mobile data |
| Transfers | Ask before large transfers on mobile data | Above 100 MB |
| Security | App Lock; lock after | Off; immediately |
| Security | App Lock fallback: device passcode or a PIN | Device passcode |
| Security | Lock vaults after | 10 minutes |
| Recents | Keep recents; how many. Off, nothing is listed: what was noted before is hidden, not erased | On; 20 files and 10 folders |
| Recents | Locations left out | None. Vaults are always left out |
| Reading | The layout a PDF not read before opens in: the one last chosen (`reading.layout`). Not on the Settings screen | Continuous Scroll |
| Reading | The paper of PDFs: White, Sepia, Gray, Black, Automatic (`reading.paper`: `white`, `sepia`, `gray`, `black`, `auto`), chosen in the reader | White |
| Reading | Tap the Edges to Turn (`reading.tap_edges`); Text Size of Show as Text in percent (`reading.text_size`, 60 to 300); the speed of Scroll by Itself, in thousandths of the pane's height a second (`reading.scroll_speed`, 5 to 200); the speed of Read Aloud in percent (`reading.speech_rate`, 50 to 200). All chosen in the reader | On; 100; 30; 100 |
| Files and transfers | Continue Reading (`reading.continue`), under Keep recents and only with it | On |
| Backup | Include Passwords (`app.backup.passwords`); Protect with a Passphrase (`app.backup.protect`) (§13.3). The folder is kept on the device alone | On; on |
| Terminal | Text size; Show Keys. Both chosen in the terminal, and kept on the device alone: they are not in a configuration export | The system's; on |
| Thumbnails | Remote thumbnails | On Wi-Fi only |
| Thumbnails | Cache size | 500 MB |
| Sharing | Port; HTTPS; plain HTTP | 8443; on; off |
| Sharing | Networks | Local network and Tailscale |
| Sharing | Stop when idle for | 60 minutes |
| Sharing | Upload size limit | 2 GB |
| Git | Author name and email; commit message | From the GitHub account; `Update from {device}: {count} files` |
| Accounts | Google client ID; GitHub sign-in | Empty |
| Automation | Let other apps start syncs (Android) | Off |
| Updates | Check GitHub for a new version (Android) | Off |
| Diagnostics | Log detail | Normal. Detailed adds the path of each file a sync touches, outside a vault only (§14.6) |

A new sync made with Mirror to On My iPhone… uses mirror mode with the same default triggers and conditions.

---

## 19. iOS and iPadOS project

Platform requirements in this section were checked against Apple's documentation on 2026-12-22. The deployment target is iOS and iPadOS 27.0 (D-14).

### 19.1 Targets

| Target | Kind | Links the core | Phase |
|---|---|---|---|
| Ferry | The app, for iPhone and iPad | Yes | 2 |
| FerryShare | Share extension | No | 3 |
| FerryWidgets | Widgets and the Live Activity | No | 3 for the Live Activity, 6 for widgets |
| Files app location | File Provider extension | Yes | Later |

**The extensions do not link the core.** An extension is a separate program with a small memory allowance, and a copy of the core would be built into each one.

- **The share extension** copies what it is given into an inbox folder in the app group container and records where the user wants it. Ferry files it on next launch or background wake. The rules are in §21.6.
- **Widgets** read a small status file that the app writes to the app group container after every run.
  As built in phase 3 the target holds the Live Activity alone (§21.5) and reads no file: the app gives the activity its state. Its bundle identifier is `com.roadwaffle.ferry.widgets`.
- **The database stays in the app's own Application Support folder.** Extensions never open it, because iOS ends an app that is suspended while holding a lock on a file in a shared container.

### 19.2 Declarations

| Key or capability | Why |
|---|---|
| Local network usage description, and the Bonjour service types Ferry browses and announces | SMB discovery and the built-in server |
| Face ID usage description | App lock and vault unlock |
| Location when-in-use description | Reading the Wi-Fi name, for the named-network condition only |
| Camera usage description | Scanning the QR code of a Google client ID (§8.5), and when moving to another phone |
| Background modes: fetch and processing; the permitted task identifiers | Scheduled sync |
| Background mode: audio | Read Aloud only (§22.10): it goes on with the screen locked. Ferry's own player pauses when Ferry is left, but for a film in picture in picture (§22.1). Nothing ever plays silence to stay alive |
| File sharing enabled, and open documents in place | Ferry's folders appear in the Files app |
| Document types: any file and folder | Ferry appears under Open In. Today two types, each as an alternate handler: a property list, the file Google offers for a client ID (§8.5), and a file ending in `.age`, a backup with a passphrase (§13.3) |
| An imported type for a file ending in `.age` | Opening a backup with a passphrase shows what it holds (§13.3) |
| A link scheme, `ferry` | Links into the app |
| The export-compliance key | §19.7 |
| The iCloud container, declared public | Ferry's folder appears in iCloud Drive |
| Capability: App Groups | The share inbox and widget status |
| Capability: Keychain Sharing | Extensions never need secrets today; reserved for the Files app location |
| Capability: iCloud Documents | iCloud Drive |
| Capability: Access Wi-Fi Information | The Wi-Fi name |
| A privacy manifest in each target | The required-reason APIs Ferry uses: file timestamps, disk space, user defaults and, for libgit2, the system boot time (35F9.1). The share extension's names file timestamps alone, which is all its binary imports |
| An exported type for a drag of Ferry's own items, `com.roadwaffle.ferry.items` | Dragging files between panes and windows of Ferry (§17.4) |
| Home Screen quick actions: Syncs, Recents, Transfers | A long press on the app's icon goes straight to one of them |
| Multiple scenes | Several windows on iPad (§16.1) |
| In the share extension: the share-services extension point, with an activation rule that counts what it takes (files, pictures, films, text, web links); the export-compliance key; the app group | Save to Ferry (§21.6). The extension declares no network use, no Face ID and no Keychain group: it needs none |

Push notifications are not needed.

**Declared**, read from `apple/Ferry/Resources/Info.plist`, `Ferry.entitlements` and the two extensions' files on 2026-12-26: the local network description and the service types `_smb._tcp`, `_ssh._tcp` and `_sftp-ssh._tcp`; the Face ID description; the location when-in-use description (§19.3); the background modes `fetch` and `processing` and the three permitted task identifiers of §19.4; `NSSupportsLiveActivities`; the link scheme `ferry` (§21.3); file sharing and open in place; the export-compliance key; the public iCloud container; the capabilities App Groups, Keychain Sharing, iCloud Documents and Access Wi-Fi Information; the privacy manifest; the exported type `com.roadwaffle.ferry.items`; the three quick actions; several windows on iPad. In the widget extension: the WidgetKit extension point, the export-compliance key, the app group and a privacy manifest. The Shortcuts actions (§21.1) need no key: the build writes their description into the bundle (`Metadata.appintents`).

**Deliberately not declared.** Push (no `aps-environment`, no `remote-notification` mode): every notification and every Live Activity update is made on the device. Time Sensitive notifications. An always-location description. `LSApplicationQueriesSchemes`: Ferry opens `tailscale://` without asking first (§8.8).

**Added on 2026-12-27**, with the Google Drive wizard (§8.5): `NSCameraUsageDescription`, asked for when Scan a QR Code is pressed and not before; and `CFBundleDocumentTypes` with the single type `com.apple.property-list`, role Viewer, rank Alternate. A property list opened in Ferry is read for a client ID and for nothing else; one that holds none is said to hold none. No new link scheme (the `ferry` scheme gained a host, §21.3) and still no `LSApplicationQueriesSchemes`: the wizard opens Google's pages in the system browser without asking what is installed.

**Added on 2027-01-02**, with the backup (§13.3): the imported type `com.roadwaffle.ferry.age-file`, for the extension `age`, and a second document type for it, role Viewer, rank Alternate.

**Not declared yet**, because a usage description for something the app cannot yet do is a reason for review to reject it: document types for any file and folder.

### 19.3 Reading the Wi-Fi name

iOS gives an app the current network's name only if the app holds the Wi-Fi entitlement and the user has granted precise location. Ferry asks for location only when the user adds a named-network condition, and says why. Whether the name can be read during a background run is unconfirmed (⚠ V-09). The dependable alternative needs no permission at all: a Shortcuts automation that runs a sync when the phone joins a chosen network.

**As built (phase 3).** The permission is asked for on one screen only, the sync's list of named networks, from a button under words that say what it is for; adding a name by typing needs no permission. Ferry asks for location while in use, never always, and reads no position: it holds a location manager only to learn the answer. With permission refused, or Precise Location off, that screen and the sync's row say "Ferry cannot tell which Wi-Fi it is on"; the app reports the network as Wi-Fi with no name, and the core holds a sync with named networks as `wrong_wifi` (§16.3) rather than guess. The name is read when the network changes and before each wake.

### 19.4 Background work

| Mechanism | Identifier | Used for |
|---|---|---|
| Background refresh | `com.roadwaffle.ferry.refresh` | About 30 seconds: check change feeds, run small syncs |
| Background processing | `com.roadwaffle.ferry.sync` | Minutes, usually overnight on power: the scheduled runs. Requests network, and power when the sync asks for it |
| Continued processing | `com.roadwaffle.ferry.sync.now.<sync id>`, permitted as `com.roadwaffle.ferry.sync.now.*` | A run the user started carries on after leaving the app, with a Live Activity |
| System transfer session | One session, `com.roadwaffle.ferry.transfers` | S3 and Drive transfers that finish while Ferry is suspended |

On each wake the app asks the core what is due and runs it until the system's deadline. The core stops cleanly when told; the next wake continues from the journal.

The three task identifiers are registered once, before the app finishes launching, as iOS requires. What the app asks and when is §15.1; the handler of each is the one wake of §15.4. A continued processing request is submitted with the strategy that fails at once when iOS cannot start it now, since a queued one would start a run the person is no longer waiting for.

### 19.5 File protection

Ferry's database, logs and caches keep the system default, which makes them readable after the first unlock following a restart. Stricter protection would stop background sync on a locked phone. Secrets follow §14.2.

### 19.6 Where a sync can put files on iOS

An iPhone has no shared disk. An app can read and write its own storage at any time, including in the background. Anything outside it needs the user to pick the file or folder once, and the memory of that grant is less dependable. ARCHITECTURE §10 explains the platform; this is what follows for Ferry.

| Target | Shows in Files | Other apps edit in place | Unattended sync | Survives deleting Ferry | Use it for |
|---|---|---|---|---|---|
| In Ferry (its `Documents` folder) | Yes, under On My iPhone | Yes | Yes | No | The default for everything |
| Hidden from Other Apps (`Application Support`) | No | No | Yes | No | Decrypted vault contents and anything other apps should not see |
| Ferry's own iCloud folder | Yes | Yes | Yes | Yes | A copy that should also reach a Mac through iCloud |
| A picked folder in iCloud Drive | Yes | Yes | No, treated as foreground-only | Yes | The same, elsewhere in iCloud Drive |
| Another app's folder | Yes | Yes | No, treated as foreground-only | Yes | Feeding one app: notes into Obsidian, media into VLC |
| A USB drive | Yes | Not applicable | No, and picked again each time | Yes | One-off exports |

The target picker groups these into three plain choices, each with its consequence in one line:

- **In Ferry (recommended).** Syncs in the background. Visible in Files.
- **Hidden from other apps** (called Private in Ferry through 0.4.0). Syncs in the background. Not in the Files app, and no other app can open what is in it.
- **Another folder.** A picked folder in iCloud Drive or in another app. Syncs while Ferry is open. Ferry's own iCloud folder is the exception and can sync unattended.

A "Why?" link beside the picker opens a one-screen explanation.

**Visible is the default, hidden is the exception (2026-12-27, the owner's report resolved).** The owner's synced folder "says Private in Ferry", and a file put in Ferry's own folder did show in Files: nothing was misplaced, the choice was misread. So:

- New Sync, a folder's Sync menu and one-tap sync put the device side in `Documents`. The hidden place is one row under **More Choices on This Device**, named **Hidden from Other Apps**, with the line *Only Ferry can see these files. They are NOT in the Files app.* shown where it is chosen. Choosing it asks nothing more.
- A hidden location says *Hidden from other apps · not in Files* with the crossed-out eye at the top of its folders, in Get Info, on its screen in Settings and under it on a sync's screen. A visible one says *In the Files app: On My iPhone › Ferry › ‹folder›*.
- **Show in Files (Move to On My iPhone)**, in a hidden location's menu in Browse, on its screen and on the sync's screen, moves `Application Support/Private/‹name›` to `Documents/‹name›` (a rename on one volume; a free name, *‹name› 2*, on a clash), then gives the location its new path with `update_location_bookmark`. The location keeps its number, so every sync keeps what it knows: the next run is not a first run and, the files being the same, copies nothing (proved against the real core, `SyncsLiveTests.shownAndHidden`). It is refused while a sync that uses the location runs; if the core refuses the path the folder is put back. It ends by saying where the folder now is. **Hide from Other Apps** is the same move the other way, offered on a location that is a folder at the top of `Documents`. No core change was needed.

**The interface does not get in the way (the owner's rule, 2026-12-27).** Every action is where the person already is. An action that is offered is never then refused: it does the thing, with its consequences in one clear question, or it is shown unavailable with the reason beside it. Confirmation is for what is dangerous or cannot be undone. **Removing never dead-ends:** Remove is on a location's row in Browse (long press, swipe), in the folder menu at its top, and near the top of its screen in Settings; on a connection's and a vault's screen likewise. When syncs, vaults or other locations depend on what is removed, the one question names them (*2 syncs use it: Photos, Documents. They will be removed too.*), says once that no file is deleted anywhere, and its button says what it does (*Remove Location and 2 Syncs*). The app then removes dependents first: a running sync is stopped and waited for, syncs go with their trash kept, then vaults, then a sync's hidden folders, the location, and last the connection. Through 0.4.0 the core's `location.in-use` and `connection.in-use` refusals were shown as errors at the end of Settings › Locations › the location › Remove.

**A duplicate that already exists** (made through 0.4.0, the owner's own case): a picked-folder location whose path is, or is inside, the app's `Documents`. Nothing is rewritten without being asked. Wherever it is shown, on its own screen and under it on a sync's screen, a note says that it is Ferry's own folder added a second time and that as a picked folder it syncs only while Ferry is open, with one button: **Use Ferry on My iPhone Instead**. That gives each sync that used it the built-in location at the same folder (`update_sync`), then removes the duplicate. The core keeps what it knows of a pair by its two locations, so each such sync's next run is a first run: the folders hold what they held, so it matches everything, copies and deletes nothing, and asks only if they disagree (§6.10). Its line of where it is says the truth meanwhile: *In the Files app: On My iPhone › Ferry › …*.

**Where a location is on disk** is said on its screen in Settings and, without any name, on each device location's line of the diagnostic report: *in Ferry's own folder (the Files app shows it)*, *in Ferry's Application Support (hidden from the Files app)*, *in an app container's own folder that is not Ferry's present one*, *in the Files app's own storage, outside any app*, and whether the folder is there now. It is there so that an install whose files are not where the Files app looks can be told apart from one whose files are.

**Ferry's own folder, picked the long way round (after 0.4.0).** Add Location › A Folder from Files shows the system's picker, and the picker shows Ferry's folder under On My iPhone like any other app's. Picking it, or a folder inside it, adds nothing: a second location over it would be a picked folder, synced only while Ferry is open, over files Ferry can sync at any time. The path is compared with the app's own `Documents` (and with its iCloud folder, when that is a location), Ferry says in one line that the folder is already here as Ferry on My iPhone, and offers to show it there.

**"On this device" must never be ambiguous (2026-12-27).** The owner synced a folder to the phone, looked for it in another app, and it was not there. Ferry's own folder was checked on the iOS 27.3 simulator and is where this section says: the app's `Documents`, shown by the Files app as On My iPhone › Ferry (`UIFileSharingEnabled` and `LSSupportsOpeningDocumentsInPlace`), and a sync into it was found there by an interface test that drives the Files app (`FilesAppTests`). Exactly one choice Ferry offers for a device-side folder is outside `Documents`: **Private in Ferry**, in `Library/Application Support/Private/<name>`. In 0.4.0 it was the first row of the picker's "New on this device" group, described in six words, and there was no row at all for a *new* folder that other apps could see. So:

- **The folder other apps can see comes first.** New Sync's second list begins with **A New Folder in Ferry**: a folder made in `Documents`, named after the first folder (numbered if the name is taken), with its place in the Files app spelt out in the row. Private in Ferry follows it and says in its own row that it is not in the Files app and that other apps cannot open it.
- **Every folder says where it is.** A sync's screen has a line under each of its places; Get Info has "Where it is". The words, by kind: *In the Files app: On My iPhone › Ferry › Photos. Other apps can open and save here.* · *In the Files app: iCloud Drive › Ferry › …* · *Hidden from other apps. Only Ferry can see these files: they are not in the Files app.* · *A folder you chose from another app …* · *Inside a vault …*. The private one is drawn as a caution.
- **Show in Files** (§17.1) is offered for a folder the Files app shows, and for no other.
- **A sync that has copied nothing says so**: "Needs approval: nothing has been copied yet" on its row, "Nothing has been copied here yet" under its place. A first run parked for approval looked exactly like files gone missing.
- A private folder is not moved for the person: its sync would have to be told, and a mirror could not tell a move from a deletion. Help says how to bring one into view (a new sync into A New Folder in Ferry, or a copy in Browse).

| Limit of picked folders | What Ferry does |
|---|---|
| The user can revoke access in Settings | Every sync to a picked folder can fail at the first step. Ferry reports it and offers to pick again |
| Bookmarks to drives and mounted shares break once the volume is disconnected | Picked folders on USB drives and on shares mounted by Files are for one-off copies, not standing syncs |
| On iOS 26 the picker refuses folders on some Connect to Server shares | Ferry reaches SMB with its own client |
| The first listing of a newly picked folder can wrongly come back empty | The empty-side guard (§6.9) |
| No guarantee that bookmarks survive a restart or a system upgrade | Ferry checks each bookmark on launch and asks again when one has gone stale (⚠ V-05) |
| Nothing documents access to a picked folder while the device is locked or in the background | Syncs to picked folders are treated as foreground-only until testing on a device shows otherwise (⚠ V-05) |

Three more consequences:

- **Deleting Ferry deletes its mirrors.** The app says so at the moment a first sync is created. Two-way syncs are safe because the remote still has everything.
- **Decrypted vault files default to Hidden from Other Apps.** Plaintext from a vault should not be visible to every app with a file picker, or land in a device backup, unless the user chooses that.
- **Backups.** Everything in `Documents` and `Application Support` goes into the device's backup. Ferry marks synced mirrors as excluded from backup by default, since the remote already holds them, with a per-sync switch to include them. The flag can be cleared when a file is rewritten, so the engine sets it again after each write.

Dotfiles: an app sees them in its own storage, so Show Hidden Files is straightforward there. Behaviour inside picked folders owned by other apps needs a device test (⚠ V-18).

### 19.7 Export compliance

Every upload to Apple is an export from the United States, TestFlight included, and a build without an answer is held as missing compliance. Ferry ships standard algorithms that are not the operating system's own: AES, scrypt and TLS from Rust libraries.

- Each target's `Info.plist` sets `ITSAppUsesNonExemptEncryption` to `NO`.
- The basis: only standard, published algorithms, and no distribution on the App Store in France.
- **This must be revisited before any App Store release.**
- This reading comes from Apple's published guidance and is not legal advice.

### 19.8 What a release build is checked for

`make ios-release-check` builds the Release configuration for a device, unsigned, with warnings as errors, and then reads the built app. It fails unless all of this holds:

| Check | Why |
|---|---|
| The version is `VERSION` and the build number is the commit count | §24; a build number may never repeat |
| The Face ID and local-network descriptions are present, and `_smb._tcp`, `_ssh._tcp` and `_sftp-ssh._tcp` are among the Bonjour types | Without them the first use ends the app or finds nothing |
| `ITSAppUsesNonExemptEncryption` is present and `NO` | §19.7 |
| A launch screen, all four orientations on iPad, and an app icon | App Store validation refuses a build without them |
| The privacy manifest names a reason for each required-reason API the binary actually imports | Read from the binary with `nm`, not from memory |
| The share extension is in the bundle as `PlugIns/FerryShare.appex`, with the bundle identifier `com.roadwaffle.ferry.share`, the app's version and build, an activation rule that says what it takes (never `TRUEPREDICATE`), the export-compliance answer, and a privacy manifest that covers what its own binary imports; it does not link the core; both targets' entitlements name the app group | App Store Connect refuses an extension whose version differs from its app's, and review refuses one that claims every kind of content. Without the shared group the inbox the extension writes is one the app never reads |
| No launch argument of the test builds, no sample data, no test seed and no recording stand-in for the system (notifications, background tasks, Live Activities) is in the binary | The stand-in core, the pretend iCloud and everything that feeds them are compiled only into Debug |
| A background mode is declared only with the code that uses it in the binary | A mode with nothing behind it is refused by App Store review |
| The background modes are `fetch` and `processing`; the three task identifiers of §19.4 are permitted, and the binary names each | iOS refuses a request under an identifier that is not listed, and says so only when the request is made |
| The location when-in-use description is present, no always-location description is, and the app's entitlements name Access Wi-Fi Information | §19.3. Asking for location without the description ends the app |
| `NSSupportsLiveActivities` is `YES`; the link scheme `ferry` is declared; `Metadata.appintents` is in the bundle | The Live Activity, its tap, and Ferry's actions in Shortcuts |
| No push entitlement or mode, and no `LSApplicationQueriesSchemes` | §19.2: deliberately not declared |
| The camera description is present; the document types are the property list and the `.age` file alone, each as an alternate handler; the binary answers `ferry://google-client`; nothing in the binary has the shape of a Google client ID | §8.5. Scanning without the description ends the app; a document type Ferry cannot open is a reason for review to refuse it; and a client ID is never part of the app (D-10) |
| The widget extension is in the bundle as `PlugIns/FerryWidgets.appex`, with the bundle identifier `com.roadwaffle.ferry.widgets`, the app's version and build, the WidgetKit extension point, the export-compliance answer and a privacy manifest that covers what its binary imports; it does not link the core; its entitlements name the app group and no push | The same reasons as the share extension's |
| `NSUbiquitousContainers` names Ferry's iCloud container | Without it Ferry's folder does not show in the Files app or in iCloud Drive |
| `Acknowledgements.txt`, the notices of the editor's Swift packages, is in the bundle | Their licences require the notice wherever the binary goes |
| `CoreAcknowledgements.json`, the notices of the core's Rust crates, is in the bundle and whole: every crate has a licence text, no text is empty, no licence is of the GPL family, a crate that is always linked (`tokio`) is listed, and each crate under MPL-2.0 names where its source is | The same, for some 250 crates. The file is generated (`make ios-notices`, ARCHITECTURE §14) and not in git, so a build could be made without it; an empty or half-made one is as bad as none |

It does not sign, archive or upload. Signing and upload are `make ios-release` (ARCHITECTURE §12.2).

---

## 20. Android project

Platform requirements in this section were checked against Android's documentation on 2026-12-22. The minimum is Android 12, API level 31 (D-14). The app targets the current API level, which on Android 17 brings the local network permission into force.

### 20.1 Modules

| Module | Holds |
|---|---|
| `app` | The Compose interface, workers, services and receivers |
| `core` | The generated Kotlin bindings and thin wrappers. The native libraries are built by `make android-libs` |

### 20.2 Permissions

Each is requested at the moment it is first needed, after one sentence that says what it is for (§22.3).

| Permission | Asked | Why |
|---|---|---|
| Internet, network state | Never asked | All network access |
| Local network (Android 17) | Before the first SMB connection, discovery or server start | Android 17 blocks local traffic without it |
| All files access | When the first device folder outside app storage is chosen | Syncing into and out of ordinary folders, SD cards and USB drives |
| Notifications | At the first scheduled sync | Results, conflicts, overdue runs |
| Foreground service, data sync type | Never asked | Long runs |
| Ignore battery optimisation | At the first scheduled sync, with an explanation | Scheduled runs are otherwise deferred |
| Fine location, and background location | Only when a named-network condition is added | Android hides the Wi-Fi name without them |
| Biometrics | When app lock is switched on | App lock and vault unlock |
| Camera | When scanning a QR code | Moving to another phone |

On Android, Ferry asks for All Files Access and syncs to any folder on the device, on a schedule, with no foreground caveat. Outside Google Play the permission carries no policy restriction.

**SD cards and USB drives (2027-01-01).** One that is put in becomes a location by itself, known by the ID of its file system, which stands in its path: another card is another location and can never be taken for the first. One whose file system has no ID is not shown, since it could not be told from the next. Taken out of Ferry, it stays out until Add Location brings it back; so does This Phone.

- **When it is out**, it is not in Browse. A folder of it that is open says that it is not connected, and is there again when the card is. Take It Out Safely… opens Android's own page for that.
- **A copy to or from it** pauses when it goes and goes on when the same one is back. Half a file never has the real name.
- **Nothing on it syncs yet**, neither its folders nor a vault kept there, and New Sync says so. A card that is pulled out while it is listed can give a shorter list and no error, which reads like files the person deleted (§7). The core has to tell the two apart first; what it needs is in `docs/handoff/two-machines.md`.
- **A USB drive** can be read only once Ferry has started again after All Files Access was given; its row in Browse says so, and a tap does it.

### 20.3 Components

| Component | Role |
|---|---|
| Main activity | The interface |
| Sync worker | WorkManager periodic work, no more often than every 15 minutes, with network and charging constraints |
| Sync service | A foreground service for long runs, with a progress notification. Android limits this kind to 6 hours in 24 and gives a few seconds' warning; the core stops cleanly and the next run continues |
| Server service | A foreground service that keeps the web server running, with a notification that shows the address and a Stop button |
| Share target | Receives files shared from other apps |
| Automation receiver | Accepts requests from automation apps to run a sync or start and stop sharing. Off unless the user allows it in Settings |
| Widgets | Sync status and Sync Now |

### 20.4 Distribution

| Item | Rule |
|---|---|
| Package | One APK holding `arm64-v8a` and `x86_64`. 32-bit devices are left out |
| Signing | APK signature schemes v2 and v3, with one release key. v3 allows the key to be rotated later |
| The key | Generated once. Kept offline and, encoded, as a CI secret. **If it is lost, no update can install over an existing copy**, and the package cannot be registered with Google |
| Fingerprint | The certificate's SHA-256 is published in the README so anyone can check an APK with `apksigner verify --print-certs` |
| Page size | Native libraries are aligned to 16 KB, which newer devices require. `make android-verify` checks the result (⚠ V-12) |
| Release assets | `ferry-<version>.apk` and `ferry-<version>.apk.sha256` |
| Builds for testers | GitHub pre-releases of the APK alone, tagged `apk-v<version>`, signed with the same key, so that a later release installs over them. The notes say what was tested and on what (ARCHITECTURE §12) |
| Licence notices | Settings, Acknowledgments: every library in the app, the core's crates as built for Android and the Kotlin and Java ones, each with its licence's text and where its source is. The lists are generated (ARCHITECTURE §14). A build without them stops, and `make android-verify` refuses an APK in which one is missing or incomplete |
| Provenance | CI attaches a GitHub build attestation |
| Updates | There is no store to update the app. Ferry can check GitHub for a newer release from Settings; the check is off by default. The tag equals `versionName`, which is what the Obtainium updater compares |
| Developer verification | Ferry registers with Google's free limited-distribution account (D-18), which ties the package name to the signing key's fingerprint |

### 20.5 Differences from iOS

| Area | Android |
|---|---|
| Scheduled sync | Dependable, to within Android's scheduling |
| Sync targets | Any folder, with All Files Access. No "Syncs when open" caveat |
| Server | Keeps running in the background |
| iCloud Drive | Not available |
| Locations | SD cards and USB drives add themselves (§20.2). Settings has one page for locations and connections, Locations and Connections. Servers found on the network are on Add Location, not in the form as well. A server's certificate that changed or ran out has words of its own; that of an S3 server cannot be trusted yet |
| Automation | Requests from automation apps, in place of Shortcuts: run, ask, lock vaults (§21.2) |
| Slideshow | Its controls stand under the picture, not over it |
| Viewers | Ferry's own (§22.1), in place of Quick Look |
| Screenshots | Blocked while the app lock applies |
| Folders on the device | With All Files Access the shared storage is one location, This Phone. A sync's new folder is made in `Ferry/` there, numbered if the name is taken. **Hidden from Other Apps** is the exception, and goes when Ferry is uninstalled |
| Passwords and accessibility services | A password field reports one bullet for each character, never the text |
| Sync when files change | With Ferry closed too. Android starts Ferry when its media index changes, usually within half a minute. Ferry then compares the names, sizes and times in each synced folder of the phone with what it last saw, and syncs only what differs. The index alone cannot say it: it hides what another app wrote by path until it is scanned (§27). It serves only for folders of more than 20,000 files. An edit Android does not announce is found at the next regular wake. Changes on a server are found on a schedule |
| How a wake is arranged | The core says what is due and when (§5.7). Ferry asks WorkManager for one start at that moment, a regular one every 15 minutes while any sync runs unattended, and one for each condition a waiting sync lacks: network, Wi-Fi, power. While the phone is in deep sleep, a start waits for Android's next maintenance window (§27). A start that cannot use the foreground service ends itself after 9 minutes, before Android's limit of 10 |
| A run that needs approval, with Ferry closed | It changes nothing and shows a notification with Review Changes. No later wake runs it again until it is answered |
| Copying out of and into other apps | Files are shared through the system's sheet, and other apps can share files to Ferry, which asks where they go |
| Settings | The accent color is the wallpaper's, and has no setting. The theme is set as the system's night mode for the app, so it holds from the first frame after a restart. The device name begins as the maker and model. Each kind of notification (§21.4) has a channel of its own: Ferry's switch decides whether Ferry says it, Android's whether it is shown, and a row whose channel is off says so and leads there. With Keep recents off nothing is listed; what was noted before is hidden and not erased. Show Vaults' Encrypted Files is not there, since the list of places leaves those out |
| Help | Pages of its own on files on the phone, on reading, and on what differs from the iPhone; none on Shortcuts, iCloud Drive or sharing on your network (§22.5) |
| Reading a PDF | As §22.10. Android's renderer draws the pages and gives the words. **Chapters, pictures, links and new documents come from Ferry's own reading of the file**, written from ISO 32000 (`ui/viewers/pdf/file/`), since Android gives no table of contents and passes over many links; where that cannot read a file there are no chapters, and pages cannot be saved. Search, selecting, Show as Text, Read Aloud and opening with a password need Android 15, or Android 12 to 14 with Google's update of the system (extension 13); where they are missing they are not offered, and a file with a password says that this Android cannot open it and offers another app. A held web link selects its words; the card is for links inside the document. Chapters offer the other pane only while two are shown. **Not there:** Recognize Text (the recognizer Google offers reports its use to Google and cannot be told not to), Notes Beside It (no editor yet), a selection over more than one page, and Read Aloud from Here in Show as Text |
| Git on the phone's storage | A clone can go to **`Ferry/Repositories/`**, which other apps can see, or to Ferry's own storage. Android's shared storage has no symbolic links and no executable bit, takes `Readme` and `README` for one file, and cannot exchange two files in one step. Git keeps a link as a small text file there, and links and executable files stay what they are on the server |

---

## 21. Automation, links, notifications and widgets

### 21.1 Shortcuts actions on iOS

| Action | Input | Result | Needs the app open |
|---|---|---|---|
| Sync Now | A sync, or all that are due | A summary: counts, and whether it finished | No |
| Get Sync Status | A sync | Last result, last run, next run, open issues | No |
| Lock Vault | A vault, or all | Done | No |
| Unlock Vault | A vault | Opens Ferry for Face ID | Yes |
| Start Sharing, Stop Sharing | None | The address, when starting | Starting does |
| Save to Ferry | Files and a favourite folder | Done | No |
| Open Folder | A favourite | Opens it | Yes |

**How long Sync Now can work.** Sync Now is built as the long-running form of action. It continues past the 30 seconds an ordinary background action gets, and shows a Live Activity while it runs. If the system still ends the action early, the run stops cleanly: S3 and Drive transfers already handed to the system finish without Ferry, and anything left stays in the journal for the next wake (⚠ V-08).

Apple lists time of day, charger and Wi-Fi among the automation triggers that can run without asking. The nightly sync guide in the app builds one: at a set time, or when the charger is connected, run Sync Now.

**As built (phase 3).**

| Action | Takes | Gives back |
|---|---|---|
| Sync Now | A sync, picked from a list | The sync's name; an outcome to branch on, one of *ran*, *nothing to do*, *waiting*, *needs approval*, *failed*; whether it had problems; files copied; conflicts; the reason code when waiting or failed; one sentence |
| Sync Everything Due | Nothing | How many syncs ran, waited, failed and need approval; one sentence |
| Get Sync Status | A sync | The state its row shows, as a code and as words; the last run, its result, and the next run; open conflicts and issues; one sentence |
| Lock Vault; Lock All Vaults | A vault; nothing | Done; how many were locked |
| Unlock Vault | A vault | Opens Ferry on that vault's unlock |
| Save to Ferry | Files, and a favourite folder | How many were taken. They go through the share inbox (§21.6), so they are filed at once when Ferry can and at its next wake when not |
| Open Folder | A favourite folder | Opens Ferry there |

- **Sync Now runs that one sync now, as an automation run, whatever its schedule.** Its conditions still apply (§5.4), and a sync they hold comes back as *waiting* with the reason. **Sync Everything Due** is one wake (§15.4): everything owed, and every sync with Include in Shortcuts’ “Sync Everything Due” switched on. Both are in Background Activity.
- Both are the long-running form of action and can be cancelled from Shortcuts, which stops the runs cleanly. How long iOS lets them work has not been measured (⚠ V-08).
- **Not offered.** Start Sharing and Stop Sharing, until there is a server to start. "All" as a choice inside Lock Vault: Lock All Vaults is its own action. A favourite inside a vault, for Save to Ferry and Open Folder: an action must not be a way round a lock.
- **App Shortcuts**, usable by voice and from Spotlight with no setting up: Sync Everything Due, Sync Now, Get Sync Status, Lock All Vaults.
- The guide is the Help page *Nightly sync on iPhone*, and `docs/guides/nightly-sync-ios.md`.

### 21.2 Automation on Android

Apps such as Tasker ask Ferry by name for one of four things: run one sync, run everything that is due, say how the syncs stand, lock every vault. They send a broadcast, or offer Ferry in their own list of plug-ins. The whole contract is in `docs/guides/automation-android.md`.

- **A switch and a key.** Ferry ignores every request until the user switches on Let Other Apps Start Syncs, and then takes only those with the key it made for them. Android does not tell a receiver who sent a broadcast, so the switch alone would let in every app. A request without the right key gets no answer; Settings shows when the last one came and whether it was taken. New Key ends the one before.
- **Nobody is there.** A run started this way is unattended: every guard and every condition holds, and one that needs approval waits for the user.
- **Codes and numbers, never a name.** The answer goes only to the app the request names, and says nothing of what a file, a folder, a sync or a server is called.
- **Not offered:** saving files to Ferry, switching sharing on or off, unlocking a vault, opening a folder.

### 21.3 Links

| Link | Does |
|---|---|
| `ferry://open?location=<id>&path=<path>` | Opens a folder or file |
| `ferry://sync/<id>` | Opens a sync |
| `ferry://sync/<id>/run` | Opens the sync and asks before running it |
| `ferry://import#<address and key>` | Starts a move from another phone |
| `ferry://google-client?id=<client ID>` | Opens the Google Drive wizard with the client ID shown (§8.5) |

**A link only navigates.** Anything that changes files or settings asks first, because a link can come from anywhere.

**As built (phase 3, iOS).** The first three links work; `ferry://import` is not built and does nothing. A path that climbs (`..`) is refused. `ferry://sync/<id>/run` opens the sync and shows a question, Sync Now or Cancel, that names it. The Live Activity's tap is `ferry://sync/<id>`. `ferry://google-client` (after 0.4.0) opens Add Location at Google Drive with the ID shown, masked; nothing is kept or signed in until the button there is pressed, and a link whose `id` is not shaped like a client ID does nothing. A property list opened in Ferry from another app goes the same way.

On Android `ferry://google-client` works the same way (2026-12-29); the client file or the ID shared to Ferry does too. The other three links work as well (2027-01-01). `ferry://sync/<id>/run` asks in the same way. `ferry://open` to a location that is not there says so; into a locked vault it opens the folder only, which says how to unlock it; and a file Ferry cannot show itself is shown in its folder, not handed to another app. The icon's own shortcuts are Syncs, Recents and Transfers.

### 21.4 Notifications

| Notification | Default | Buttons |
|---|---|---|
| A scheduled sync is overdue | On | Sync Now |
| A run needs approval | On | Review |
| A conflict was raised | On | Review |
| A run failed, or a connection needs sign-in | On | Open |
| A sync is waiting for a locked vault | On, at most once a day | Unlock |
| A repository needs attention | On | Open |
| A background run left files undone | With *A Sync Failed* | Open |
| A run finished normally | Off | |

Notifications never include file names from a vault.

**Who decides.** The core decides that there is something to say and says it once; the app owns the words, the buttons and the system's permission. What the core hands over is a **notice**: its kind, the sync (with its name), the run, the connection or vault it is about, a reason code and a count. A notice carries no file name at all, from a vault or otherwise.

| Notice | Raised when | Once per |
|---|---|---|
| `overdue` | A scheduled run becomes overdue (§5.7). Its detail is what the sync waits for, when that is known | Firing owed |
| `needs_approval` | An unattended run was stopped by a guard. Detail: the guards' codes, with commas between (`first_run_conflicts,too_many_deletes`) | Run |
| `conflict` | An unattended run raised conflicts. Count: how many | Run |
| `run_failed` | An unattended run failed. Detail: the error code | Sync, code and day |
| `needs_sign_in` | An unattended run failed because an account's sign-in was refused. Raised in place of `run_failed`, with the connection | Sync and day |
| `locked_vault` | An unattended run ended waiting for a locked vault | Sync and day |
| `run_finished` | An unattended run ended done or done with issues, and moved something. Count: files moved | Run |

- **Unattended** means the run's trigger was scheduled, on change or automation. A run somebody started by hand, or that ran because they opened the app, raises no notice: its result is on the screen in front of them.
- **At most once, across restarts.** Notices are rows in the database. `take_notices` hands over the ones not yet taken and marks them taken in the same transaction, so a notice is given to the app once, whether the app was running when it was raised or was started a day later. The core says when there is one to take (the `NoticesWaiting` event, and the count in every wake's report). A taken notice is kept for 30 days so that it cannot be raised again, and then removed.
- **Each has a stable identifier,** `<kind>.<subject>`, which the app uses as the system notification's identifier, so the system replaces rather than repeats.
- **Files left undone** is no notice of the core's: the app raises it, on both platforms, when a run nobody watched ends *done with issues* and at least one file failed: “Notes” finished with problems. It is said once, and not again until a run of that sync has gone well, which also takes it away. A conflict or a skipped file alone does not raise it.
- **Overdue is the one notice the app can post without being woken.** It is exactly the case in which Ferry was given no time, so the core may not be running to raise it. The standing of a scheduled sync says in advance when it will be overdue and under which identifier; the app schedules a local notification for that moment and replaces it whenever the standing changes. If the core is running when the moment comes it raises the notice under the same identifier, and the system shows one. An overdue notice nobody has taken is withdrawn when the sync runs.
- **Each has its setting** (§18). Switching one off stops the notice being raised; it does not change what the sync's row shows.

**As built in the iOS app (phase 3).**

- **Permission is asked once, when it first matters:** when a sync is first given a schedule, on-change or the Shortcuts trigger, from a row in its form, and from Settings › Notifications. Never at launch. Refused, the row says so and offers the system's settings; nothing else changes, and the sync's row still shows everything a notification would have said.
- **Notices are taken whether or not notifications are allowed,** so that none is shown late, days after it was true.
- **The buttons** are those of the table. Sync Now runs the sync without opening Ferry, as one wake with a 25-second deadline; the others open Ferry at the sync's plan, its conflicts, the sync, the connection, or the vault's unlock. Tapping the notification itself opens the same place.
- **Overdue** is set ahead of time as described above. If the core raises it while the one set ahead has already been shown, it is not shown again.
- **The badge** on Ferry's icon is the number of syncs that have stopped to ask, plus the conflicts not yet settled. It is set after every wake and whenever the syncs are read, and is zero when nothing needs the person.
- **Never in a notification:** a file name, a path, a server's address. A vault's name is used, in "waiting for … to be unlocked".
- Nothing is Time Sensitive, and nothing comes through a server.

### 21.5 Widgets and live progress

| Surface | Shows | Phase |
|---|---|---|
| Live Activity (iOS), progress notification (Android) | The running sync: files done, files left, a Stop button | 3 |
| Small widget | One sync: status, last run, Sync Now | 6 |
| Medium widget | All syncs with their status | 6 |
| Lock Screen widget (iOS) | The number of open issues and conflicts | 6 |

**The Live Activity as built (phase 3, iOS).** One per sync, for a run somebody started: Sync Now on the sync or in a folder's menu, approving a plan, or a Shortcuts action. A scheduled or on-change run in the background shows none; its result is a notice if it earns one (§21.4).

- **It shows** the sync's name, what the run is doing (checking, copying, finishing), files done of files in the plan, a progress bar, the number of conflicts, and **Stop**. On the Dynamic Island: the name and the count, or the percentage alone when small.
- **It ends with the truth:** done and how many files, done with issues, waiting and for what, stopped to ask you, stopped, or could not run. An end that went well is kept on the Lock Screen for five minutes, any other for an hour, or until dismissed.
- **It is never stale.** Every update carries a lease of two minutes, renewed every half minute while Ferry runs. If Ferry is suspended or ended, the lease passes and the activity says so itself ("Ferry has stopped reporting. Open it to see where the sync is.") and takes its Stop button away, since there may be nothing to stop. At the next launch every activity whose run is no longer going is ended with what the history says of that run.
- **Stop** is an action that runs in the app and cancels the run as the Stop button there does.
- **No push.** The app updates the activity directly. The extension holds no core and opens no database.
- With Live Activities switched off for Ferry, the run goes on without one.
- Not established on a device: whether iOS shows its own progress display for the continued processing task (§15.1) beside this one, and how the two look together.

### 21.6 Other system integration

- **Share extension:** Save to Ferry from any app, into any location. The extension drops files in an inbox that the app files later (§19.1).
  - **What it takes:** files, pictures, films, text and web links, up to 100 at a time. Text becomes a `.txt` file and a link a `.webloc`; something with no name is named for what it is and the minute it was shared.
  - **Where to:** the extension offers Decide in Ferry, the favourite folders, and the top of each location, with the place used last time already chosen. It lists what the app last wrote for it; it reads no database and reaches no store. A folder deeper than a favourite is chosen in Ferry.
  - **Vaults are not offered**, since one can be written only while unlocked. **With the app lock on, no places are offered at all**, only Decide in Ferry: the names of a person's places are not left where the lock does not cover them.
  - **The inbox** holds one folder for each share: the files, and a manifest saying where they go. A share is written under another name and renamed when whole, so the app never files half of one; one abandoned part-way is removed after an hour. Names from other apps are made safe as single path components, and a manifest that points outside its own folder is discarded.
  - **Filing** happens when Ferry is in front of its user and unlocked, and at no other time. Each share goes through the transfer queue like any import (§17.1): a name already taken asks, a failure is listed in Transfers. A share with no place, with a place that no longer exists, or whose place refused it, is asked about: choose where, discard, or later. Later asks again the next time Ferry comes to the front. Nothing shared is ever dropped without the user saying so.
  - Not built yet: filing on a background wake waits for background runs (§19.4); until then a share is filed when Ferry is next opened.
- **Files app location** on iOS and **documents provider** on Android: Ferry's locations and unlocked vaults inside other apps' pickers. Later (ROADMAP §5).

---

## 22. Viewers, editor and first launch

### 22.1 Viewer registry

Each app keeps a table from file type to viewer. A viewer is one small unit that takes a file and shows it. **Adding a format means adding one viewer and one line in the table; nothing else changes.** A type with no viewer falls through to the system's preview on iOS, or to another app on Android.

| Type | iOS | Android |
|---|---|---|
| Images, including HEIC and GIF | Quick Look | Ferry's image viewer with zoom |
| Video and audio | The system player. Remote files stream through the core's loopback server (§9.5) | Media3 player, the same way |
| PDF | Ferry's reader (§22.10), on the system's PDFKit | Ferry's reader (§22.10), on the system's PDF renderer |
| Office documents | Quick Look | Handed to another app |
| Markdown | Rendered to HTML by the core and shown in a web view, so both platforms render identically | The same |
| HTML | A web view with scripts off. A switch turns them on for that file, and the internet with them; they go when that is switched off: no web view can keep a script from sending (§27, 2026-12-31) | The same |
| Text and source code | The editor, read-only until Edit is tapped | The same |
| Zip | Opens as a folder | The same |
| Anything else | Quick Look, then Open In | Open with another app |

**A film as Ferry is left.** It pauses where it was, and does not start by itself afterwards. The exception is picture in picture: on an iPad a film that has the whole window goes on in the system's small window, and one can be sent there with the player's own button. Coming back by that window's button shows the pane the film is in, and puts it in use; closing the window with its cross pauses the film; closing the file closes the window. A film in a vault is never shown there (§10.5). With the app lock on it is allowed for other files, for the lock guards Ferry's interface and the person sent the film out; the name of the file is not in the window. The lock screen shows the title and picture a film or a sound carries only when it is in no vault and the app lock is off. A film and Read Aloud never sound together, in the window or not (§22.10).

### 22.2 Editor

| Item | iOS | Android |
|---|---|---|
| Component | Runestone, MIT licence, built on tree-sitter | Sora Editor, LGPL 2.1, hosted in Compose through a view wrapper |
| Features | Syntax highlighting, line numbers, find and replace, go to line, soft wrap, undo, a row of extra keys above the keyboard | The same |
| Markdown | A preview toggle, rendered by the core | The same |
| Limits | Files up to 5 MB open in the editor. Larger text files open read-only in pages | The same |
| Encoding | UTF-8 is assumed, with detection of UTF-16 and Latin-1. The file's line endings and encoding are preserved on save | The same |

Sora Editor's licence obliges Ferry to let users replace that library. On Android this is met by publishing the source and build instructions, which an open-source project does anyway. It is the one LGPL component in the product.

**Saving.**

- A device file saves in place.
- A remote file saves by §9.3, including the check that the remote copy has not changed.
- An unsaved buffer is kept on disk if the app is closed, and offered back on next launch.
- A file inside a synced folder is picked up by the next run. If the sync has the on-change trigger, that run starts a few seconds after saving.

### 22.3 First launch and permissions

Welcome is three steps, and nothing else is asked at launch:

1. One screen that says what Ferry does and asks for a device name. Restore from a Backup (§13.3) is there too, and ends Welcome when something was brought back.
2. Where your files are. Ferry's own folder is already a location (§8.1) and the step says so: where the Files app shows it, and that it is the one place on this device Ferry can sync with the app closed. It is called *Your files*. First come **Use All of iCloud Drive** and **Use All of On My iPhone** (§8.1), one tap each and neither needed; then another folder, a server or account, or only Ferry's folder. Or skip.
3. Done: what was added, and the way to it. (The offer to connect iCloud Drive is in step 2.)

**Each permission is requested at the moment it is first needed, after one sentence that says what it is for.** A refused permission disables only the feature that needs it, and that feature's screen says how to grant it later.

**On Android** Welcome appears only when Ferry's database was made just now, each step can be skipped, and it never comes back. File access is asked for there, and again where it is needed. A file shared to Ferry or a notification that was tapped comes before it.

### 22.4 Wording

- An error says **what happened, to which item, and what to do next**. Library error text never stands alone.
- A waiting sync is never described as failed.
- The two sides of a sync are named by what they are, such as iPhone and Home Server, never left and right or source and target.
- The vault screens state that Ferry's implementation is unaudited.
- **One word per thing.** The words a person reads are the glossary in README, "Words Ferry uses"; `make words-check` fails on a retired one (`scripts/words/retired.tsv`).
- **A failure with nowhere of its own on the screen is one alert** (`problemAlert`): the title is what was being done or what happened, the message is what to do next, and the code is a last line, "Details: ‹code›", never the message. When there is a next step it is a button, with Cancel beside it; otherwise the one button is OK.

  | The error | The button |
  |---|---|
  | Locked, in a vault that is known and locked | **Unlock “‹vault›”…**: the unlock sheet, over whatever is on screen; what failed is done again once it is open |
  | The sign-in was refused, on a known connection | **Sign In…**: the connection's form, or Google's page for a Drive account |
  | iCloud Drive is off | **Open Settings** |
  | It could work a second time, and the screen can repeat it | **Try Again** |

- **Each refusal has its own sentence, by its code** (`FerryError+Words.swift`); the words of its kind are the fallback. A conflict says the file changed only when that is what happened (`files.changed`).
- **An action that is offered is done.** A sync that is off offers **Turn On and Sync**; one with a folder in a locked vault offers **Unlock “‹vault›” and Sync**, which asks for the vault and then runs; **Edit** on a text file is unavailable, with *Read-only* or *Too large to edit* under it, where Save could not work. **Add** on a new connection tests it first and adds it when the test passes; when it does not, the form stays with the reason.
- **Success is quiet.** What worked is said in the notice at the foot of the screen, for a few seconds, never in an alert with OK.
- **Resolving a conflict says what the sync's trash does**: how many days it keeps the other version, or, with the trash off, that the other version is deleted permanently; then keeping one version asks once.

### 22.5 Help

Ferry has its own manual, called **Help** in everything a person reads (the handbook in code: `HandbookTopic`, `handbook-*.md`): short pages bundled with the app, shown by the Markdown viewer, searchable, and readable offline. Every feature screen has a link to its page. The pages are read in the repository too, from the one source (`docs/README.md`). Help starts in phase 2 and is complete in phase 6.

| Page | Covers |
|---|---|
| Connections and locations | Adding a server, a bucket, a Drive account or a folder; where files are on this device; certificates; testing, editing and removing; bringing files in |
| Tailscale | A connection with two addresses, and what Ferry says when Tailscale is off |
| Browsing and saving to Ferry | The four views of a folder, two panes, the sidebar and keys on iPad, and Save to Ferry from other apps |
| How a sync works | Its folders, the modes, what a run does, why nothing is deleted on a first run, the safety checks |
| What the status icons mean | Every status icon on a file, every status of a sync, favorites |
| Choosing what not to sync | Filters, Don't Sync This, and items shown as Not on this device |
| Nightly sync on iPhone | What iOS allows, and how to set up the automation |
| Syncing while Ferry is closed | Which syncs run in the background, schedules, and Background Activity |
| Notifications | What Ferry tells you, the buttons, and what a notification never holds |
| Shortcuts | Ferry's actions in the Shortcuts app and what each gives back |
| Conflicts and trash | What keeping both versions does, a conflict's two versions, problems, and how to get a file back |
| Vaults | Creating, adding, unlocking, locking, what unaudited means, damaged files |
| iCloud Drive | Ferry's folder, the rest of iCloud Drive, where each file is, downloads, iCloud's own conflicts |
| Sharing on your network | Shares, addresses, certificates |
| Git | The Sync button and what happens on a conflict |
| Moving to another phone | Export and the QR code |
| App Lock and privacy | Face ID or a PIN for Ferry itself, where secrets are kept, and what it does and does not protect |
| When something goes wrong | Each error kind, in plain words, the diagnostic report and the log |

These eighteen are the pages the app has today. The file actions (copy, move, rename, delete) have no page of their own: that material is in "Connections and locations" and "What the status icons mean". A page uses the glossary's words (§2) and names every button by its current label; what is not built is marked "Not available yet".

**On Android** there are 18 pages of its own, in `android/app/src/main/assets/help/`, with the iPhone's ids where both have the page: what is true of one is often not of the other. They are drawn as the app's own text, not by the Markdown viewer, so they follow the system's colors and text size. Search covers every page, ignores accents and capitals, and opens a page at the words it found. A page can link to another page, to a heading, or to a screen of Ferry. In a page, bold is only ever the name of something on the screen: a unit test looks up each such name in the app's strings and follows every link. `make android-help-changes` says which of the iPhone's pages changed since Android's were written.

### 22.6 Decoration

Functionality comes first, and Ferry is allowed some character where nothing is at stake. **The character is in pictures and motion, never in words.** The name supplies the pictures' theme: a small ferry, water.

| Themed pictures and motion belong | They never appear |
|---|---|
| The status strip: the small ferry that crosses while a sync runs (§16.1) | In place of a status, a count or an error |
| Empty states: a small drawing above the plain words ("No Syncs", "No Transfers", "This Folder Is Empty") | On vault, security and permission screens |
| Small moments: a boat that crosses the pull-to-refresh area | In notifications, or in anything a screen reader reads as a label |
| The Welcome and About screens, and Help's small drawings | On deletion prompts, changes to approve and conflicts |

**Words have no theme.** Every string the app, Help, the guides and the command line's output show uses the one plain word the glossary gives for the thing (README.md, "Words Ferry uses"): a sync is a sync, a run is a run, a folder is a folder. Themed and coined words are not used, and neither are this document's working words (§2). `make words-check` reads the string catalogues, the Help pages, README and the guides and fails when a retired word comes back; the list is `scripts/words/retired.tsv`.

Three rules keep the pictures in their place. An animation never replaces a plain statement of fact; it sits beside one. Motion follows the Reduce Motion setting. One switch in Settings, **Decorative Animations**, turns the pictures' motion off.

**On Android** the drawings also stand still when the system's animations are off. They come to rest after 24 seconds, and are left out in a low window and with very large letters. The boat at pull to refresh is not built there.

### 22.7 Accessibility

- Text follows the system's text size to its largest setting; layouts reflow.
- Every control and every mark has a spoken label for VoiceOver and TalkBack.
- No information is carried by colour alone.
- Motion respects the Reduce Motion setting.
- Touch targets meet the platform's minimum size.
- On iPad and tablets every action is reachable from a keyboard.
- The end of a run or a transfer is felt and said once. On Android a sync that goes on failing by itself is felt and said only the first time; one that the person started, always.

### 22.8 Keyboard shortcuts on iPad

| Keys | Action |
|---|---|
| Command N, Shift Command N | New file, new folder |
| Command F | Search |
| Command R | Run the current folder's sync |
| Command I | Get Info |
| Space | Preview |
| Command Delete | Delete |
| Command 1 to 4 | Switch view: List, Icons, Tree, Slideshow |
| Shift Command . | Show or hide hidden files |
| Control Command S | Show or hide the sidebar |
| Option Command 1, 2, 3 | Go to Browse, Syncs, Recents (Command 1 to 4 are the folder's views) |
| Control Command P | One pane or two (§16.1) |
| Control Command O | Go to the other pane |
| Control Command E | Enlarge the pane in use, or show both |
| Control Command C, Control Command M | Copy or move the selection to the other pane's folder |
| Command Right, Command Left | Tree: open or close the folder in focus |
| Option Command Left | Tree: close every folder |
| Left, Right, Space, Escape | Slideshow: previous, next, play or pause, leave full screen |
| Left, Right | PDF: the page on that side |
| Space, Shift Space, Page Down, Page Up | PDF: on and back, by a page or by most of a screen in the scroll |
| Down, Up; Home, End, or Command Up, Command Down | PDF: scroll a little, or turn; first and last page |
| Command F; Command +, Command -, Command 0 | PDF: Find in Document; larger, smaller, the whole page |

On Android Ctrl stands for Command and Alt for Option and Control. All of the keys above are there, the PDF reader's in its own way; Ctrl Alt Enter stands for Enlarge, and Shift F10 or the Menu key opens a file's menu. Android lists them itself (Meta /). None of them does anything while a card is over the folder.

### 22.9 Languages

English only in version 1.0. All text is in string catalogues from the first commit, and dates, numbers and sizes go through the system's formatters, so translation is possible later without touching code.

### 22.10 Reading a PDF

**For reading, not only for a look** (the owner's, 2026-12-29). Built on iPhone, iPad and Android (2026-12-30); what Android cannot do is in §20.5, and what it does not have yet is in `docs/handoff/parity.md`.

**Four layouts**, chosen in Reading Options, where they stand first:

| Layout | Pages | How one goes on |
|---|---|---|
| Continuous Scroll | One under the other, as wide as the pane | Scrolling |
| One Page | One, whole | A swipe sideways |
| Two Pages | 1 and 2, then 3 and 4 | A swipe sideways turns both |
| Two Pages, Title Page Alone | 1, then 2 and 3, as in a printed book | The same |

- **Two pages need room.** They stand side by side where each is then at least 320 points (dp) wide, or where the height already makes one page so small that two are drawn at 75 % of its size or more. Otherwise the layout shows one page at a time, and two again when there is room: an upright phone shows one, the same phone on its side two. The choice itself does not change. In numbers, for a page `w` by `h` in a pane `W` by `H`: `one = min(W/w, H/h)`, `two = min(W/2w, H/h)`; two stand if `two × w ≥ 320` or `two ≥ 0.75 × one`.
- Another layout, turning the device, dragging the divider and hiding the bars all stay at the page. A swipe that is under way as the room changes ends at the page it was nearest to. A jump asked for while a finger turns the page comes when that has landed.
- A single page left over stands alone, in the middle.
- At the first and the last page a swipe gives a little and springs back; it goes to no other file. Zoomed in, a finger moves the page first, and at its edge the next one comes, as with pictures.

**The other files of the folder.**

| Layout | A swipe sideways |
|---|---|
| Continuous Scroll, not zoomed in | The next or previous file, as for a picture |
| The others | Turns the pages, and stays in the file |

Under the file's name stands "File 4 of 7", since the pages are counted too. Next File and Previous File are in the menu in every layout, so nobody is caught in a PDF. A slideshow of pictures goes from picture to picture and passes PDFs, films and other files by.

**Remembered for each file**, in the core's database and never beside the file: the layout, the page, right to left, and trimmed margins. A file opened for the first time takes the layout last **chosen** for any file (`reading.layout`), at page 1, with the other two off.

- Only the file on screen counts as read, not a neighbor made ready for a swipe. Of a document that has become shorter, its last page is shown.
- It follows the file as §17.6 says. A copy begins anew, and so does the other side of a sync: a rename that a sync carries out is not followed there.
- The places of the 1000 documents read last are kept. **Bookmarks do not expire.** Both go when the file is deleted in Ferry or its location is removed. The Recents settings have no say in it.
- **Inside a vault** the place is held in memory and gone when a vault locks; a layout chosen there is not the choice for others; bookmarks are not offered, and the core refuses them (`browse.vault.not-kept`). **Of an entry of a zip** nothing is remembered.
- The core's calls: `reading_place`, `set_reading_place` (with `chosen`, true when the person just picked the layout), `reading_bookmarks`, `set_reading_bookmark`. Pages are counted from 0 there and from 1 on the screen.

**Getting about.**

- **"Page 12 of 240"** at the foot, "Pages 12 and 13 of 240" for two. With the bars it stands under the line through the book; without them it lies over the page, so it fades three seconds after the last touch or turned page, and comes back at the next. A screen reader finds it at any time, and with one running it stays. A tap asks for a number; one past the end is the last page. To a screen reader it is adjustable: up and down turn the page.
- **Contents**, a button in the bar, has up to three parts: the document's own table of contents, where it has one, with the chapter the person is in set in bold; **Pages**, every page small, made as they come into view; and **Bookmarks**, except where none can be kept.
- **Find in Document** (menu, Command F): from the page the person is at. Capitals and accents make no difference, and words are found over the end of a line. "3 of 17", next and previous, round the end to the start. It stops at 500 places and says "more than". For pages that are pictures see Recognize Text below. What is selected goes when its page is left.
- **Links inside the document** are followed, and turn the pages as a jump does. After a link, a chapter, a page picture, a bookmark or a number, **Back to Page 12** stands at the foot until it is used, or six more pages have been turned.
- **Links out of it** open in the browser when tapped, by the rule every page in Ferry follows: `http`, `https` and `mailto`, and nothing else. A link to another file or a program does nothing.
- **Nothing in a PDF runs by itself**: no script, no action on opening. The fields of a form are shown and cannot be filled in.

**Comfort.**

- **Zoom** is kept from page to page, each page then beginning at its top left. Another layout begins unzoomed.
- **A tap** on the page hides the bars, and the next brings them back. The page grows into the room, and the bars stay away from page to page. Not with VoiceOver, where a hidden bar could not be found again, nor while searching.
- **Paper**, one choice for all documents: White, as printed; **Sepia**, everything times (0.965, 0.925, 0.835); **Black**, every color its opposite; **Gray**, the same laid on 18 % gray (blend mode screen); **Automatic**, white, and black where the system is dark. On gray and black the **pictures keep their colors**: where they are is read from the instructions that draw the page. A page more than 55 % covered by pictures is a scan and is turned dark as a whole, and so is one with more than 40 pictures. What is drawn as lines and not as a picture is turned too. Page pictures in Contents stay as printed. The bars and the reader's sheets are light or dark with the paper, whatever the system is. Round a black page it is black too, so that no edge shows in the dark.
- **Trim Margins** (Reading Options, for this file): the empty edge round the text is cut off on the screen, so that the text is larger. The pages of a document are cut alike, left and right pages each by the usual box of their kind, plus 10 points; **a page with something further out is cut only up to that**, so nothing is ever cut away. Pages near the person come first; the rest follow when all are measured.
- **Right to Left** (Reading Options, for this file, in the layouts that turn pages): the next page lies to the left, and the left arrow goes on.
- **The screen stays on** while a document is on screen, until ten minutes after the last touch or turned page.

**A PDF with a password** asks for it, each time it is opened. The password is used to open the document and kept nowhere, not even until the next file.

**Bookmarks**: Add Bookmark and Remove Bookmark in the menu, for the page at hand (for two pages: the first, unless one of them has one). A mark beside the page number says that the page has one.

**The file is never changed.** Everything here is the screen's or the database's. There is no annotating (ROADMAP §7).

**Another version comes while it is open**, from a sync or another app: what is on screen stays, and a line says "There is a newer version of this file" with **Show**, which opens it at the same page.

**A damaged file** says "This PDF cannot be opened". **In two panes** each has its own reader, also of the same file; a bookmark set in one shows in the other at once.

**Where everything is.** Whoever only wants to read sees the page and nothing else. The bar has two buttons, **Contents** and **Reading Options** (Aa: layout, paper, trimmed margins, right to left, Show as Text and its text size, taps at the edges or scrolling by itself), and the menu, with Find in Document, Read Aloud, Save or Print Pages, Notes Beside It and the bookmark.

**The line through the book.** With the bars there is a line at the foot, with a fine stroke where each chapter begins (top level; none if there are more than 40). A finger on it shows the page under it as a small picture with its number and chapter; the document goes there when the finger is lifted, and Back to Page is offered. It lies clear of the system's gesture at the foot. In a book from right to left it runs that way too, while the pages do. In a pane lower than 480 points it is one row with the number. To a screen reader it is adjustable: a chapter on or back, or a twentieth of the book.

**Continue Reading** is the first group in Recents: up to six documents begun and not finished, the last read first, each with the picture of its page, "Page 32 of 240" and how far that is. A tap opens the page. Swiping removes one from the list, not its page from memory; Clear empties the group with the rest.

- *Begun*: past the first page. *Not finished*: the last page was not on screen where it was left. Of two pages side by side the second counts, and at the end of a scroll the last once its middle is in sight. Whoever goes back into a finished document finds it listed again.
- The rules are those of Recents: nothing while Keep recents is off, of an excluded location, or of a vault; and nothing of a zip's entry. What was read meanwhile, and what was listed before, does not come back when Recents is switched on again: it is listed once it is read again. The switch Continue Reading only hides the group.
- The list is read anew whenever a file over it is closed.
- The pictures are in the cache, under names that say nothing (a hash of location and path), protected while the device is locked, and only of what is listed. There is none of a document with a password.
- **Nothing in the cache outlives the document's place.** The picture, and the words of Recognize Text, go when Ferry moves the document (into a vault or anywhere else), renames or deletes it, or its location is removed: a moment after, and once more at every launch for what was missed. Switching Recents off removes all of them, and while it is off no words are kept.
- **A file that goes while it is open** can be read on, but nothing more is remembered of it, and what was written under its old path since goes. One that is found again after a second, as when it is saved anew, was never gone.
- The core's calls: `reading_under_way`, `remove_reading_under_way`; `reading_documents` (every document whose place is kept) and `forget_reading_place` for the two rules above. `set_reading_place` is given the number of pages and `last_seen`, the last page on screen; left out, the page itself counts.

**Turning at the edges.** In the layouts that turn pages, a tap within a fifth of the width, at most 110 points, of the edge where the next page lies goes on, the other goes back. Not while zoomed in, and not where there is no page to turn to: there it is a tap like any other. It can be switched off. There is no page curl: PDFKit's page turner takes no other movement, and one of Ferry's own would lose selecting, links and zoom.

**Scroll by Itself**, in the continuous layout: the page moves on slowly, with Slower, Pause, Faster and Stop at the foot. A finger on the page holds it for as long as it is there. It pauses at the end.

**Show as Text**: the words without the page, in letters of the reader's own size on top of the system's text size, for a phone on which an A4 page is too small. The same page in both views. It is remembered for the file.

- A line goes on where the one before ended if it follows closely (less than 0.75 of a line between them), is about as tall, does not begin set in, and the one before was at least 72 % as wide as its column, or ended in a comma while this one begins with a small letter. A hyphen at the end of a line goes when a small letter follows. A line a quarter taller than most is a heading. A number alone at the head or the foot is left out.
- A page without text says so, with **Show the Page** and Recognize Text. So does a page mostly in letters from right to left where the system gives them in a wrong order, as PDFKit does (§27); nothing false is shown.

**Recognize Text** reads the words in pages that are pictures, **on the device, and only when asked** (iOS itself also reads a picture that is on screen, so that its words can be selected there; Ferry asks for none of that): offered while searching, in Show as Text, and when there is nothing to read aloud. It begins at the page at hand, says which picture of how many it is at, and can be stopped; what is read by then stays. Search, Show as Text and Read Aloud then work with it. It is kept in the cache for the 30 documents read last, for the file as it is (size, time and version), goes with Clear in Recents and with the document (see Continue Reading), and is **held in memory only** for a vault, a zip's entry, and a document with a password.

**Read Aloud** speaks with the system's voices, from the page at hand, or from a word: select it and choose Read Aloud from Here. The sentence is marked where it stands, and the pages turn by themselves. The page ends above the voice's buttons, so that they cover no line. At the foot: speed (0.75 to 2), a sentence back, pause, a sentence on, a sleep timer (10, 20, 30, 60 minutes, or the end of the chapter; it stops at the end of a sentence), stop.

- The voice is the person's own for the language of the page.
- **It goes on with the screen locked** and when Ferry is left; the screen may go off. The lock screen and headphones have play, pause, next and previous. They show the document's name, but **only "Ferry" when the app lock is on or the file is in a vault**, and never a picture.
- **A vault that locks ends it**, and its words leave memory. Leaving the document ends it too.
- A call, an alarm or another app's sound pauses it, and it goes on afterwards only if the system recommends it. Headphones pulled out pause it. Once Ferry's own player begins, the buttons of the lock screen and of headphones are the player's, until the voice goes on. Ferry's own player and Read Aloud never sound together: the one begun last goes on.
- Sound is held only while something is spoken.

**Selected words** have the system's own menu (copy, look up, translate, share), and Find in Document and Read Aloud from Here.

**Save or Print Pages** saves up to 256 MB, and takes pages by their numbers ("3, 8–12"), at first those on screen.

- **Save as a New PDF**: beside the document, or into the other pane's folder. It never writes over a file. A link among these pages leads to the right one; a link to a page left out goes, and so does every action that is not a link. Of a document with a password the new one opens without, and that is said before.
- **Print**, with the system's sheet; for a vault the job is called "Ferry". **Copy as a Picture**, for one page; from a vault not to the person's other devices.
- What the document's author does not allow is not offered.

**Two taps on a column** fill the width with it, and two more show the whole page. Where there is no column, or it is nearly as wide as the page, they zoom as the system does.

**A finger held on a link** inside the document shows where it leads, on a small card, without going there: Go There, or open it in the other pane.

**How much is left.** "12 min left in chapter" stands beside the page number, and the time for the whole document over its chapters in Contents. **Only with a table of contents, and once five pages were read**; before that nothing, for it would be a guess.

- A page counts if it was read for 3 seconds to 10 minutes and left for the next one or two; not a jump, and not what is read aloud or searched through.
- Each document has its own pace: milliseconds and pages, halved when 40 pages are reached, so that the last ones weigh most. Nothing else is kept: no days, no totals, no streaks. For a vault it is in memory.
- The core's call: `reading_pace`, which adds and answers; with 0 pages it only answers.

**With two panes** a chapter (hold it in Contents) or a link opens in the other pane, in the same document at that page. **Notes Beside It** opens `<name> notes.md` from the same folder in the other pane's editor, and makes it when it is first asked for: a plain file that syncs like any other.

**On Android** (2027-01-01; what differs is in §20.5):

- Reading aloud and Scroll by Itself end each other. When the app lock closes over a document, the document goes, and the voice with it.
- The pictures of Continue Reading are protected by Android's own encryption of the phone and by nothing more.
- A page saved into a new document keeps its links, its notes and the fields of a form, each field on its own. It loses its tags for screen readers, its place in articles and media that plays; a signature keeps its look and is not valid any more.
- A page copied as a picture from a vault leaves Ferry's cache after ten minutes.

---

## 23. Performance targets

These are proposed targets, to be confirmed or adjusted after the first measurements on a device. `make core-bench` measures the planner against them.

| Measure | Target |
|---|---|
| First rows of a 10,000-entry folder on a local network | Under 1 second; the rest streams in |
| Planning a 100,000-file sync with no changes, device to device | Under 30 seconds |
| Core memory during a sync run | Under 150 MB |
| Parallel transfers in a run | 4 on Wi-Fi, 2 on mobile data |
| Interface thread blocked by a core call | Never; every call is asynchronous |

**Measured: memory.** 2026-12-23, a Mac with an M4 Pro, release build, 100,000 files a side, the database on disk and both sides real folders (`make core-bench`, the third measure), so the figures are the engine's own and not those of stores held in memory:

| | Memory the engine holds |
|---|---|
| Between runs | 0.3 MB, the same after six previews and three runs: nothing grows |
| Peak in a preview, or a run with nothing to do | 121 MB |
| Peak in the first run, which copies and records every file | 140 MB |

That is inside the target with little to spare: about 1.2 KB a file at the peak, so a sync of much more than 100,000 files a side goes over it. The known waste is the planner keeping a second copy of every path as its key. The process as the system counts it is larger and is not the engine's to answer for alone: 171 to 243 MB resident at the peak and 219 to 327 MB of footprint across two runs of the measure, because the allocator keeps pages it was given back and SQLite's cache is counted too. An earlier figure of 413 MB, rising toward 500 MB over repeated previews, was taken with both stores held in memory and was those stores and the allocator, not a leak. Not yet measured on a device.

---

## 24. Versioning and the public surface

Ferry has one version number for the whole product: core, command-line tool, iOS app and Android app (D-06). It follows semantic versioning and lives in the `VERSION` file. Nothing else is edited by hand; `make version-sync` writes every copy and `make version-check` fails when one disagrees.

### 24.1 Where the number goes

| Place | Receives | For 0.3.0-beta.2, build 412 |
|---|---|---|
| Cargo workspace | The full version | `0.3.0-beta.2` |
| iOS marketing version | Major, minor and patch only. Apple allows digits and dots, so a pre-release label cannot appear | `0.3.0` |
| iOS build number | The build number | `412` |
| Android `versionName` | The full version | `0.3.0-beta.2` |
| Android `versionCode` | The build number | `412` |
| Git tag | `v` and the full version | `v0.3.0-beta.2` |
| GitHub Release | Marked as a pre-release when the version has a label | Pre-release |
| About screen, `ferry --version` | Version, build number and commit | `0.3.0-beta.2 (412) a1b2c3d` |

### 24.2 Build number

The build number is the count of commits on the main branch. It rises with every commit, is the same on both platforms, and can be recomputed from the repository. TestFlight requires build numbers to be unique and rising within a version, and Android refuses to install a lower `versionCode` over a higher one; a commit count satisfies both. `BUILD=` overrides it for the rare rebuild of the same commit.

### 24.3 What each part means

Semantic versioning is defined for programming interfaces. For an app, Ferry defines its **public surface** as:

- the configuration export format (§13);
- the link scheme and the Shortcuts actions (§21);
- the command-line tool's commands and flags;
- the files Ferry leaves in user folders: `.syncignore`, the trash layout `.sync-trash/<date>/<path>`, and the temporary name `.<name>.~tmp-<id>`.

| Part | Raised when |
|---|---|
| Major | Something in the public surface is removed or changes meaning, or the database changes so that the previous version can no longer open it |
| Minor | A feature is added. Additions to the public surface that older data still satisfies |
| Patch | Fixes only |
| Pre-release label | Builds before a release: `alpha.N`, `beta.N`, `rc.N` |

Before 1.0, minor versions may break things, as semantic versioning allows. The database schema number and the export format number are separate integers and are not the app version.

### 24.4 Versions and phases

| Version | Phase | First ships as |
|---|---|---|
| 0.1.0 | 1: core and command-line tool | Source only |
| 0.2.0 | 2: iPhone and iPad app | First TestFlight build |
| 0.3.0 | 3: unattended sync, vault writing | TestFlight |
| 0.4.0 | 4: Android | First APK on GitHub Releases |
| 0.5.0 | 5: git and GitHub | Both |
| 1.0.0 | 6: servers and polish | Both |

### 24.5 Commit messages and the changelog

Commits follow the Conventional Commits form, such as `feat(engine): follow renames by file ID`. `make changelog` turns them into `CHANGELOG.md`, grouped as added, changed and fixed. The same text becomes the GitHub Release notes and the TestFlight What to Test note. CONTRIBUTING.md has the form.

### 24.6 The command-line tool

`ferry` is the core's API with a terminal in front of it (ARCHITECTURE §9.5). `make cli-build` builds it and `make cli-install` installs it. What is below is what exists; `ferry help` and `ferry help <command>` are generated from the same table and are the authority on flags.

| Command | What it does |
|---|---|
| `ferry doctor` | Checks the installation: the core's self-test, the database, which backends were built |
| `ferry connection add\|list\|show\|test\|shares\|remove` | Connections to SMB, S3 and WebDAV servers, and to Google Drive through a signed-in account |
| `ferry drive login\|logout\|status` | Signs in to Google Drive in the browser, with a Desktop-type client of your own from `FERRY_GOOGLE_CLIENT_ID` and `FERRY_GOOGLE_CLIENT_SECRET`; the client and the sign-in are kept in the secret store. Without a client it fails with `cli.drive.client-id.missing` and does nothing |
| `ferry account list\|add\|remove` | Signed-in accounts |
| `ferry location add\|list\|show\|pick\|probe\|usage\|rename\|remove` | Locations: a device folder, or a folder on a connection. `pick` names the folder on this machine for one that came from an export (§13) |
| `ferry vault create\|add\|list\|info\|detect\|unlock\|lock\|set\|remove\|notices` | Cryptomator vaults: create one in a location, add one that exists, and manage them |
| `ferry` | Opens the screen (§28.9). With no terminal: help, and status 2 |
| `ferry ls`, `stat`, `cat`, `put`, `get`, `cp`, `mkdir`, `mv`, `rm` | Files in any location, a vault's inside included. `ls` and `mkdir` also take a folder that is no location: `~/folder`, `/folder`, `CONNECTION:folder` |
| `ferry import` | Files and folders from this machine into a folder, as one transfer (§9.1); `--clash skip\|replace\|keep-both` |
| `ferry save` | Standard input saved as a file of any size, with nothing written to this machine's disk (§9.3). With `--since`, `--size` or `--tag` it is refused (7) if the file has changed since it was read, or with `--keep-both` saved beside it |
| `ferry errors` | The stable error codes with words for each, or the words for one (ARCHITECTURE §5.1.1) |
| `ferry play-url` | Serves one file on 127.0.0.1 for a media player, until interrupted |
| `ferry settings list\|get\|set\|reset` | Settings |
| `ferry config export\|import` | `export <file>` writes the setup to one file (§13), encrypted with a passphrase that is asked for twice, read from `FERRY_BACKUP_PASSPHRASE`, or from standard input with `--password-stdin`; `--no-passphrase` leaves it readable and says so; `--with-secrets` puts passwords, sign-ins and keys in. `import <file>` shows what a file has and changes nothing; `--yes` adds everything new, `--only <keys>` some of it. What stands in `ferry.toml` alone goes along (§13) |
| `ferry sync add\|list\|show\|set\|plan\|run\|stop\|approve\|status\|history\|conflicts\|resolve\|trash\|exclude\|include\|reset\|remove\|due` | Syncs: make one between locations (a vault's name is a location), see its plan with the reason for each item, run it, approve a run a guard stopped, and look at what it did |
| `ferry due list\|run\|notices` | `list`: the status of every sync (§5.8) and what a background sync would run. `run` does what the app does when the system wakes it (§15.4): runs what is due, longest overdue first, until `--deadline <seconds>`, and prints what ran, what waits and why, and when to look again. `notices` prints, once, what the app would have notified about (§21.4). The device's state is stated with `--network wifi\|cellular\|wired\|other\|offline`, `--wifi <name>`, `--battery`, `--low-power` and `--tailscale <address>`; with none, the device is on power and on Wi-Fi. `--opened`, `--automation` and `--background` choose the kind of wake, and `--sync <sync>` names one sync |
| `ferry diff` | Two text files, or with `--conflict <number>` a conflict's two versions, line by line (§6.22). Status 0 when they are the same, 24 when they differ or were not compared |
| `ferry completions bash\|zsh\|fish` | A completion script |
| `ferry status` | What needs somebody, each with its command, what waits, and whether the daemon runs (§28.8). `--short`, `--watch`, `--all` |
| `ferry why <file>` | By which sync a file is synced and what was last done with it, or which rule leaves it out (§28.9) |
| `ferry pause [<sync>] [for <time>]`, `ferry resume [<sync>]` | Hold all syncs, or one, and let them go on (§28.6) |
| `ferry config path\|show\|check\|set\|apply\|restore` | The setup file (§28.4): where it is, what it says, what is wrong with it, and using it. `set <connection\|location\|sync> <name> <key>=<value> …` writes lines into an entry or makes a new one, and uses it; `<key>=` takes a line out. `--check` only shows the lines and what is wrong with them, and `--new` refuses a name that is taken. The other folders that a sync gets by it are made if they are not there; a first folder that is not there is not, and the sync waits. An entry that only waits is taken out of the file by `ferry sync remove` and its like |
| `ferry secrets list\|ask` | Where passwords and keys are kept, which are missing, and giving them (§28.5) |
| `ferry connection files <connection>` | For a computer over SSH: how its files are reached (§8.12). When that is no longer the way it was, it ends with 8, and `--other-way` accepts the way that works now. No other command does, `--yes` included |
| `ferry connection trust <connection>` | For a computer over SSH: says the fingerprint of its key, and accepts it with `--host-key` (§28.11) |
| `ferry daemon run\|start\|stop\|restart\|status\|log` | The process that carries out the others, when one runs (§28.3) |

- **A file or folder is written `<location>:<path>`**, the location by its name (case does not matter, and it must be unambiguous) or by its number, `#3` or `3`. A vault's inside is a location with the vault's name.
- **A password is never an argument**, because arguments are visible to every user of the machine. It is asked for on the terminal without echo, or read from `FERRY_VAULT_PASSWORD`, or from standard input with `--password-stdin`. A connection's secret likewise, from `FERRY_CONNECTION_SECRET`.
- **Each command unlocks a vault for itself** and the vault is locked again when the command ends: nothing stays unlocked between commands. Without a daemon nothing stays running; with one (§28.2) a vault is locked when the last command that uses it ends, unless `ferry vault unlock` opened it: then it stays open until `ferry vault lock` (§28.5). `ferry vault unlock --keep` stores the password in the secret store so later commands do not ask; `ferry vault lock` forgets it.
- **Creating or adding a vault prints the unaudited notice** (§10.6), and `ferry vault notices` prints all of them. With `--json` the notices are in the result.
- **Where secrets are kept is never a silent fallback**: the first of `keychain` (the Mac's login keychain, through `/usr/bin/security`), `keyring`, `systemd` and `file` (`secrets.json` in the data folder, mode 0600, refused if anyone else can read it) that works is named, remembered and used from then on (§28.5). `--secrets` or `FERRY_SECRETS` names one, or `memory` (forgotten when the command ends).
- **The data folder** is `--data-dir` or `FERRY_DATA_DIR`; otherwise `~/Library/Application Support/ferry-cli` on macOS and `$XDG_DATA_HOME/ferry-cli` elsewhere. It is created with mode 0700.
- **One ferry at a time has the data folder open** (§28.2). A command waits up to ten seconds for another, or as long as `--wait SECONDS` says, and then ends with status 12, naming who has it. `--wait 0` does not wait. When the other one is a daemon there is nothing to wait for: it carries the command out.
- **Ctrl-C stops a command cleanly**: work under way winds down first, between two pieces of a file, and nothing half-copied is left under a real name. The status is 130. A second Ctrl-C does not wait.
- **`--json`** makes every command print one JSON value on standard output. A failure prints `{"error":{"kind","code","retryable","waiting","path","message"},"exit":N}` on standard error.
- **Exit statuses** are part of the public surface (§24.3):

| Status | Meaning | Status | Meaning |
|---|---|---|---|
| 0 | Done | 7 | Conflict: something is in the way |
| 1 | Internal error | 8 | Unsupported, or not built |
| 2 | The command line was wrong | 9 | Corrupt data, or a setup file that cannot be used because of a mistake (§28.4) |
| 3 | Sign-in or password refused | 10 | Out of space or quota |
| 4 | The server could not be reached | 11 | Locked: a vault needs its password |
| 5 | Not found | 12 | Busy: another ferry has the data folder open (§28.2). Nothing was done |
| 6 | Permission refused | 130 | Canceled |

`ferry sync run`, `approve` and `due --run` say how the run ended, so that a script can tell "nothing to look at" from "look at this" without reading the output:

| Status | The run | |
|---|---|---|
| 0 | Done | Everything planned was carried out |
| 20 | Done with problems | It finished, and left something to look at: a conflict, a file skipped or failed. `ferry sync resolve` answers 20 too when the conflict changed while it waited and is still open |
| 21 | Needs approval | A guard stopped it. Nothing was changed. `ferry sync plan` shows why; `ferry sync approve` goes ahead. `ferry sync run --yes` approves unseen |
| 22 | Waiting | A store out of reach, a condition not met, or a vault that is locked (in the app, also one unlocked to skip unreadable entries, §10.4). Not a failure: the next run carries on |
| 23 | Failed | The run could not be carried out |

`ferry daemon status` answers 25 when no daemon runs. `ferry status` answers with the highest of 20, 21, 23 and 25 that applies (§28.8), and 0 when nothing needs anybody. `ferry due run` answers with the worst of its runs, and 0 when nothing was due. `ferry diff` answers 24 when the two files differ, or were not compared because one is too large or not text.

- **A side of a sync may be a folder inside a location**: `ferry sync add Photos --hub Phone:Photos/2024 --to NAS:Backups/Phone`, and likewise `--add-target` and `--remove-target` (§6.21). A hub's folder must exist; a target's is made. `ferry location list` leaves such folders out; `--all` lists them.
- **`ferry sync show` says why a run is waiting for approval**, each guard on a line, and when the next scheduled run is. `ferry sync history <sync> --run <id> --targets` shows how that run ended for each target.
- **A sync that touches a vault unlocks it for the run**, with the kept password or by asking, as every other command does. With no password to be had the command stops at 11 before a run is started.
- **A run that waits says what for, in code and in words.** `ferry sync run`, `approve` and `due --run` print the detail of §16.3 (`waiting for: locked.skipping_unreadable:target`) and under it the sentence `ferry errors` has for it, where it has one; `ferry sync plan` prints the same for a target that cannot be previewed now, and `ferry sync history` shows the detail as a code in its last column. With `--json` the detail is in the result as it is stored.
- **`--skip-unreadable` belongs to the commands that read: `ferry ls`, `ferry cat` and `ferry get`.** A folder of a vault with an entry that cannot be decrypted is not listed (§10.4); with the flag the command unlocks the vault to leave such entries out, so what is left of a damaged vault can be listed and brought out. A vault's keys last for one command, so the flag is where it can have an effect: it is not a flag of `ferry vault unlock`, where it changed nothing that came after. `ferry sync` and the commands that write unlock the ordinary way, so nothing the tool starts waits for this reason. Where the tool describes a vault that is unlocked so, its state reads "unlocked, skipping damaged files: no sync runs through it" (`VaultStatus.skipping_unreadable`); that state matters to a core that stays running, which is the app's.
- **A guard's approval is remembered across commands**: the run that stopped and the plan it stopped on are kept beside the database, so `ferry sync approve` in a later process approves that plan and no other.
- **`ferry sync run` on a new sync goes ahead** when its first run only copies and matches, and stops at 21 when it would raise a conflict or merge two folders with no file in common (§6.10), naming the guard. `ferry sync add --review-first-run` makes a sync whose first run always stops to show its plan; `ferry sync set --review-first-run` and `--no-review-first-run` change it, and `ferry sync show` says which it is for a sync that has not run.
- **Help and output use the app's words** (README, "Words Ferry uses"): the first folder and the other folders, changes, safety check, needs approval, problems, resolved, background sync. The names of commands, flags, flag values, error codes and JSON fields keep the working words, because scripts depend on them (§24.3): `--hub`, `--add-target`, `--keep hub|target|both`, `--conflicts hub|target`, `--guard`, `sync plan`, `sync exclude` and `include`, `--unattended`, `--clash`. Help says once what each means in the app's words: `--hub` is the first folder, `--keep hub` keeps the version in the first folder and `--keep target` the one in the other folder.

The tool's own vault files are checked against the official Cryptomator command-line tool in both directions by `make cli-official` (V-10 covers the official apps, which are not yet checked).

---

## 25. What never goes in the repository

The repository is public from the first commit (D-11). `make secrets-check` and `.gitignore` enforce this list; CI runs the check on every change.

| Never committed | Where it lives instead |
|---|---|
| Passwords, tokens, access keys of any real service | The Keychain or Keystore on a device; a keyring or environment variables for the command-line tool |
| Google client IDs | Made and handed over by each user in the Google Drive wizard (D-10, §8.5) |
| Private keys for SSH, those of test computers and of tests too | Made when they are needed: a container makes its own when it starts, a test makes its own when it runs |
| The Android release keystore and its passwords | Offline, and encoded as a CI secret |
| The iOS distribution certificate, provisioning profiles and App Store Connect API key | CI secrets |
| `apple/Config/Signing.xcconfig` (the team ID) | Each developer's machine. `Signing.xcconfig.example` shows the form |
| Generated files: bindings, native libraries, `Version.xcconfig`, `version.properties`, anything in `dist/` | Rebuilt by `make` |
| Anything derived from another app's code or assets | Nowhere. Ferry is written from published specifications |

Three things look like secrets and are deliberately public:

- **The GitHub OAuth client ID** for the device flow. A client ID is public by design (§11.4).
- **Vault fixtures and their test password** under `core/fixtures/`. They hold sample data and exist to be read by tests (ARCHITECTURE §13).
- **The credentials of the local test stores** in `scripts/stores/`. They guard throwaway containers on the loopback address.

---

## 26. Unverified claims

The design was checked against documentation. Some points can only be settled by running code on a device, or were not found in a primary source. Each is marked `⚠ V-nn` where it appears and is listed in **ROADMAP §3** with the phase that must settle it first. When one is settled, its mark is removed here, its row in ROADMAP §3 is marked done, and what was learned goes in §27 with the date.

Lower-stakes claims that remain unconfirmed and block nothing:

- Whether Documents by Readdle has a hidden-files setting, and five other cells in the reference-app comparison (FileBrowser's text editor, Owlfiles' hidden files and remote-to-remote sync, Solid Explorer's hidden-files switch and current pricing).
- Whether Tailscale can issue a trusted certificate to another app on a phone. No way was found, and this was not researched in depth.
- The Files app has no option to show dotfiles; nothing found for iPadOS 26 or 27 changes that, though it was not checked on a device.
- Developers report the continued processing task ending when the device locks. That is a forum report, not Apple documentation.

---

## 27. Field notes

Hard-won facts: things learned by running something and being surprised. Newest first. Each has a date and says how it was learned. A note here outranks a guess anywhere else in this document.

| Date | Fact | How it was learned |
|---|---|---|
| 2027-01-02 | **A hidden copy that nothing remembers stays for a day.** A file that goes to another disk of the same drive is copied and then deleted; the drive went away in between, the hidden copy could not be removed, and its name was written nowhere. The test that kills a run at every call passed all the while: it compared the files and never looked for hidden ones. In 0.13.0 and 0.13.1; no file was lost | `spec_6_13_a_drive_that_goes_away_keeps_no_hidden_copy`; scenario seeds 1798882507, 1798882902, 1798884032 and 1798886052 |
| 2027-01-02 | `systemctl --user start` does nothing and says nothing when the service's process is just ending: it still counts as running. Whoever stops a daemon by other means and starts the service right after has none | systemd 257, `ferry daemon restart` in a container. The stand-in of the tests had not shown it, and does now |
| 2027-01-02 | `launchctl bootstrap gui/…` takes an agent from any folder, whatever `HOME` says, and runs it in the session of whoever is logged in. A test with a home folder of its own is therefore none of launchd's: only a `PATH` without `launchctl` is | A test of Ferry's on macOS 27.3 |
| 2027-01-02 | GNOME's keyring is asked for its default collection and names one that is not there, the first time it is ever opened in a session without a screen. From the second login on it is there. `secret-tool` fails the same way | gnome-keyring 48 in a container |
| 2027-01-02 | **WSL2 writes any name into a folder of Windows and says nothing.** `con.txt` and a name with a dot at its end appear there, and no Windows program can open them; `a:b?.txt` arrives with other characters. Linux reads back just what it wrote, so a probe cannot tell, and the kind of drive (`9p` in a Linux of Microsoft's) has to | The Windows PC, WSL2 with Ubuntu 24.04 (`docs/handoff/linux-jobs.md`, Found 7) |
| 2027-01-02 | Linux says "host is down" (`EHOSTDOWN`) for a `cifs` drive whose line was cut, which Rust has no name for, so it read "Ferry made a mistake". "Input/output error" (`EIO`) is said by a dying disk and by a lost network drive alike: only the kind of drive tells the two apart | The Windows PC (Found 5); the second from the manuals, not seen on a drive of ours |
| 2027-01-02 | What the daemon knows of changed folders goes with its process. So a run cut off by a kill went on only at the next change, until the run itself, which the database keeps without an end, counted as owed | The Windows PC (Found 4); `a_run_cut_off_by_a_kill_waits_with_its_time_and_goes_on_by_itself` |
| 2027-01-02 | BusyBox's `find … -exec … {} +` ends with 0 although the program it started failed. Each batch of a listing therefore says by itself how many files it had and what went wrong | BusyBox 1.38 of an OpenWrt snapshot: `-exec sh -c 'exit 3' {} +`. |
| 2027-01-02 | The parts of one Btrfs disk (Synology's shared folders) have the same line in `df` and different device numbers, and a rename between them is refused as between disks; one disk mounted in two places is the other way round. Neither `df` nor `stat` is enough alone | From the review of §8.12; with a `stat` that says so, `a_disk_is_told_by_its_number_too_and_an_unknown_one_is_another`. Not tried on a real Btrfs disk. |
| 2027-01-02 | OpenWrt's `find` takes `-exec … {} +` and starts the program once for each file all the same: 10,000 files took 6.9 s. Through `-print0` and `xargs -0` they take 0.1 s. That a switch is taken does not say that it works, so it is tried with two names | `ten_thousand_files_are_listed` against `openwrt/rootfs`. |
| 2027-01-02 | The programs of Ubuntu 25.10 are written in Rust (uutils), and some end a message with a number after the system's text: `No such file or directory (os error 2)`. `stat` does, `ls` does not. And its `stat` prints a name that is not UTF-8 as another name, which would be a file that is not there | `ubuntu:25.10`, uutils 0.2.2, where nothing that was missing was recognised as missing. |
| 2027-01-02 | The `stat -f` of macOS ends its line only when the text has not ended one: after a name that itself ends in a line break nothing is added, and the name reads as one without it. The names now come from the shell, and the program says only what the files are | `every_name_arrives_whole_in_every_login_shell`, on macOS 27.3. |
| 2027-01-02 | OpenWrt has no `stat`, `cksum` or `od`. It has `ls --full-time`, which prints names as they are, `sha256sum` and `cmp`, and its `scp` is Dropbear's | `openwrt/rootfs`, a snapshot of these days. |
| 2027-01-02 | `scp` as a receiver says that the disk is full only after it has taken all of the file, and reads whatever follows a refused file as its next commands. So nothing is sent before it has said yes to the name and the size, and never a byte more than that size | OpenSSH's `scp -t` on an 8 MB disk, watched from outside. |
| 2027-01-02 | `dash` and `ash` read more of their input than the command they are at. A program that reads the same input finds a part of it gone, so a file's content never shares a shell's input | Seen with both, in containers. |
| 2027-01-02 | git's library asks how long a file is and reads it a moment later. If another app empties it in between, the whole look fails with "error reading file for hashing", which has no code of its own, and Ferry said "Git could not do that" | The same random runs, in which a third program saves files; then a file emptied, and one deleted, behind a long one that was being read (`a_file_that_changes_under_a_look_is_looked_at_again`) |
| 2027-01-02 | git's library writes `.git/shallow` after every fetch that receives something, also in a repository that is whole, and holds `shallow.lock` for a moment while it does. A Ferry that ended in that moment left the lock, the next change left it alone and forgot that anything had been cut off, and from then on every Sync with something to receive answered `git.busy`, for good. Git's own advice for it is to delete the file by hand, which nobody can on a phone. Now Ferry marks that moment too | The random runs of two devices, once in many hundreds; then a fetch ended on purpose at that moment (`a_sync_goes_on_after_a_fetch_that_was_cut_off`) |
| 2027-01-01 | OpenSSH 9.8 and later shut out an address for a while after a few refused sign-ins or connections that break off (`PerSourcePenalties`, on by default). Every further attempt then fails as if the computer were down. One more reason to try a password once | The test container's own server, until the tests switched it off. |
| 2027-01-01 | One folder on a computer can hold two disks, and SFTP answers a rename from one to the other with "Failure" and nothing more. Only the numbers `statvfs` gives the two folders' disks tell it from a refusal. A sync's trash is at the top of its folder, so for files on the second disk every deletion meets this | OpenSSH 10.0 and Dropbear 2025.88 with a second file system in the home folder: `a_place_on_another_disk_is_said_to_be`, `a_second_disk_in_a_folder_is_no_obstacle`. |
| 2027-01-01 | Dropbear with no `sftp-server` beside it says yes to a request for files and then ends the channel, where OpenSSH with none set up says no. Both have to become "gives no files", or it looks like a line that broke and is tried again | Dropbear 2025.88 on Alpine 3.22: `a_server_without_files_says_so_and_still_gives_a_terminal`. |
| 2027-01-01 | The SSH library `russh` 0.67 answers "refused" both when the computer refuses a password and when the line breaks while the answer is awaited. Taken as it stands, a tunnel without signal would read "wrong password". Ferry looks whether the connection is closed and whether a goodbye came | An SSH server of our own that hangs up in the middle of the sign-in (`ssh_faults.rs`). |
| 2027-01-01 | SFTP as OpenSSH speaks it says "Failure" for a full disk, a taken name and a folder that is not empty alike, and a plain rename refuses an existing name while `posix-rename` replaces it | OpenSSH on Alpine 3.22 with an 8 MB disk. |
| 2027-01-01 | The `ssh-keygen` of macOS locks a key in the form PKCS#8 with PBKDF2 and SHA-1, and writes the curve of an ECDSA key as its numbers, not its name. The first needs an option in the library that reads keys; the second it cannot read | Keys made with macOS 27.3's `ssh-keygen`, read by `russh` 0.67. |
| 2026-12-30 | PDFKit gives the text of an Arabic page in the order it is drawn, words and letters turned round. Vision reads a picture of the same page in the right order. | A page made with the system's own text drawing, read by both on macOS 27.3 (`PDFWords.swift`). |
| 2026-12-30 | A page copied into a new `PDFDocument` keeps its links, and those to a page that is not there lead to the first page once it is written. | Two of three pages saved, and the link read again, on macOS 27.3. |
| 2026-12-30 | The first text recognition after a start took 17 and 31 seconds, for one page each in two languages; the next pages 0.1 to 0.2. The model is loaded then. A progress line must not look stuck there. | Vision on a Mac with an M4 Pro. On a phone it was not measured. |
| 2026-12-29 | A wait in an interface test that goes by the clock fails on a hosted Mac with nothing wrong in the app. The machine stands still for half a minute, one question to the app takes 31 of the 40 seconds, and the test gives up having looked once. The tests now spend their patience on looks that were answered, and a look costs two seconds at most however long it took (`apple/FerryUITests/Patience.swift`). | "The 6 key cannot be tapped" in the app lock's test, while the film shows it plainly there. |
| 2026-12-29 | Cancelling a Swift task does not end a call into the core. The code UniFFI 0.33 generates for Swift goes on waiting for the answer, and only then sees that it was cancelled; the Kotlin it generates drops the call at once. A call that may wait for ever needs a second call that ends it. | Read in the generated Swift, when thumbnails began to wait for Wi-Fi. |
| 2026-12-29 | In deep sleep Android runs no job that waits for a time, not even for an app exempt from battery optimisation: JobScheduler's own clock is held until the next maintenance window. Two of Ferry's jobs were ready, by Android's own account, for up to ten minutes, and ran seconds after a window was let come. An alarm set with `setAndAllowWhileIdle` was tried as a way round it: Android gave it a window of eleven minutes, and no run had started ten minutes after its time. It was taken out again, without knowing whether it was late or did not help | Android 17 emulator, `cmd deviceidle force-idle deep`, `dumpsys jobscheduler`, then `dumpsys deviceidle step deep` |
| 2026-12-29 | Android's media index hides a file that another app wrote by its path: the row is there at once, marked pending, and an ordinary query leaves other apps' pending rows out until the file is scanned, which had not happened minutes later. An edit made the same way did not show in the index at all. The change does start a job that waits for the index, so Ferry was woken, asked the index, saw nothing and slept again. What changed is read in the folder (§20.5) | Android 17 emulator, files written with the shell's user; the index's own database beside what a query returns |
| 2026-12-29 | WorkManager can forget why it woke an app. When it takes the end of the last process for a forced stop (`am kill` is enough), its first act in the new one is to cancel the job that started it and to plan it again; for a job that waits for a change, that is the next change. Ferry looks for missed changes whenever its process starts | The same emulator: "Application was force-stopped, rescheduling" in the log, with the wake's own job stopped 10 ms later |
| 2026-12-29 | Android 12 forgets that All Files Access was allowed when it is cut off soon afterwards, as `adb reboot` does: 21 minutes after the grant it was gone, and Ferry, woken at the start, saw no change. After an ordinary restart (`svc power reboot`) the grant is there. Android 17 kept it either way | `make android-walk`, Android 12 |
| 2026-12-28 | An ignore file that is itself synced has to say when its copy counts. With the plain rule "either side's file leaves out", taking a pattern away on one side did nothing: the other side's old copy still held the pattern. And with the opposite rule for every mode, a mirror's target could undo the hub's file by deleting its copy. So a copy is silent once the other side's was edited, except for the hub's in a mirror and an add-only sync (§6.14) | The generated scenarios (`ferry-engine/tests/scenarios.rs`), whose model of the rules is written apart from the planner's |
| 2026-12-28 | Removing the copies of a folder ended by deleting the folder on the target, without looking whether it was one. Where the target held a file of the same name, the file was deleted, with no trash. This was so for a folder left out in the database as well, and before folders were skipped by a file. Each is looked at first now | Generated scenario 51431; `spec_6_15_a_file_where_the_skipped_folder_would_be_is_not_a_copy_of_it` |
| 2026-12-28 | A `.syncignore` can hold its own folder in being. Deleted on one side, a folder whose file leaves out something stayed on the other for what was left out; sent back for the file alone, the folder returned, and the next run took the file for one deleted there and put the hub's in the trash. The file now goes only along with something else in its folder | Generated scenario 1984; `spec_6_14_a_file_goes_to_a_side_without_its_folder_only_along_with_something` |
| 2026-12-28 | On a pair whose sides ignore case, Browse marked every synced file in a folder with a capital in its name "Waiting to Upload": the snapshot is keyed by the folded path and was asked by the spelled one. It is asked by both now | Found while marking skipped folders; `ferry-ffi/src/marks.rs` |
| 2026-12-28 | **Decided by the owner: Ferry leaves no fingerprint in a person's folders.** Until today each side of a sync held a marker file, `.ferry-id`, and Ferry's other names carried the app's name (`.ferry-trash`, `.ferryignore`, `.ferry-tmp-`, `.ferry-old-`, `.ferry-probe-`). A file on every share that names the app using it tells anyone who can list the share what is in use there. The marker is gone altogether: a sync knows its folders by the stable ID the store gives each top folder, kept in the database (§6.19), at the cost of one question after a server moves to new disks, and of no recognition at all where a store keeps no IDs. The other names are neutral now (§17.5). Nothing reads the old names any more, and nothing removes them: a `.ferry-id`, a `.ferry-trash` or a `.ferryignore` already in a folder is from now on an ordinary hidden file or folder, synced like one, to be deleted or renamed by hand. An existing sync's next run remembers its folders' IDs without asking; what was in its old trash can no longer be restored from the Trash screen, since the database's record of it points at a folder Ferry no longer treats as its own | The owner, on finding `.ferry-id` on a NAS's shares; `core/crates/ferry-engine/tests/engine.rs` (`spec_6_19_*`), `make test-scenarios COUNT=300`, `make test-smb` |
| 2026-12-28 | A `NavigationSplitView`'s detail column takes a `NavigationStack` inside it for its own, also through a `TabView`. Once that stack has pushed a screen it does not give way: changing which tab the detail shows changed nothing on screen until Back was pressed; a path set from the sidebar while another tab showed was dropped (a sync chosen from Recents showed the list); and setting the path after that crashed in SwiftUI's `NavigationColumnState.boundPathChange`. An earlier round met the same family twice and worked round it each time (panes that are not stacks; a tab view in the detail). The cure is not to use the split view: a sidebar in a stack of its own beside the place, in an `HStack` | The owner on 0.5.0 (306): with a sync's screen showing, a location's row did nothing until Back. Reproduced with the stand-in on the iPad simulator, iOS 27.3, from a running sync and an idle one alike; the crash report names the function. `SidebarMatrixTests` walks every row from every kind of screen |
| 2026-12-28 | The system's `stop.circle` is a square in a whole circle, and beside a running sync it reads as a progress ring at 100%. A Stop that sits where progress is expected has to be the progress | The owner: "it's always showing as 100% (the circle is full)". The app had a true fraction all along and drew it elsewhere |
| 2026-12-28 | A background shell command given a time limit is killed at the limit, and `xcodebuild` under it lives on with nowhere to write: the run finishes and its log stops at the kill. Long runs are started with no limit, and their result is read from the result bundle (`scripts/ios/test-failures.sh`) when the log is short | Three runs whose logs ended mid-compile while the tests went on |
| 2026-12-28 | An SMB server's list of shares says nothing about who may use them. Samba lists every browseable share to every account, a guest included: asked as a guest, the test server offered four shares and admitted the guest to one. The only way to know is to open each (a tree connect), which costs one round trip and is refused with `STATUS_ACCESS_DENIED`. The share list itself is read over the `IPC$` pipe, which works on an encrypted session as well as a plain one | `a_guest_sees_only_the_shares_that_admit_guests` and `a_share_the_account_cannot_open_is_left_out_of_the_list` in `ferry-store/tests/smb.rs`, printing what was offered beside what was listed |
| 2026-12-28 | One SMB session carries any number of open shares, and the `smb2` client allows it: `connect_share` again on the same client, and a `Connection` for each tree. Sixteen listings across two shares ran side by side on one TCP connection. Each share has its own volume serial number (`0xcc06e10e` and `0x4342ea8c` on two shares of one Samba), so file IDs of different shares of one server do not collide there | `shares_are_opened_when_first_used_on_one_connection`, counting connections and tree connects |
| 2026-12-28 | (**No longer so** since 2027-01-01: a store may answer that the place is on another disk, and the queue then copies and deletes.) The operations queue treats a move inside one location as a rename and has no other way: if the store's rename fails, the move fails. So a store that spans things a rename cannot cross (the shares of a server) has to carry out such a move itself, as a copy and a delete; refusing with "not the same device" would have made moving a file from one share to another an error | Reading `ferry-ops/src/queue/copy.rs` (`rename_whole`) before deciding what `SmbServer::rename` answers between shares |
| 2026-12-28 | The timeout layer times a rename, a copy and a delete as one call each: thirty seconds for all of it, where a read or a write is timed by its progress. So a store must never do long work inside one of those calls. A move between two shares done inside `rename` was cut off after the allowance however well it was going, and the retry layer then ran it again over what the first try had left at the destination. Work that is as long as the files are belongs above the layers, made of their reads and writes | `under_the_layers_a_long_move_between_shares_is_done_above_them` in `ferry-store`, on a paused clock: six slow files under a one-second allowance fail as a `rename` under the layers and arrive when moved above them |
| 2026-12-28 | A sheet goes with the view that presents it. The list of what is syncing was presented by the status strip; the strip is removed when the last run ends, and the sheet vanished at that moment, whatever the person was doing in it. A sheet that must outlive what opened it is presented from the app's root, by a flag in a session object. And a stand-in whose sample run is finite makes every interface test that looks at "what is running" a race against it: the test passes on a fast machine and fails on a slow one. `-FerryPreviewPace <ms>` sets the sample's pace, so such a test says how long the run lasts | CI failed `testTheStatusStripSitsAboveTheTabBarAndCoversNothing` after three local passes. A probe test opened the sheet and waited: the sample run ended 19 s later and the sheet, its Done and its Show All Syncs were gone in the same instant |
| 2026-12-28 | An App Intent's identity in Shortcuts is its Swift type name (`persistentIdentifier` defaults to it), a parameter's is its property name, and an enum case's is its raw value. The title, the parameter summary and the phrases are only words: changing them leaves a person's existing shortcuts working. What the system reads is `Ferry.app/Metadata.appintents/extract.actionsdata`, JSON written by the build, with `actions`, `entities`, `enums` and `autoShortcuts` | Renaming "Run Sync" to "Sync Now": `IntentIdentityTests` reads that file from the built app and compares it with the list before the rename |
| 2026-12-28 | `xcodebuild` prints "error: the following command failed with exit code 0 but produced no further output" for a `SwiftCompile` step on most builds of this project, and then succeeds. The line alone is not a failure; the last line of the log is the result | Taken at first for the result of editing a source file during a build; it appeared again in four builds during which nothing was edited, each of which passed its tests |
| 2026-12-28 | "Needs approval" is decided from the last run's result alone, in two places: the core's `awaits_approval` (`ferry-ffi/src/background.rs`) and the app's `SyncsSession.status(of:)`. Forgetting the waiting approval (`forget_approval`) changes neither, so a "Don't Run" cannot be made by clearing it: the sync would still read Needs approval, and background runs would still hold back | Read while sizing audit finding A15; not run |
| 2026-12-28 | An event and what is kept beside the thing it is about go in one order only: forget, then tell. The app reads a folder again the moment it hears of it, within the same millisecond. The marks of a target's folder, kept for 30 seconds, were forgotten after the folder was told of, so Undo of Don't Sync This could leave a row on "not syncing" for good. And something slow to work out, begun before the change, must not be kept when it is ready after it (`Overlays::forgotten` in `ferry-ffi/src/syncs.rs`) |
| 2026-12-28 | On an iPad SwiftUI can call a folder screen's `onDisappear` about 5 ms after it appeared, as the Browse tab comes up, with the screen in plain view, and never call `onAppear` after it. The screen's `.task` is cancelled at the same moment. A screen that stopped listening there missed every later change. So `onDisappear` is believed only when the pane no longer ends at that folder (`BrowsePane.endsAt`): a push or another location has changed that, a false call has not |
| 2026-12-27 | A guard that always trips protects things nobody wrote down. Every first run stopped to ask, and three other rules leaned on that without saying so: no file of a first run was handed to the system to transfer (the hand-over skips any plan a guard holds), a new sync was made with the "show the plan" flag set besides, and eighteen tests in three crates used "make a sync, run it" as their way of getting a stopped run. Letting a safe first run through (D-19) meant finding each and stating it: §6.20 rules 26 and 29 | `only_new_files_of_a_plan_nobody_must_approve_are_handed_over` in `ferry-engine/tests/handoff.rs` failed the moment the planner stopped raising `first_run`; the flag was found by reading `create_sync` |
| 2026-12-27 | A first run is not kept "first" by an outage. A store that stops answering part-way makes items fail; the pass still reaches its end, and the snapshot is trusted from then on (§6.20 rule 21), the failed items having no row. Only a run that is killed, or cancelled, leaves the pair a first run. A test of "a first run cut off part-way" has to kill it | `spec_6_10_a_first_run_nobody_approved_deletes_nothing_when_killed_anywhere`, whose first version used an outage and found the pair already settled |
| 2026-12-26 | Submitting a `BGContinuedProcessingTaskRequest` under an identifier for which no launch handler was registered does not fail: it **ends the app**, with an assertion inside `BGTaskScheduler` (`_handleSubmissionWithoutRegistrationForTaskRequest`), in a simulator too. Info.plist may permit a pattern (`….sync.now.*`), but a handler registered under the pattern itself is not a registration for `….sync.now.12`: the handler is registered for each whole identifier, which for this kind of task may be done at any time before submitting. No unit test met it, because the scheduler is the system's; the interface tests that run a sync over the real core did, five of them, on the first full run | The app's crash reports from that run, each ending in `ContinuedRuns.ask` |
| 2026-12-26 | Swift 6.4.4 crashes, with no error message, compiling a class that implements `NSFilePresenter`'s `accommodatePresentedSubitemDeletion(at:)` in its `async throws` form: the crash is in the thunk made for Objective-C. `xcodebuild` reports only "the following command failed" for the file. The completion-handler form of the same requirement compiles | `apple/Ferry/Services/Background/FolderWatchers.swift`; found by reading the whole build log for "Stack dump" |
| 2026-12-26 | A type in the app named like one of the core's generated types shadows it everywhere in the app module, and the error appears somewhere else: an `enum RunOutcome` made for Shortcuts gave "`PreviewSyncRun` does not conform to `SyncRunProtocol`", whose `wait()` returns the core's `RunOutcome`. New app types take names the binding does not have | The first build with the Shortcuts actions |
| 2026-12-26 | macOS `sed` has no `\b`: `sed -i '' 's/\bName\b/Other/g'` changes nothing and reports nothing. `perl -pi -e` does what was meant | A rename that silently did not happen |
| 2026-12-26 | A pre-signed S3 `PUT` made by the core is accepted by a real S3 server when another program sends it: an upload task of `URLSession`, from a file, with exactly the headers given. The core then finds the file and records it as in step, and the next run copies nothing | `SystemTransferLiveTests` against the local S3 container, in a simulator, with a session of the default configuration (not the background one) |
| 2026-12-25 | In SwiftUI an accessibility identifier set on a container that is not itself an element (a `ZStack`, a `Group`, a row with interactions) **replaces** the identifiers of everything inside it; the outer one wins. `folder.slideshow` on the slideshow's `Group` renamed every control over the pictures, `lock.screen` on the lock screen's `ZStack` renamed the keypad's Unlock button, and a list row's `item.<name>` renames a button inside the row. An identifier goes on a leaf (the scroll view, the heading); a control inside an identified row is found by its label | Three interface tests that could not find controls a person could see; a dump of the test runner's tree |
| 2026-12-25 | With `.tabViewStyle(.tabBarOnly)` the iPad's bar of places along the top is not a `tabBar` to XCUITest: `app.tabBars.count` is 0, and the three places are plain buttons. And a `Button` that exists only to carry a keyboard shortcut (`opacity(0)`, `accessibilityHidden(true)`) is still in the test runner's tree, so counting "buttons that say sidebar" counts it | The iPad sidebar test, first runs |
| 2026-12-25 | `.tabViewStyle(.sidebarAdaptable)` over a `NavigationSplitView` gives an iPad two sidebars side by side, each with its own button: the tab view's and the split view's. Nobody saw it in the simulator pictures, which were all of iPhones; the owner saw it on the first iPad that ran 0.3.0 | The owner's iPad; `apple/build/logs/sidebar-before/` |
| 2026-12-24 | The engine's idea of "Ferry's own names" and the queue's had drifted apart: the queue hid both `.~tmp-` and `.~old-` names, the engine excluded only the first. A replace cut off between its two renames leaves a `.~old-` file that is the only copy of the old content, and a sync would have carried it to the other side as a new hidden file. Making the engine treat it "as a temporary file" would have been worse: old temporary files are deleted at the start of a run. The two names are now defined once (`ferry_store::own`), and a backup is excluded and never cleaned | Reading `filter.rs` beside `ferry-ops/src/names.rs`; `spec_17_5_the_backup_of_a_replace_that_was_cut_off_is_never_synced_or_cleaned` |
| 2026-12-24 | A stand-in for a cloud service has to forget content when its stand-in file goes. The first stand-in for iCloud kept "what is in the cloud" by path and brought it down at the next coordinated read, so a file that had just been written over a stand-in was overwritten by its own old content on the first read. The real service is told by the file system; a fake is told by nobody and has to look | `ferry-store/tests/cloud.rs`, `changes_to_a_file_that_is_not_downloaded_act_on_the_file_it_is`, failing with the old bytes |
| 2026-12-24 | "This version was brought out before" cannot be told from a name unless the name is the version's own. Skipping a held-back version when its first conflict-copy name was taken left the second of two versions held for ever with a namer that only counts. A version is reported until it is marked resolved, and writing it out and marking it are one step of the platform's | The same file, `versions_the_service_held_back_come_out_as_files_beside_the_original` |
| 2026-12-24 | `ferry vault unlock --skip-unreadable` could never have had an effect: every command of the tool unlocks for itself and its keys go when it ends. It was documented as "exercising the call". The flag is on `ls`, `cat` and `get` now, where it reads a damaged vault | Reading `cmd/vault.rs` beside `app.rs`; `a_damaged_vault_is_read_with_skip_unreadable_on_the_commands_that_read` |
| 2026-12-24 | A copy of one damaged file through `Core::copy` succeeded, having copied nothing: the file's kind is *other*, and the at-once copy skips what is not a file or a folder as `special`. The queue's copy failed it, with a sentence about "no content". Both now refuse it as `store.corrupt.damaged` | `stress.rs`, `a_damaged_file_is_refused_by_everything_that_would_read_it_and_can_still_be_deleted`, on its first run |
| 2026-12-23 | **Why a vault's folder could not be listed after a write was cut short**, the note of the same date below. The vault handed its encrypted bytes straight to the location underneath, under the file's real encrypted name, and relied on its callers to use a temporary name where a store shows partial files. Two things were wrong with that. A caller's temporary name is a *cleartext* name: inside the vault it is one more encrypted file, and cut short it is exactly the short file that broke the listing. And not every caller used one (`write_small` did not). The same was true of the `name.c9s` of a long name: half of one made its folder unlistable too. Now the vault itself writes beside the name and renames (§10.4, "Write a file"), and a short file made by anything else is listed as damaged rather than failing the folder ("A file that is not whole") | The tests named in `docs/handoff/engine-fix.md`: a write cut at six lengths under short and long names; a listing made while a body is held half-written; the stress test of the note below, which now accepts no `Corrupt` at all |
| 2026-12-23 | A killed run can leave the snapshot saying more than either side holds: a folder made way for a file (§6.20, 10), its files went to the hub's trash one by one, and the run died after a file was trashed and before its item was closed. The next plan counted the file's leftover row as "something still in the folder", raised a type-changed conflict and renamed the user's new file to a conflict copy: P4 broken by one stale row. A row with nothing on either side holds nothing to lose and is no longer counted | Generated history, seed 1798045758, killed after store call 12; it fails the same way at the commit that first ran the histories, so it was never right. Replayed by `histories_that_once_failed_still_hold` |
| 2026-12-23 | Which of two names a case-insensitive target carries, when two other targets bring `Docs` and `docs`, depends on the order they arrive, and an interruption changes the order (§6.20, 22). It is the several-targets order dependence again, without a conflict being counted, which is why the generated histories took it for a broken P4 | Generated history, seed 2689 (three targets, the first ignoring case), killed after store call 57; `spec_6_20_which_of_two_colliding_names_a_target_holds_depends_on_the_order` plays both orders |
| 2026-12-23 | "A file there with the source's size and time is the copy" (§9.7) is true often enough to skip a copy and not often enough to delete on: a resumed move met the file it had been asked to *replace*, five bytes long and made in the same second as its own source, took it for its copy and deleted the source. The content being moved was then nowhere. The same note as 2026-12-22's on matching by size and time, met in the queue | `ferry-ops`'s property test `an_interrupted_move_resumes_to_the_same_end` at 4,000 cases; the input is kept in `tests/model.proptest-regressions` and by hand in `a_resumed_move_checks_the_content_before_it_trusts_size_and_time` |
| 2026-12-23 | A replace whose last step was lost (the old file moved aside, the new one in place, the connection gone before the old one was removed) could not be resumed: the resumed replace moved the target aside under the same hidden name, found the name taken, read that as "something appeared since we looked" and gave up after three tries. The hidden name is the job's own, so finding it taken can only mean the earlier attempt | The same property test, the input the owner's run found; `a_resumed_replace_is_not_stopped_by_the_backup_its_first_run_left` |
| 2026-12-23 | proptest looks for an integration test's saved failures beside the test's source, `tests/<name>.proptest-regressions`, not under `proptest-regressions/`; a file anywhere else is silently not read. Proved by breaking the fix and watching the saved input fail first | `core/crates/ferry-ops/tests/model.proptest-regressions` |
| 2026-12-23 | Asking for a vault's status counted as using it: `vault` and `vaults` read the unlocked vault's settings through the same door every file call goes through, which is where the idle clock is reset. A screen that shows a vault and asks again whenever something changes therefore kept it from ever locking for idleness (§10.5). Reading the settings no longer resets the clock | The idle test in `ferry-ffi`'s `stress`, which waited for the lock by asking for the status every 10 ms and never saw it |
| 2026-12-23 | A write into a vault that is cut short (the vault locks, the app is stopped) on storage without atomic writes, which a device folder is, leaves an encrypted file shorter than a header, and until it is gone the folder it is in cannot be listed at all: §10.4's rule for an entry that cannot be read. With the browsing option that skips such entries the folder lists, but the file is invisible and so cannot be deleted from Ferry either. Also seen in passing, for the moment a file is being written: a listing of its folder made in that moment answers `Corrupt`. Not changed here, because the rule is a decision; the name of such a file does decrypt, so it could be listed with what it holds and fail only when read | `listings_writes_and_the_lock_race_and_every_call_is_answered` in `ferry-ffi`'s `stress`: after 150 locks under two writers, `Inbox` answered `Corrupt` naming a file a locked write had left |
| 2026-12-23 | **Why a vault just unlocked stopped answering**, the note of the same date below. A connection lets four requests through at a time (ARCHITECTURE §6.4), and an open listing counts as one until it is read to the end. A vault listed a folder by holding the listing of the encrypted folder open and, for each name in it, asking the same connection for more (the folder's own ID file, a long name's file). Four listings at once held all four places and each waited for a fifth that only one of them could give up: none ever finished, the time limit never ran because it starts only once a request is let through, and every later request to that place queued behind them for good. One at a time it cannot happen, which is why the app's turn-taking hid it. Fixed twice over: the vault reads the encrypted listing to its end before asking for anything else, and the limit itself no longer lets a connection wait for itself (a request made from inside another shares its place, and when nothing on the connection has moved for two seconds while requests wait, one is let through). A copy within one connection had the same shape, a write holding a place while its body asked for a read, and is covered by the same rule | `ferry-ffi`'s `stress` tests: four listings of a vault just unlocked hung in the first round of 300 before the fix, on the real runtime with device folders, and all 300 rounds answer after it; with the vault's fix taken out again, `the_vault_never_holds_one_request_open_while_asking_for_another` fails |
| 2026-12-23 | **Why a folder listed from the cache did not show what a job had just done**, the note of the same date below. Two listings of the same folder can be in flight at once: the one a screen asked for before the job wrote, and the one asked for after. Whichever was *read from the store* first could be *kept* last, so the older listing replaced the newer and was then served as fresh. A listing is now kept only if nothing was dropped for that location while it was being read. Separately, a job that failed or was cancelled part-way announced nothing though it had written, and a sync's run announced no folder at all; both now say which folders they wrote into, once each | `a_listing_read_while_its_folder_was_changing_is_not_kept` in `ferry-ops`, `a_folder_listed_from_the_cache_shows_what_a_job_just_did` and `folders::tests` in `ferry-ffi` |
| 2026-12-23 | On an iPhone 18 Pro the keyboard covers the end of New Vault's form and, after one wrong password, the Unlock button of the unlock sheet; on a Pro Max both fit. A button under the keyboard still answers `isHittable`, because the keyboard is another process's window, and a tap on it types a letter: this was the vault test that failed in CI and passed on a larger simulator. New Vault's form now puts the keyboard away when it is scrolled, the unlock sheet brings Unlock back above the keyboard when it refuses a password, and the tests take a control under the keyboard as out of reach | The gate on its own simulator, after every vault test had passed on a larger one |
| 2026-12-23 | `performAccessibilityAudit` is not steady about clipped text and Dynamic Type. Of the same screen, still, with the same data, it said "text clipped" of "Run Now" and "Dynamic Type font sizes are partially unsupported" of five labels in one launch and nothing in the next, while the picture taken beside it at the largest size showed every one of them whole and scaled. Three passes in one launch agree with each other; two launches do not. The audit test therefore fails on descriptions, hit regions, traits and unreachable elements, and keeps contrast, clipped text and Dynamic Type as notes beside each screen's picture. An issue's element may also be gone by the time it is reported, and asking it for its label then fails the test: ask `exists` first | Running `AccessibilityAuditTests` five times over one build |
| 2026-12-23 | With nothing running and nothing failed the toolbar's transfers ring is hidden, and it was the only way into Transfers: a job that had finished could not be looked at. The folder's menu now has Transfers | The first-hour interface test, which went to look at the queue after a quiet hour |
| 2026-12-23 | "Private in Ferry" makes its folder when it is chosen, which is before most people name the sync, so it was called after the suggestion: "On My iPhone (Private in Ferry)". It is renamed after the sync when the sync is saved, unless another sync uses it | The same test, once it named the sync last as a person does |
| 2026-12-23 | Several listings of one vault asked for at the same moment, just after it is unlocked, are none of them answered, and nothing asked of that vault afterwards is answered either: two runs in six with six folder screens on the vault (four on its top folder, two on a folder inside), after a queued copy and delete. One listing at a time never showed it (eight runs in eight). The app therefore gives a vault's listings one turn at a time (`LiveCore.browse`); the cause is in the core and is still to be found | `VaultLiveTests`, "Several screens on a vault all get an answer when it is unlocked", written after the interface test of a vault stayed on "locked" with the right password |
| 2026-12-23 | A folder screen that had been left went on following the core's events and asking for its listing at each one: five screens deep, every lock and unlock asked five times. `.task` ends when a screen goes but a `Task` the model started itself does not; the screen now stops its model in `onDisappear` and the model asks again when it is back | The trace of the same test: one event, six identical requests |
| 2026-12-23 | A sync's run writes into folders and says `folderChanged` for none of them, so a folder Browse had listed before the run showed what it held before. After `syncRunFinished` Browse asks for every folder in full the next time it is shown | The interface test of a vault as a sync's target: the plan said fifteen files copied and the vault's folder showed none |
| 2026-12-23 | A ternary of two string literals passed to a `LocalizedStringResource?` parameter puts only one of them in the string catalogue. The app builds and runs, and the other string can never be translated. Two `return`s in a function typed `LocalizedStringResource` extract both | The vault row of the sync folder picker, found while bringing the catalogue in step |
| 2026-12-23 | S3 keeps no empty folders (§8), so New Folder there succeeded and showed nothing: the store had nothing to list. The app now opens the new folder, which says a folder on this kind of storage exists once something is in it | Adding the local S3 test store from Add Location in the real app and making a folder |
| 2026-12-23 | After a queued copy into a vault, `browse` of the vault's folder with `cache_then_refresh` keeps answering with the listing from before the copy, stamped with a new time and `from_cache: false`, although the core has announced `folder_changed` for it and the file is there (`read_head` reads it). `browse` with `refresh` shows it, and from then on so does everything. The iOS app therefore asks with `refresh` for any folder the core said had changed, the next time it is shown (`StaleFolders`). A plain folder was not seen to do this | `VaultLiveTests` in the iOS unit tests, written after the interface test of a vault could not find a file it had just copied in |
| 2026-12-23 | A transfer in or out of a vault carries no source paths (they are sealed, §10.5), so a title built from their count read "Copied 0 items". Such a job is now told by its kind: "Copied files" | The Transfers sheet of the real app after copying one file into a vault |
| 2026-12-23 | An interface test's tap on a switch does nothing when it lands while the form is still coasting from the drag that brought the switch into view: the form takes the tap as "stop". This was the whole cause of `testAVaultIsCreatedLockedAndUnlocked` failing ("vault.created.title did not appear"): the acknowledgement never went on, so Create Vault never became available. The drag now ends with a hold (`press(forDuration:thenDragTo:withVelocity:thenHoldForDuration:)`), and a flip is checked by the switch's value | The test's own screen recording: the switch off, the keyboard up, forty seconds of nothing |
| 2026-12-23 | A context menu taller than the screen scrolls, and its lower items exist for an interface test but cannot be tapped until scrolled to. Adding the sync actions to the file menu pushed Delete below the edge on an iPhone 18 Pro. Tapping the status bar does not close a context menu; tapping the dimmed area beside it does | `VaultFlowTests` and `IntegrationFlowTests`, after `SyncEntryMenuItems` joined the menu |
| 2026-12-23 | Selecting the name in a rename sheet a fixed moment after it appears races the keyboard: on a slow machine the selection can land after the first typed letters and replace them. The name is now selected when the field reports that editing began (`UITextField.textDidBeginEditingNotification`), which is before any key can arrive | Reading `NameSheet` for why CI's rename test failed on a slower runner. The race was not reproduced on this Mac |
| 2026-12-23 | Under `set -o pipefail`, `printf '%s' "$text" \| grep -q pattern` fails now and then although the pattern is there: `grep -q` leaves at the first match, `printf` is killed by the closed pipe, and the pipeline reports the kill. A here-string or a file has no first half to kill | `scripts/ios/release-check.sh` skipping a check at random; shellcheck names it SC2337 |
| 2026-12-23 | Dropping an asynchronous call does not stop the thread it started. The device store creates a file on a blocking thread; a write that was cancelled (a save given up, a transfer cancelled) was dropped, its caller removed the temporary file, found none, and the thread then created it: a `.name.~tmp-…` file left for good, about once in a few hundred cancellations and more often on a busy machine. The thread that makes the file now learns that its call was dropped and removes what it made (`Unwanted` in `ferry-store/src/backend/device/mod.rs`). Any store that does its work on another thread owes the same care | A save test that passed alone and failed once under `make core-test`; then `a_save_given_up_at_any_moment_leaves_no_temporary_file_on_a_real_disk`, which gives up 300 saves and failed on the first run |
| 2026-12-23 | The engine does not leak, and the 413 MB "whole process" figure was not the engine's. With the database on disk and both sides real folders, what the engine holds between runs is 0.3 MB and does not move over six previews and three runs of 100,000 files a side; its peak is 121 MB in a preview and 140 MB in a first run. The process's resident size is 171 to 243 MB at the same moment and differs by 70 MB between two identical runs: the allocator keeps freed pages, so resident size measured after a peak says little about what is held. A counting allocator in the test binary is what told the two apart (§23) | `engine_memory_on_disk` in `core/crates/ferry-engine/tests/bench.rs`, with the `cap` crate as the global allocator, run twice; `vmmap` on the earlier in-memory measure |
| 2026-12-23 | Cargo builds one set of features for a whole workspace build, so `clippy --workspace` with the API crate's defaults (every backend) never compiles the code that stands in for a backend that was not built, nor a backend without its neighbours. Linting the store and the API with no backend and with each alone found test code in the shared HTTP mock that a Drive-only build never reads: a `-D warnings` failure nobody had seen | `make core-lint-features`, the first time it ran |
| 2026-12-23 | Adding the second migration made every *new* database start life with a backup: the rule "copy the file aside before each migration after the first" also held for a file that had just been created and held nothing. A new installation got `ferry.db.before-v2`, a copy of an empty schema-1 file. A file that held no schema is now never copied (ARCHITECTURE §8) | Adding migration 2 to `ferry-db` and looking at what a new data folder then held |
| 2026-12-22 | `xcodebuild -exportArchive` packs the `.ipa` with `/usr/bin/rsync`, which starts its other half as plain `rsync` from `PATH`. With Homebrew's rsync installed that is a different program, which rejects Apple's `--extended-attributes`, and the export ends with only "Copy failed". `scripts/ios/release.sh` puts the system directories first in `PATH` for that command | `make ios-export` failed after signing had succeeded; `IDEDistributionPipeline.log` in the `.xcdistributionlogs` bundle named rsync 3.4.3 |
| 2026-12-22 | Automatic signing authorised by an App Store Connect API key works with Xcode 27.3: archive and export with `-allowProvisioningUpdates -authenticationKeyPath/-authenticationKeyID/-authenticationKeyIssuerID` registered the iCloud capability on the App ID, created the profiles, signed the export with Apple's cloud-held distribution certificate, and `altool --validate-app` accepted the package. It also worked with an empty home folder (`CFFIXED_USER_HOME`), so with no Xcode account and no cached profile, though the Mac's keychain already held a development certificate. A runner with an empty keychain is not yet tried | `make ios-archive ios-export ios-validate` on the development Mac. Nothing was uploaded |
| 2026-12-22 | A new API key was refused by `xcodebuild` ("Authentication failed: Make sure a bearer token was provided, it is properly configured and signed, and it has not expired") forty minutes after it was made, while the App Store Connect API accepted a token from the same key. Ten minutes later `xcodebuild` took it. The cause was not established; a delay before a new key reaches the signing service is the likeliest. `IOS_SIGNING=account` signs with the account in Xcode meanwhile | Two failed archives, then a successful one with nothing changed |
| 2026-12-22 | Xcode 27's `altool` wants `--upload-package <ipa> --api-key <id> --api-issuer <id> --p8-file-path <file>` (and `--validate-app` likewise). `altool --list-providers` does not accept an API key at all | `xcrun altool --help` in Xcode 27.3, and running them |
| 2026-12-22 | Xcode 27.3 came with no iOS 27 simulator runtime on this Mac: only iOS 26.5 was installed, and an app with a deployment target of 27.0 cannot be installed on it. `xcodebuild -downloadPlatform iOS` fetched iOS 27.3 (about 9 GB). The device names differ by runtime ("iPhone 18 Pro" exists only on 27), so `scripts/ios/sim.sh` picks a simulator by runtime, not by name, and `make doctor` checks for the runtime | The first `make ios-run` found no usable simulator |
| 2026-12-22 | The Rust core runs inside the iOS app on the simulator (V-02, in part). With the core started, its runtime's four workers parked and the event stream open, the app's footprint is 25 MB (`footprint <pid>`; the app's own Diagnostics screen read 23.8 MB), debug build, iPhone 18 Pro simulator, iOS 27.3. Built for release at `opt-level = "s"` with full LTO the static library is 8.8 MB for the device and 8.7 MB for the simulator (`z`: 8.9 MB; `3`: 9.8 MB), and the signed app's executable is 1.06 MB in a 1.27 MB `.ipa`, because the linker keeps only what the shell calls today. None of this is a device measurement, and none is inside an extension's limit | `make ios-run`, `make ios-test`, `make ios-export`; sizes with `stat` |
| 2026-12-22 | UniFFI 0.33.0, as found: an exported `async fn` is polled on the caller's thread, with no Tokio context, so each hands its work to the core's runtime; `#[uniffi::export(with_foreign)]` is deprecated in favour of `#[uniffi::export(foreign)]`; foreign traits with async methods work through `#[async_trait]`; a record can hold a foreign trait object; methods can be exported on records and errors; dropping a returned object in Swift runs its Rust `Drop`, so a subscription that cancels on drop must be kept by the app. The generated Swift compiles in Swift 6 mode with complete concurrency checking | Writing `ferry-ffi` and `apple/FerryTests/BoundaryTests.swift`; one test failed until it kept its subscription |
| 2026-12-22 | Generated Swift names share one namespace with everything the app imports. A core type called `Environment` collides with SwiftUI's and `Subscription` with Combine's; they are `DeviceEnvironment` and `EventSubscription`. `uniffi-bindgen-swift --xcframework` writes a module map for a framework named after the crate; Ferry passes `--module-name` and `--modulemap-filename module.modulemap` and puts the header in its own folder inside `Headers/`, so a second XCFramework could never clash | Compile errors in the app; a module that could not be imported |
| 2026-12-22 | A SwiftUI `Label` as the value of a `LabeledContent` inside a `Form` row grows the row to about 175 points and moves the separator. An `HStack` of an image and a text does not | The self-test rows pushed the Run button off the screen and failed the interface test |
| 2026-12-22 | `xcodebuild` prints a failed Swift compile as one line of many kilobytes. The `ios-*` targets cut lines over 1,000 characters unless `VERBOSE=1` | The first compile error |
| 2026-12-22 | `tokio::fs::File::write_all` returns before the bytes are in the file: Tokio copies them to a buffer and writes on another thread. A write that fails part-way and returns without `flush` loses the last chunk it accepted. The device backend flushes before reporting any failure | A test expected the bytes that had arrived to be on disk after a failed write and found one chunk fewer |
| 2026-12-22 | On macOS 27 a temporary folder on APFS probes as: names matched without case and without Unicode form, modified times kept to the millisecond or finer, a half-written file visible to a reader, stable file numbers, usage from `statvfs`. This is what `DeviceStore::new` declares on Apple systems; an iPhone's own storage is expected to match but has not been probed | Running `probe()` on the build machine |
| 2026-12-22 | A store that ignores case must still treat a rename of a path to exactly itself as doing nothing. The simulated store respelled the file to the case the caller typed; a real folder leaves the name alone. Found, and fixed in the simulated store | A property test that drives the simulated store and a real folder with the same random calls |
| 2026-12-22 | A value borrowed across an `.await` inside an `async-trait` method must be `Sync`, or the method's future is not `Send`. A write's `Body` holds a boxed stream, which is `Send` only, so it sits behind a mutex that is never contended | The retry layer would not compile |
| 2026-12-22 | rustfmt's default heuristics break a call across lines once its arguments pass 60 columns, whatever `max_width` is. Code that looks wrapped at 80 with `max_width = 100` is formatted correctly | Suspecting `rustfmt.toml` was being ignored |
| 2026-12-22 | Cargo in Rust 1.100 also warns on an entry in `[workspace.dependencies]` that no crate inherits (`cargo::unused_workspace_dependencies`). Add a dependency in the same change as its first use | A dependency added a few minutes ahead of the code |
| 2026-12-22 | The versions `ferry-store` depends on all resolved as written: `tokio` 1.55, `async-trait` 0.1.92, `bytes` 1.12, `futures-core` and `futures-util` 0.3.34, `rustix` 1.1, `unicode-normalization` 0.1.26, `sha2` 0.11, and for tests `proptest` 1.12 and `tempfile` 3.27. `rustix` has the exclusive rename on Apple systems, Linux and Android alike | `cargo search`, then building |
| 2026-12-22 | macOS ships GNU Make 3.81 and bash 3.2. The Makefile and every script are written for those versions: no `.ONESHELL`, no `$(file …)`, no associative arrays | Building the scaffolding on macOS 26 |
| 2026-12-22 | A comma inside a `$(call …)` argument silently splits the argument in GNU Make. Helper text passed to `say`, `pending` and `skip` must not contain commas | A step heading printed half its text |
| 2026-12-22 | Cargo in Rust 1.100 warns on a path dependency that no code names (`cargo::unused_dependencies`), and `make core-lint` treats warnings as errors. A crate whose dependency exists to state the design names it with `use ferry_store as _;` | The first build of the empty workspace |
| 2026-12-22 | The deployment target is iOS 27.0, and a deployment target cannot be newer than the SDK. Xcode 26 can upload to TestFlight but is not expected to build Ferry; `make doctor` warns below Xcode 27. Not yet tested, since no app project exists | Reasoning from D-14; the scaffolding machine has Xcode 26.5 |
| 2026-12-22 | `minio/minio:latest` could not be resolved on Docker Hub or quay.io from the scaffolding machine. The local S3 test store is rclone's `serve s3` instead, which is a small subset of S3; real providers must be tested too (ROADMAP §2) | `docker manifest inspect` |
| 2026-12-22 | `cargo-ndk` has no Homebrew formula; `make setup` builds it with cargo. `cargo-deny`, `cargo-audit` and `git-cliff` install from Homebrew in seconds | Running `make setup` |
| 2026-12-22 | The official Cryptomator tool writes an empty file as a bare header, 68 bytes with AES-GCM, with no chunk after it. It writes a folder's `dirid.c9r` backup as a header and one chunk, even for the root, whose ID is empty (96 bytes). Ferry writes both the same way, and reads an empty file in either form | Looking at vaults made by `cryptomator-cli` 0.7.1 |
| 2026-12-22 | A shortened name is 32 characters: the SHA-1 in Base64 URL form **with** its `=` padding (28), then `.c9s`. Encrypted names keep their padding too. The threshold of 220 counts the whole stored name, `.c9r` included, so a name of 146 bytes is the longest stored unshortened | A test that assumed 27 + 4 failed against the official fixtures |
| 2026-12-22 | `cryptomator-cli` (0.7.1) can make a vault but only with AES-GCM; it has no cipher option. Given a vault whose settings say `SIV_CTRMAC`, it reads and writes it correctly. Its `unlock` with `--mounter=org.cryptomator.frontend.webdav.mount.FallbackMounter --loopbackPort=N` serves the unlocked vault over WebDAV on the loopback address without mounting anything or needing macFUSE, which is how the fixtures are made and how `make vault-official` checks Ferry's vaults | Making the fixtures on macOS 27 |
| 2026-12-22 | oxcrypt is not on crates.io; it exists only as a git repository, with a large dependency tree of its own. A vault it creates keeps its master key at `masterkey/masterkey.cryptomator`, which is not where the format or the official apps put it. `deny.toml` refuses git sources, so it cannot be a test dependency of the core as ARCHITECTURE §13.3 planned | `cargo search`, and reading its repository |
| 2026-12-22 | `openssl enc -id-aes256-wrap` cannot read from a pipe ("Unstreamable cipher mode"); key wrap needs real files | Writing the fixture script |
| 2026-12-22 | Google lets only a **Desktop-type** OAuth client redirect to a loopback address; the loopback flow has been blocked for iOS, Android and Chrome-app clients since 2022. Signing in from a terminal (`make drive-login`) therefore needs its own Desktop-type client beside the app's iOS-type one. Google's page for this flow is now titled "OAuth 2.0 for Desktop Apps" and no longer documents the raw iOS flow at all; it points to its own sign-in library instead | Reading Google's OAuth documentation; not yet tried with a client |
| 2026-12-29 | Google registers a pair of Android package name and signing certificate in one project only, across all of Google Cloud and Firebase. A client that every user makes for themselves therefore works for one user of a published APK. An iOS client has no such limit on its bundle ID that Google documents. Read, not yet tried ⚠ V-48 | support.google.com/firebase/answer/6401008 |
| 2026-12-29 | Google's console, seen signed in: **Publish app** cannot be pressed until Branding has a home page and a privacy policy address, and saving those needs their domain under Authorized domains. An Android client is made without the custom address scheme; it is switched on afterwards, in the client's own page, where Google asks once more and calls it not recommended for Android clients. An Android and an iOS client can be in one External project | The owner's console; no sign-in was tried |
| 2026-12-29 | An Android client made since late 2023 refuses a custom address scheme until "Enable custom URI scheme" is switched on in its advanced settings. The same page of Google's says such schemes are no longer supported on Android and also gives the package name as a form of one. Read, not yet tried ⚠ V-03 | developers.google.com/identity/protocols/oauth2/native-app; developers.googleblog.com, 2 October 2023 |
| 2026-12-22 | Google's console now offers a third audience beside Internal and External: **Personal**, limited to the one account that created the project, with no verification, no 100-user cap, no 7-day token expiry and no unverified-app screen. It cannot be changed afterwards, and any other account is refused with `client_user_mismatch`. For someone syncing only their own Drive it is the shortest route (D-10). Read in Google's help, not yet tried ⚠ V-03 | support.google.com/cloud/answer/15549945 |
| 2026-12-22 | The consent screen is no longer one page. It is **Google Auth Platform** with Branding, Audience (where the publishing status is), Clients, Data Access (scopes) and Verification Center. The owner found that Publish is refused until Branding has a home page and a privacy policy address | Google's documentation, and the owner making Ferry's first client |
| 2026-12-22 | A Drive listing may return a page with no files and a `nextPageToken`. "Nothing came back" means the end only when there is no token. Ferry's check for an empty folder before trashing it asked for one item and believed an empty first page; it now follows the token | The conformance suite against a fake Drive made to return a short first page: a non-empty folder was trashed |
| 2026-12-22 | Drive's search `name = 'x'` ignores case, and a folder's `modifiedTime` moves when its children change. So a lookup by name filters to the exact name afterwards, and of duplicate folders Ferry takes the oldest created and not the newest modified | Google's search reference; reasoning about which duplicate a path should mean (§8.5) |
| 2026-12-22 | Drive v3 has no conditional write: no ETag, no `If-Match`. `headRevisionId` changes only when content does, while `version` also moves on renames and metadata; the first is the version tag. A `files.copy` is stamped with the time of the copy unless the request names a `modifiedTime`, so Ferry sends the source's | Google's API reference; the copy behaviour is as modelled in the fake and is to be confirmed by `make test-drive` |
| 2026-12-22 | For an installed app Google documents the client secret as optional and always returns a refresh token on the first exchange; `access_type=offline` is a web-server setting. A refresh token dies after 7 days while the consent screen is in Testing, after six months unused, or when the account passes 100 live tokens for one client | Google's OAuth documentation |
| 2026-12-22 | reqwest 0.13 with its `rustls` feature verifies servers through `rustls-platform-verifier`, which on Android must be initialised from Java. The Drive backend does not rely on it: it uses the shared client in `backend::net`, with the root list compiled in (ARCHITECTURE §7.8) | Reading reqwest's features while choosing the HTTP stack |
| 2026-12-22 | Naming an `[[example]]` in a crate's manifest before its file exists stops Cargo reading the manifest, which breaks the build for every agent in the checkout until the file is written. Write the file first | Thirty seconds of a broken shared tree |
| 2026-12-22 | rclone stores a file's modified time in S3 user metadata under the key `mtime` (`X-Amz-Meta-Mtime`), as seconds since 1970 in decimal with up to nine places and trailing zeros removed; a missing or unreadable value falls back to `LastModified`. rclone's own S3 server applies the header as the file's time. This settles V-04 | rclone `backend/s3/s3.go` (`metaMtime`) and `ncw/swift` `meta.go` at commit 8c74101; then `rclone lsjson` on an object Ferry wrote, and Ferry reading one `rclone copyto` wrote |
| 2026-12-22 | OpenDAL 0.60 is published as separate crates. Ferry takes `opendal-core`, `opendal-service-s3`, `opendal-http-transport-reqwest` and `opendal-executor-tokio` (all Apache-2.0, minimum Rust 1.95), not the `opendal` facade, and hands it Ferry's own `reqwest` client so that one TLS setup serves every HTTP backend | Reading the crates; the first build |
| 2026-12-22 | A `HEAD` that S3 refuses has no body, so a 403 does not say whether the key is wrong or the object is forbidden. Ferry asks a one-key listing, whose refusal carries the code (`SignatureDoesNotMatch`, `InvalidAccessKeyId`) | A wrong secret came back as a permission error on `stat` and a sign-in error on `list` |
| 2026-12-22 | S3 listings give `LastModified` to the millisecond and `HEAD` gives whole seconds (rclone's server; AWS documents the same shapes). Ferry cuts both to the second so that a listing and a `stat` agree | The conformance suite's check that `stat` and `list` tell one story |
| 2026-12-22 | OpenDAL treats a read whose range runs past the end of the object as a failure (`reader got too little data`), where S3 itself answers with what there is. Ferry asks the size first for a range with an end | The conformance suite's range checks |
| 2026-12-22 | rclone's `serve s3` (1.76) honours `If-None-Match: *` and `If-Match` on `PUT` and on completing a multipart upload, answers 500 `InternalError` when two uploads create the same folder at the same moment, and without `--no-unicode-normalization` finds a name under either Unicode form while storing both. The test stores now run with that flag | The probe, the conformance suite, and the server's log (`Dir.Rename error: file does not exist`) |
| 2026-12-22 | A request abandoned on the client can still complete on the server. A folder rename on S3 that stopped at the first failed copy left objects at the destination; it now waits for every copy before undoing them | The retry layer repeated a rename and found the destination already there |
| 2026-12-22 | `std::io::Error::source()` returns the source of the error it wraps, not that error. A TLS failure that hyper carries inside an I/O error is found only by also looking at `get_ref()`; without that, an untrusted certificate read as "unreachable" and would have been retried for ever | The certificate test against a private authority |
| 2026-12-22 | `webpki-roots` (Mozilla's root list) is under CDLA-Permissive-2.0, a data licence. `deny.toml` allows it for that crate alone | `make core-deny` |
| 2026-12-22 | rclone's `serve webdav` (and anything else built on Go's `x/net/webdav`) answers 423 Locked to a request that touches a folder another request is creating. Ferry makes missing folders one at a time and waits out a 423 on requests that can be sent again | The conformance suite's concurrent writes |
| 2026-12-22 | rclone's `serve webdav` offers Basic only; ignores `If-Match` and `If-None-Match` on `PUT` and overwrites; refuses `MOVE` and `COPY` onto an existing name with 412 under `Overwrite: F`; takes a modified time from `X-OC-Mtime` on `PUT` and from a `PROPPATCH` of `lastmodified` but refuses one of `getlastmodified`; answers `GET` on a folder with 200 and a web page; and reports no quota over a local folder | `curl` against the test store, then the probe |
| 2026-12-22 | quick-xml 0.42 delivers `&amp;` and its kin as separate `GeneralRef` events, not inside the text event, and names are `&str` when reading from a string. Ferry collects the raw text of an element and unescapes it once at the end tag | A multistatus parser written from memory of an older version did not compile |
| 2026-12-22 | A player's second request arrives before the first one's block is back from the store. With an 80 ms store and the 14 requests a player makes to open a film and seek twice: no cache, 14 store reads and 1.1 s; reading the block around each small request, 9 reads and 0.8 s, because requests for a block already on its way went to the store again; with requests for the same block sharing one fetch, 3 reads and 0.25 s. The loopback player does the last | `cargo test -p ferry-serve --release --test bench -- --nocapture`, before and after the change |
| 2026-12-22 | The loopback player needed no new crate. `hyper` 1.13, `hyper-util` 0.1.22, `http` 1.6, `http-body` 1.1 and `httpdate` 1.0.4 were already in the lock file through `reqwest`, and the lock file changed only in `ferry-serve`'s own list. `axum` 0.8 (ARCHITECTURE §14) was not used: the server's addresses are a handful of fixed prefixes | Comparing `Cargo.lock` before and after; `make core-deny` |
| 2026-12-22 | hyper notices a client that has gone away even while it is waiting for the next piece of a response from the store, and drops the response body, which drops the store's stream. Nothing else is needed to cancel a store read when a player disconnects or seeks. hyper also answers an oversized request head with 431 and an unparseable one with 400 by itself | `a_player_that_disconnects_cancels_the_store_read` and `nonsense_and_oversized_requests_are_turned_away` in `ferry-serve` |
| 2026-12-22 | `watch::Receiver::wait_for` returns a guard that is not `Send`. Used directly as a branch of `tokio::select!` it makes the whole task impossible to spawn; wrapped in a small `async fn` that returns `()` it is fine | The listener would not compile |
| 2026-12-22 | The loopback player measured, release build, Apple M4 Pro, the store in memory, **the machine busy with other builds throughout** (load average 30 to 110): one connection streamed a 1 GiB file at 0.4 to 5.7 GiB/s over five runs; a 4 KiB ranged request on an open connection took 26 to 49 microseconds at the median; the first byte after a seek arrived 1 to 2 ms after the store's own answer. No phone, no real player and no real store has been measured | `cargo test -p ferry-serve --release --test bench -- --nocapture`, five runs |
| 2026-12-22 | The `smb` crate (0.13.0) cannot be Ferry's SMB client: `cargo audit` fails on it (RUSTSEC-2023-0071 in `rsa`, through `sspi`); it cannot list shares on Samba 4.23, which refuses its RPC bind; after a dropped connection the client stays dead; and it reports a wrong password as "message not signed", the same as a broken server. `smb2` 0.44.0 has none of these | The phase 1 spike: one harness for both clients against Samba in a container |
| 2026-12-22 | Both pure-Rust SMB clients build for `aarch64-apple-ios` and `aarch64-apple-ios-sim` and pass `cargo check` for `aarch64-linux-android`, and so does `ferry-store` with its `smb` feature. Nothing has been run on a phone | Cross-compiling on the build machine |
| 2026-12-22 | A server set to map failed sign-ins to guest (Samba's `map to guest = bad user`, common on a NAS) answers an unknown user name with a working guest session. `smb2` refuses a guest session it did not ask for, and Ferry reports `Auth` | A mistyped user name against the Samba container |
| 2026-12-22 | A guest SMB session has no key, so it is neither signed nor encrypted, on every dialect. Requiring encryption of a guest cannot work | The session facts of a guest sign-in, as `Guest` and with no account |
| 2026-12-22 | `smb2` always writes the characters Windows forbids as private-use characters (U+F001 to U+F029, the macOS scheme) and turns them back when listing. Ferry refuses such names before they reach it, and re-encodes listed names, so that a name is never rewritten | Writing `What?.txt` and finding another name on the server |
| 2026-12-22 | An SMB directory listing carries index numbers only when asked for the ID form of the listing (`ListOptions::index_numbers(true)` in `smb2`); the volume serial comes from a separate query on the root | Entries with no stable ID in the first listing |
| 2026-12-22 | Samba says `STATUS_NOT_A_DIRECTORY` both for listing a file and for a path that runs through a file. Ferry looks once more to tell a conflict from a path that leads nowhere | The conformance suite |
| 2026-12-22 | A file deleted over SMB while any handle to it is open is only marked: it vanishes when the last handle closes, and until then deleting its folder fails with `STATUS_DIRECTORY_NOT_EMPTY` and opening it with `STATUS_DELETE_PENDING`. A handle whose close is abandoned half-way stays open until the connection ends | A test that read a file, kept the finished stream, and could not remove its folder |
| 2026-12-22 | `smb2` probes a quiet server every 5 seconds and treats three unanswered probes as proof of silence, so a response deadline shorter than 15 seconds is stretched to 15 unless the probe interval is shortened with it | A 2-second deadline that took 15 seconds to fire |
| 2026-12-22 | On Samba the index number is the inode number: an ID was given to a different file within 20 create-and-delete rounds, and replacing a file through a temporary name changes the ID at that name. Across rename, move, overwrite in place, setting the time, reconnection and a second client the ID held | `make test-smb`, the stable-ID test (V-17) |
| 2026-12-22 | An unoptimised build encrypts SMB at 2 to 8 MiB/s on a laptop; the same code built for release moved a 64 MiB file at 85 MiB/s up and 147 MiB/s down, signed and encrypted, to a container on the loopback address. Neither number says anything about a NAS or a phone | The large-file test, run both ways |
| 2026-12-22 | A failed call may have done its work. Making every single store call of a move fail *after* taking effect showed three ways a replace went wrong without losing a byte: the old file stayed under its hidden backup name, a backup was left beside a finished replace, and a resumed keep-both move found its own earlier copy and forgot to delete the source. A replace now asks the store what is there after any failed step | `ferry-ops/tests/faults.rs`: 1,140 runs, one injected failure each, five kinds of failure |
| 2026-12-22 | The `zip` crate (9.10) keeps one entry for each name: of two entries with the same name in an archive, one is in its index. An archive therefore cannot make Ferry write one name twice, even under "replace" | A hand-written archive with two `a.txt`: one write reached the store |
| 2026-12-22 | 10,000 entries in one folder cost `ferry-ops` 7 ms to list, cache, sort and page in a release build (61 ms unoptimised); a re-sort is 4 ms; the first rows of a streamed listing arrive in 2 ms; the same folder from the database cache after a restart takes 5 ms. 10,000 real files on an internal SSD: 41 ms cold. The store was in memory or local: the network's share of the one second in §23 is not in these numbers | `cargo test --release -p ferry-ops --test timing -- --nocapture`, Apple M4 Pro, other builds running |
| 2026-12-22 | The time a thumbnail was last used is rewritten at most once an hour (`ferry-db`), so which of two thumbnails used within the same hour is evicted first is not defined | An eviction test that used the real clock and failed |
| 2026-12-22 | A Tokio runtime built with `enable_time()` alone panics ("IO is disabled") at the first socket any task opens. The core's runtime had no I/O driver until a backend first dialled out from it; it is built with `enable_all()` | The first SMB connection test through `ferry-ffi` |
| 2026-12-22 | `security -i` (macOS), fed commands on standard input, exits 0 whatever a command did; the only way to learn that `add-generic-password` worked is to read the item back. Feeding it on standard input is still the only way to store a secret without it appearing in `ps` | `ferry-cli`'s Keychain store, whose test (`FERRY_TEST_KEYCHAIN=1`) reads back what it wrote |
| 2026-12-22 | `ferry-ops` keeps folder listings in the database, and a folder's view and a favourite are rows keyed by path, so any of them used on the inside of a vault writes decrypted names to disk. `ferry-ffi` keeps the inside of a vault away from all three; the queue's own rows still name a vault's files while a job is unfinished | A test that browsed a locked vault and was handed the cached rows |
| 2026-12-22 | `basic-toml` (RUSTSEC-2026-0374, unmaintained) is in `Cargo.lock` only through `askama_derive`, a procedural macro of `uniffi_bindgen`, which is behind `ferry-ffi`'s `bindgen` feature. It runs while the binding generator is compiled and is in nothing shipped. The exception is `core/.cargo/audit.toml` | `cargo tree -i basic-toml --all-features` |
| 2026-12-22 | Planning a 100,000-file sync with no changes takes 0.15 s in the planner alone and 0.6 s with both listings and the snapshot read (release build, stores and database in memory, so no disk or network is in it): two hundredths of §23's 30 seconds. Memory is another matter. The planner's process peaks at 110 MB, of which 58 MB is the two listings and the snapshot it is handed. The whole engine's process, which also holds both simulated stores and the database in memory, peaks at 413 MB after three plans and climbs to about 500 MB over ten before levelling off; how much of that is the engine's and whether the climb is the allocator keeping freed pages has not been separated. §23's 150 MB is therefore **not shown to be met** at this size, and has not been measured on a device | `make core-bench` and `FERRY_BENCH_ROUNDS=10 scripts/engine/bench.sh`, Apple M4 Pro, other builds running |
| 2026-12-22 | A store with neither atomic writes nor rename shows a file under its real name while it is being written, and one without rename moves by copy and delete. A run killed inside either leaves something the next run cannot tell from the user's work: a short file it took for an edit, a duplicate it took for a second conflict. Temporary names do not cover these two cases; the journal has to name the real path as well (§6.20, 17) | Generated histories, seeds 42, 176 and 5312 of `make test-scenarios`, each killed at one particular store call |
| 2026-12-22 | Matching by size and modified time (§6.10) is not proof of the same bytes: two different files of one length written within two seconds of each other match. Harmless where a wrong match only postpones a copy; not where the next step deletes without trash, as removing an exclusion's copies did (§6.20, 23) | Generated history, seed 94 |
| 2026-12-22 | A plan that was checked against the guards is not the plan that is applied, once an earlier target has changed the hub: the pair is planned again, and the new plan can delete more than the one that was approved (§6.20, 20) | Generated history, seed 5432: 16 of 30 files removed from the third target of a run nobody approved |
| 2026-12-22 | With several targets, "the same end state after an interruption" is not a property of the whole sync when two targets disagree about a file: which wins depends on the order the pairs meet the hub, and any interruption changes that order (§6.20, 22) | Generated histories, seeds 1001, 5711 and 11259 |
| 2026-12-22 | Three strings in a row are a bug waiting. `ferry-ffi` passed (user, password, domain) to `SmbCredentials::account_in(domain, user, password)`: it compiled, every SMB sign-in with an account failed, the password went to the server as the user name, and the refusal, which names the user, repeated it. No test had signed in with an account through the API; the backend's own tests built the credentials themselves. The call now names its fields, and a test signs in to the Samba container through `ferry-ffi` | Found by the iOS setup work; confirmed by reading the signature; `connections::live` passes against Samba after the fix |
| 2026-12-22 | The engine's verify-after-write holds through a vault: a sync into an unlocked vault, then a second run, plans nothing, and a file written inside the vault syncs back out. Locked, the pair's result is `waiting` with detail `locked:target`, not `failed` | `sync_runs::tests` in `ferry-ffi`, and `ferry sync` end to end with a vault the tool created |
| 2026-12-22 | With the conflict rule "keep both" a file changed on both sides never waits in the inbox: the run renames one, copies both, records the conflict as already resolved, and ends "done with issues". What does wait is what the rule cannot settle: a file only the target has in a mirror (`unknown_in_mirror`, which is also how a first mirror run deletes nothing), a file against a folder, an empty replacement | Writing the command-line tool's tests against the built binary: the first version expected an open conflict and found none |
| 2026-12-22 | A transfer row is a place a vault's file names can leak: `ferry-ops` stored a queued job's source paths, destination and failing path, and for a copy into a vault those are the vault's names, on disk in the clear, for as long as the row lives. Sealing only the vault side is not enough, since the other side's names are the same names (§10.5) | Reading the database file's bytes for a file name after an interrupted job; `ferry-ops/tests/private_names.rs` |
| 2026-12-23 | `cargo test` holds the build directory's lock for as long as it runs, and every `make ios-*` target begins by building the core, so an iOS build started while another agent tests the core prints "Blocking waiting for file lock on build directory" and waits: twenty-five minutes, once. A neighbour's half-edited crate stops the same targets outright. The Swift side alone builds against the core as it was last built with `scripts/ios/project.sh && scripts/ios/app.sh build` (or `test`); the gate is still the `make` target | Two waits and one `error[E0658]` in `ferry-engine` that was not ours, during the phase 2 gap work |
| 2026-12-23 | `make ios-release-check` leaves `apple/FerryCore/FerryCoreFFI.xcframework` holding only the device slice. The next simulator build has to go through `make ios-build`, which puts the simulator's slice back; `xcodebuild` alone fails to link | A simulator build straight after a release check |
| 2026-12-23 | An accessibility identifier on a SwiftUI container that is not itself an element is handed to **every** element inside it, over their own. `viewer.html` on the viewer's root had replaced `viewer.html.scripts` on the switch and the identifier on the editor's text since the viewers were written; nothing failed, because the tests found the text by its type. `.accessibilityElement(children: .contain)` before the identifier makes the container the element that carries it | The interface tests' dump of the screen after the editor changed type: three elements named `viewer.html` |
| 2026-12-23 | Runestone's text view is not a `UITextView` and has no accessibility of its own: XCUITest does not find it under `textViews`, and VoiceOver finds nothing in it. Ferry makes it one element, `editor.text`, whose value is the text (the first 20,000 characters), with the two trait bits UIKit gives its own text views and has no public names for (`0x40000`, takes text; `0x200000`, being edited). The system then counts it a text field. XCUITest still will not `typeText` into it, on the element or on the app ("Neither element nor any descendant has keyboard focus"), and no accessibility answer tried changed that, so the interface tests tap the keys of the keyboard on screen (`FlowTestCase.typeInEditor`). What VoiceOver makes of the editor on a device is not yet known ⚠ V-nn | `app.textViews.firstMatch` finding nothing; then four failed runs of a test that types |
| 2026-12-23 | A modifier on a `Group` is applied to each child. `.onDisappear { stop() }` on the group that showed either "Look for Servers" or what was found ran when the button left the screen, which is the moment the search begins: every search was stopped by its own start. A lifetime belongs on the screen that owns the model | "Looking" never became "found" in the app, with a unit test of the model passing |
| 2026-12-23 | iOS 27 has a drag for several rows at once: `draggable(containerItemID:)` on each row, and `dragContainer(for:_:)` with `dragContainerSelection(_:)` on the list, which is asked for one item per selected row. `draggable(_:)` alone, the only form before, drags one item however many rows are selected, which is why a drag out of Ferry gave another app the first file only | The SDK's Swift interface; the drop of four rows on Files is not yet tried on a device ⚠ V-nn |
| 2026-12-23 | A `WKContentRuleList` is what makes a web view sealed, and it can be proved: a listener on `127.0.0.1` counts connections. With the rules that block `http`, `https`, `ws` and `file`, a page with a picture, a stylesheet, a frame, a script tag, a `fetch` and an image made by script, scripts **on**, makes none; with the network allowed the same picture makes one, so the test measures something. App Transport Security does not stand in the way of the control: a loopback address is exempt. The rules must be in force before the page is loaded, so the page waits for them to compile | `WebSandboxTests`, on the simulator |
| 2026-12-23 | A text literal passed to a function is in the release binary even when the function ignores it there. `keepsAcrossLaunches("FerryDrafts")` with the reading inside `#if DEBUG` would have shipped the test argument's name; the release check looks for exactly such names. The name now lives inside the conditional and the callers pass a case | Reading the code against `scripts/ios/release-check.sh` before running it |
| 2026-12-23 | The interface tests share one app container on the simulator, so anything one launch leaves for the next is met by the next **test**: a draft of unsaved text, the folder the app was in. Both are off in any launch that carries a `-Ferry…` argument, and on again with `-FerryDrafts YES` or `-FerryRestore YES` for the test of the thing itself | Thought through before the first draft was written to disk, then proved by `GapFlowTests` |
| 2026-12-23 | `scripts/bindings/apple.sh` built the library where `CARGO_TARGET_DIR` said and then read `core/target`, so with the variable set the Swift bindings were generated from whatever library had last been built in `core/target`: for twenty minutes the app compiled against an older interface than the library it linked. The script now reads from the directory cargo wrote to. A script that names a build product by a fixed path must take the path from the same place the build does. |
| 2026-12-23 | A process inside the iOS simulator can stop being able to open files on an external disk: `open()` never returns, for the app and for `simctl spawn … head` alike, while every program on the Mac itself reads the same file at once. It began some time after midday with the internal disk almost full, and no cause was found (the system log could not be read). The symptom is `xcodebuild test` ending after fifteen minutes with "The test runner hung before establishing connection": the app is stuck in dyld, opening `Build/Products/Debug-iphonesimulator/PackageFrameworks/…` on the external disk, which is first in the debug build's run path. Found with `sample <pid>` and then `lldb -p <pid>` and `memory find -s '/Volumes'` over the stack. What got the tests running again: moving that one `PackageFrameworks` folder to the internal disk and leaving a symbolic link in its place. Files on the internal disk, and on a RAM disk, open normally. ⚠ not understood; a restart of the Mac was not tried. |
| 2026-12-23 | Changing a folder's sort twice in a row acted on the old setting whenever a full refresh was under way, because the listing that brings the new setting back is made to wait for the refresh. It showed only once the at-once file calls began to send `folderChanged`, which starts such a refresh after every rename. A model that derives its next change from state the server returns must read that state back before the next change, not after the next listing. |
| 2026-12-23 | An interface test can hang for ever, and take the whole run with it: `keyboard.keys["t"].tap()` once never returned (the runner waiting on a query of the simulator's keyboard, the app idle), forty minutes into a run, in a test that had passed twice that day. `xcodebuild` has no limit of its own. `make ios-test` now passes `-test-timeouts-enabled YES` with a thirty-minute allowance, so such a test fails by name. The cause was not found; the next full run passed. |
| 2026-12-23 | On a busy machine XCUITest reports a menu item in plain view as not hittable for several seconds. A helper that scrolls a menu "until the item can be tapped" then scrolls it out of view. And a context menu that hangs above its row ends well above the bottom of the screen, so a drag begun at four fifths of the screen's height misses it. The helper waits ten seconds before moving anything, drags from just below the menu's own top, and comes back down if going up did not help. |
| 2026-12-24 | Asking an XCUITest element that is not there for its `value`, `frame` or `isHittable` does not answer "no": it **fails the test**, with "Failed to get matching snapshot: No matches found". And a lazily built form unmakes rows: `exists` a moment earlier proves nothing. On the iPhone 18 Pro Max the acknowledgement switch of New Vault is the last row the screen holds once the form is scrolled to it; the tap that turns it on takes the keyboard's focus away, the form slides back, and the switch's row is unmade under the helper that was about to read whether it had turned. On the iPhone 18 Pro the row stays on screen and nothing fails. `XCUIElement.snapshot()` is one look, and throws instead of failing (it costs some five seconds when it throws, while XCTest gathers what it thinks is a failure's evidence). The helpers that scroll to an element and that set a switch now look only that way, and a switch that has gone is scrolled back to before it is believed | Both vault flows failed on the hosted runner and passed here; `make ios-test DEVICE="iPhone 18 Pro Max" ONLY=FerryUITests/VaultFlowTests TIMES=3` failed 6 of 6 here with the same message. The result bundle's activity list shows the order: drag, tap on the switch, "Find the switch" failing, and after the fix three more drags and a pass |
| 2026-12-24 | The hosted runner and this Mac tested on different simulators without anyone choosing to: with no `DEVICE`, the script took the first iPhone in the list, which is not the same list everywhere. It now takes the iPhone named in `IOS_DEFAULT_SIMULATOR` (iPhone 18 Pro) on the newest runtime, says which it took, and falls back to the first, with a warning, only where no simulator has that name. An interface test's layout is part of the test: the screen it runs on is not left to the order of a list | The same failure, traced to the screen size in the result bundle |
| 2026-12-24 | `xcodebuild test -only-testing:<name>` with a name that matches no test runs nothing and **succeeds**. `ONLY=A,B` was passed as one name, matched nothing, and reported "Tests passed" in twenty seconds. `make ios-test` now splits `ONLY` at commas, prints how many tests passed, failed and were skipped from the result bundle, and fails when none ran | A run that passed too quickly; the result bundle's count was 0 |
| 2026-12-24 | `NSFileCoordinator` never makes two accesses with the same `purposeIdentifier` wait for each other, and that is what lets the core hold a coordinated read of a folder open while it has a file written inside it. Without a shared purpose the second access waits for the first and the listing never ends. Every coordinator Ferry makes carries one identifier; the test holds a read of a folder and then opens a write, a read, a move and a delete inside it | A unit test on a plain folder; coordination needs no iCloud. That iCloud's own daemon honours it as documented is V-24 |
| 2026-12-24 | cargo-about reads any top-level key of `about.toml` it does not know as the name of a crate, and fails with "expected a table": a setting from a newer or older version is not ignored. `no-clearly-defined` is a command-line flag in 0.9, not a key; `--offline` does the same work | `make ios-notices`, first run |
| 2026-12-24 | The interface test that hangs on a key (the row of 2026-12-23) hung again, on the second letter typed into the editor, and held the run for its whole thirty-minute allowance. Typing a sentence by asking the keyboard for each key was some forty questions to the keyboard's process, any of which may never be answered. The helper now looks at the keyboard once a plane, remembers where each key is, and taps those places. Whether the hang can still happen on the one look is not known: it is forty times less likely to be met | Repetition 2 of 3 of a vault flow, the machine also running Clippy; a picture of the simulator showed the editor holding one letter and the app idle |
| 2026-12-25 | Three migrations run in one opening of an old database left it without the copy made before the second: each migration copies the file first, and the rule "keep the newest two copies" was applied after each, so the copy a schema-1 database needed to go back to schema 2 was deleted by the migration to 4. An opening now keeps every copy it made itself, and the rule applies to older ones | The schema-1 upgrade test, failing the day migration 4 was added |
| 2026-12-25 | A pre-signed S3 `PUT` can refuse to replace: `If-None-Match: *` is signed into the address as a header the sender must then send, exactly. Without it the service answers 403 (signature), not 412. So a request handed to something else to carry out can keep "nothing is replaced by accident", where the service honours conditional writes at all | Reading the signer used (OpenDAL's S3 service, 0.60) and a test against the simulated S3 |
| 2026-12-25 | A change feed says less than it seems to. A file removed for good, or moved out of the folder, by something that never listed it arrives as an identity with no path; a folder renamed arrives as the folder alone, not as what is below it; making the day's trash folder is itself "a folder was made". A scan from the feed that treated any of these as understood was wrong in a property test within a few hundred histories. The rule that survived: files only; anything about a folder is a walk; Ferry's own names excepted | `spec_6_23_a_listing_from_the_feed_is_the_listing_from_a_walk`, 300 seeds |
| 2026-12-25 | The simulated store's change feed left out changes of a file's time and flags, which no test had needed. A simulation is trusted exactly as far as something compares it with itself: the walk-against-feed property test found it on its first run | The same test |
| 2026-12-27 | "On this device" was three places and the app said which only in a six-word caption. A folder synced to **Private in Ferry** is in `Library/Application Support/Private`, which no other app and not the Files app can see, by design; the owner expected it under On My iPhone and it "was not there". The fault was the picker, not the path: the private folder was the first choice offered for a new device folder and there was no row for a new visible one. Checked on the iOS 27.3 simulator: `Documents` shows in Files as On My iPhone › Ferry, and a sync into it was read back there by a test (§19.6) |
| 2026-12-27 | `shareddocuments://<absolute path>` opens the Files app with no query scheme declared. On the iOS 27.3 simulator a **folder's** path, whether Ferry's `Documents` or a folder inside it, opens Files at On My iPhone with Ferry's folder in view and goes no further in; a **file's** path shows the file under Recents. So Show in Files gets a person to Ferry's folder, and the words beside it give the rest of the way. Not tried on a device ⚠ V-37 |
| 2026-12-27 | SwiftUI on iOS 27 has a second tab role, `.prominent`, beside `.search`: the tab is drawn apart at the bar's trailing end. With the `TabView`'s selection held by a binding whose setter refuses that value and presents a sheet instead, the tab is a button: nothing is selected and no empty page is shown. Found by reading the SDK's interface file, which is where to look before believing that a control can do only what last year's could |
| 2026-12-27 | A `TabView` with `.tabBarOnly` and `.toolbar(.hidden, for: .tabBar)` works as the detail of a `NavigationSplitView`: each tab keeps its own stack and its state, and nothing of a tab bar is drawn. That is how the iPad's one sidebar switches between the panes, Syncs and Recents without rebuilding any of them (§16.1) |
| 2026-12-27 | `String(localized:)` leaves "^[3 file](inflect: true)" in the text as written; only an attributed string works the agreement out. Three new sentences were written that way before the existing helper (`SyncFormat.inflected`) was noticed. A unit test that looks for "^[" in the result is cheap |
| 2026-12-27 | A background shell command that ends in `tail` reports `tail`'s exit status: a build that failed with xcodebuild's 65 was announced as "exit code 0". The log is the witness, or the command must keep `$?` before it pipes |
| 2026-12-27 | Two simulators can share a name. `xcrun simctl list` held an "iPad Pro 11-inch (M5)" on iOS 26.5 beside the one on 27.3, and a script that took the first match booted the old one and failed to install ("Requires a Newer Version of iPadOS"). `scripts/ios/sim.sh` chooses by name and system; anything by hand should go through it |
| 2026-12-27 | A SwiftUI animation with `repeatForever` keeps an interface test from ever finding the app idle: every query ends "Timed out while evaluating UI query", on screens that have nothing to do with the animation, for as long as the animated view is alive. The status strip's swaying boat did it. Drawn from a `TimelineView(.periodic)` instead, the same movement leaves the app idle between frames | Every interface test that started a sync failed the day the strip was added, and passed when the boat was redrawn |
| 2026-12-27 | A `confirmationDialog` (or an alert) attached to a button that lives inside a context menu, a swipe action or a `Menu` never appears: the button's view is gone with the menu before the dialog can be presented, and nothing is logged. The question is asked from the row: the menu's button sets state the row holds, and the dialog hangs on the row | Remove Location in a row's menu did nothing at all until the dialog was moved |
| 2026-12-27 | Replacing a `NavigationStack`'s path with a new root while the old root is on screen shows the **old** root's contents under the new title: the screen at depth 0 keeps the model it was made with. Going by way of the list of places (root `nil`, then the new root a moment later) shows the right folder. `BrowsePane.show` from one location's top to another's has this fault for any caller; the vault opened after unlocking goes by the long way | A vault unlocked from its folder of encrypted files showed the encrypted files again, titled with the vault's name |
| 2026-12-27 | The simulator's Files app cannot be walked by an interface test: it lists On My iPhone and Ferry's folder in it, and a tap on the folder (by label, by coordinate, twice) does not open it; the system's folder picker inside Ferry would not be driven either. What a test can assert is that Ferry's folder is listed and says how many items it holds. Whether a synced folder shows there was checked by eye, in screenshots | Half a day of `FilesAppTests` |
| 2026-12-27 | An app's data outlives an interface test in the simulator, and the next test starts with it: syncs left by one test put a badge on another's Syncs tab, a location left behind made a "fresh" seed's sync refuse as overlapping. A seed for a test over the real core removes every sync that touches its folders, whatever it is called, before making them | Tests that passed alone and failed in the suite |
| 2026-12-27 | An identifier given to a button in a long context menu is not reliably found by XCUITest once the menu scrolls; the row's words are. And a menu row can only be asserted if the stand-in world offers it: every stand-in location is carried by a sync, so a folder there is offered Sync Now and never the way into New Sync | `quicksync.choose` not found, in a menu that did not hold it |
| 2026-12-27 | Inside the iPad's split view, the first screen of a `NavigationStack` that sits in a hidden-bar `TabView` in the detail column has a bar with nothing in it: no title, no toolbar items, whatever `.toolbar(.visible, for: .navigationBar)` says; screens pushed from it have theirs. Syncs and Recents lost New Sync, Edit and, with the sidebar closed, the only button that brings it back. They carry a bar of their own there (`PlaceHeader`). And a status strip docked by `tabViewBottomAccessory` stays in place, unseen, when a screen hides the tab bar, and takes the taps meant for a bottom bar beneath it | The iPad sidebar tests and the copy-from-selection test, both failing on a build whose every other test passed |
| 2026-12-28 | Four ways an interface test written on an iPhone fails on an iPad with nothing wrong in the app. The first button of a navigation bar is Hide Sidebar, behind a sheet as well, not Back. A sheet is short there: a row behind a bar at its foot (New Sync's Start Syncing) exists and says it can be tapped, and the bar takes the tap. A context menu reaches the right edge, so "outside the menu" is the left one. The first element of a row is its symbol, not its words. The helpers in `FlowTestCase.swift` know all four |
| 2026-12-28 | The system's folder picker lets the top of **On My iPhone** be chosen: Open is there and gives access. Seen **on the iOS 27.3 simulator only**. What comes back is `…/Containers/Shared/AppGroup/<ID>/File Provider Storage`, and every public name for it (localized, promised, display, in the bookmark) is "File Provider Storage". Its contents were empty while the picker showed two apps' folders in it: On My iPhone in Files is a collection of folders from different containers, and the top is only one of them. An app's folder is listed only when the app has `UIFileSharingEnabled` in its built `Info.plist`; Xcode's generated `INFOPLIST_KEY_UIFileSharingEnabled` puts nothing there. A test could not open another app's folder in the picker by any touch, so what comes back for one was not seen |
| 2026-12-28 | Android's release build can end the core's events while the debug build works. R8 removes a field that is only ever written, so an object kept alive by that field alone is collected as garbage. `Ferry.subscription` went that way, and no screen heard of a change. Walk the signed release APK, not only the debug one |
| 2026-12-28 | Compose's `OutlinedSecureTextField` (foundation 1.13.1) draws bullets but gives accessibility services the typed password as its `editableText`. Ferry overrides it with one bullet per character |
| 2026-12-28 | Homebrew's `avdmanager` finds no system image: it looks only in the SDK it is part of |
| 2026-12-29 | libgit2 writes nothing where a folder becomes a file, if the folder is not there: it takes a missing folder for one the user removed (`checkout_action_no_wd`, "T->B"). Right in a working copy; wrong when checking out into an empty folder, where the file is silently left out. The remedy is to give it one of the old folder's files to remove first, and to check afterwards that every file asked for exists | A property test that compares a switch of branches with git's own, on its seventh case |
| 2026-12-29 | A `flock` can outlive the file it was taken on. A process started at the moment the file is closed holds a copy of it until it has begun, and the lock with it: the next attempt finds the repository busy. Unlock before closing | A test that failed only beside others that start `git` |
| 2026-12-29 | An empty repository does not tell a client what its first branch will be called, and libgit2 then says `master`. The first push made a branch nobody else looked at. Ferry says `main`, as the hosts do | The empty-repository test against git's own server |
| 2026-12-29 | `git checkout -b feature origin/main` records that `feature` follows `main`. Pushing a branch to "what it follows" therefore puts unfinished work on `main`. git's own default refuses; Ferry uses only the branch of the same name | Review, with a test against a real server |
| 2026-12-29 | An edit left in place while the other files move on to a new commit looks like a change to the new commit. Committing it silently takes out what others changed in that file. Undo the move, so the edit is judged against the commit it was made on | Review: a pull cut off, then an edit |
| 2026-12-29 | exFAT has no exchange of two files in one step, and gives an empty file another file number when it is renamed. A check that a renamed file is still the same one must not go by the number alone, and a check made only through the exchange is no check there | Review, with the tests run on an exFAT image |
| 2026-12-29 | On a file system that ignores case, a commit holding both `README` and `readme` is cloned without an error, one of the two is missing from the index, and the next commit deletes it for everybody. A commit that only changes the case of a name removes the file, if the old name is removed after the new one was looked at | Review, and a test on a Mac |
| 2026-12-29 | Android's `strcasecmp` on x86_64 compares bytes as signed: `é` comes before `a`, and before the end of a string. arm64 Android and Apple's do as POSIX says. libgit2 mixes it with a rule of its own, and showed an unchanged `Ünïcode.txt` as deleted and new. A commit did not take the deletion in; a discard failed and a switch was refused | Seen on an x86_64 emulator; repeated in a container with Android's C library linked in |
| 2026-12-29 | A linker that finds a function twice may take the other one and still show it with the marks of yours. Whether a replacement is in use must be read in what was linked, or run | A trial that mended nothing: the C library's `strcasecmp` was in the program, marked hidden like Ferry's |
| 2026-12-29 | On a busy device a long press shows a row's menu and also opens the row: when the app stops answering before the menu is due and until after the finger is up, SwiftUI acts on both. A refusal in the setter of a `NavigationStack`'s path does not stop a `NavigationLink`: the setter is asked, and the stack goes there anyway. What stops it is a recognizer on the window that recognizes as the finger lifts, so that the list below gets the touch as cancelled. `-FerryPressStall 0.2,1.2` (debug builds) shows the fault on purpose |
| 2026-12-29 | On Android, which of two stacks of screens answers Back must be settled when a pane is touched, not when it is next drawn: while a screen was closing, a Back within 0.3 s of the touch went to the pane that was left | The walk of the panes: Back, touch, Back with no pause |
| 2026-12-29 | Android gives the sound to one asker at a time, also within one app. Two players that each ask for it silence one another; the app has to ask once for both | Two sounds in two panes |
| 2026-12-29 | Two navigation stacks one above the other each keep a bar of their own on iOS 27.3 as long as each is in a tab view or a hosting view of its own, and a custom `Layout` that only moves its parts keeps each part: a list stays where it was, a form keeps what was typed. A part that stands at two places in the code, in an `if` and its `else`, is made anew | Two panes: a small app of two stacks, and the interface tests |
| 2026-12-29 | An invisible UIKit view as large as the window, put in a SwiftUI `background` with touches off, takes no touch and is still what an accessibility hit test finds: rows in plain view were "not hittable", and VoiceOver looks the same way. It needs to be in the window, not to cover it: give it no size (`takesNoRoom`) | Four such views lay over the first pane and under the second; only the first pane's rows failed |
| 2026-12-29 | `.sheet` covers the window whatever part of it asks. UIKit covers one part: a view controller with `definesPresentationContext`, presenting with `.overCurrentContext`, and what is presented closes by SwiftUI's own `dismiss`. Three catches: UIKit does not resize it with its part, `.currentContext` takes the covered view out of the window so that it hears of no new size, and the container lands beside the presenter's view, where SwiftUI tells VoiceOver nothing of it unless a plain view controller is put around both | A form in one of two panes |
| 2026-12-29 | A SwiftUI row that can be dragged and takes no drop itself refuses one: the `dropDestination` of the list around it is never asked, though the list lights up as if it would take the file. Each file's row takes the drop for its folder | Dragging a file from one pane onto a file's row in the other |
| 2026-12-30 | SwiftUI's `safeAreaPadding` around a tab view or a navigation stack reaches the lists inside and nothing else: controls laid over a screen's foot stood under the tab bar. `additionalSafeAreaInsets` on the UIKit controller reaches all of it. A sideways scroll view that touches such an edge then moves its content up and down by it; a point of padding keeps it clear | The slideshow's controls in a pane |
| 2026-12-29 | Samba lists its shares through a helper that ends when it is idle. The first list after that can fail with "not found" or with a status that has no meaning for Ferry, and the next one works. A test of a connection to one named share fails with it, though the share itself opens | Adding the test server from the Android app: refused for minutes, then taken |
| 2026-12-29 | An Android folder that said "The sign-in was not accepted" went on saying so after a sign-in that was accepted: it listened for changes of the folder and not of its connection | The walk's step for signing in again |
| 2026-12-29 | WorkManager can drop the very job that Android started Ferry for, when a file changed while it was closed. Ferry looks for itself then, by comparing the folder with the last look; a folder that was never looked at counted as unchanged, so the first change after "sync after changes" was switched on waited for the next regular wake. A sync's folder is now looked at as soon as it is to be watched, and a repository's first look counts as a change | A repository set to sync by itself, Ferry closed, a file added: nothing on the server after four minutes |
| 2026-12-29 | Android starts a closed Ferry for a file that is new or was renamed into place, within about ten seconds. A file that another app writes over by its path is not reported at all, so it waits for the regular wake, up to 15 minutes | The same folder, Android 17: an edit in place, nothing for 24 s; a new file, Ferry started after 12 s |
| 2026-12-29 | A job that waits for changed files and asks for itself again when it ends is started again within 20 ms for as long as files are being written, whatever quiet time it asked for. It has to ask for a rest as well; what changes meanwhile is not lost | Pulling a commit of many files on Android 17: 149 wakes in one minute, each with nothing to do |
| 2026-12-29 | A Compose list holds on to the first item it can see. An item above it that is empty at first and fills later grows out of sight, and the list looks as if it were not there | A repository's bar after a clone of 400 files on Android 17: hidden in one of three clones, there after scrolling up. Scrolling back when the list has moved was not enough: an item that fills after the list has settled moves nothing. With a line of 1 dp that is always first, seen in five of five where it had been hidden in five of five (2026-12-30) |
| 2026-12-29 | An SMB client that drops a write and begins it again at once can be refused with a sharing violation by its own first handle. The close is on the wire before the new open, but the server may finish it later; only its answer says that the file is free | A conformance check that failed in 1 of 14 rounds on a busy Mac; then a relay that holds back the close: refused every time, and with the wait never |
| 2026-12-29 | Samba's helper that lists shares can also go on failing for good: it is started and ends about once a second, `smbclient -L` says `NT_STATUS_CONNECTION_DISCONNECTED`, and the share itself opens. A test of a connection then says `store.internal` until the server is restarted | The test server after eight hours and many walks: two sign-ins in a row refused; none after `docker restart` |
| 2026-12-29 | On iOS a menu in the navigation bar closes, or never opens, when a list takes the place of another view on the screen below: “…” tapped while a folder was loading was lost. The list has to be there from the start, unseen (`FolderScreen.rows`). A list that is there from the start hides its search field, unless the field is told to stay until the rows come | A tap lost once in an interface test, then on purpose on iOS 27.3: lost whether the listing came 0.02 or 0.8 s after the finger; with the list there from the start, kept in the list, icons, tree and an empty folder. A slideshow still loses it |
| 2026-12-30 | SwiftUI's `accessibilityHidden` around a tab view or a navigation stack does not hide what is inside: with a GIF open over a folder, the system met the folder where the GIF's Pause button stood, and said the button could not be tapped, though a tap on it worked. `accessibilityElementsHidden` on the UIKit controller's own view hides it. XCUITest's tree lists hidden elements all the same, and their `exists` is true: ask `isHittable` | The whole test set on an iPad; then a tap by place, and the same tests on the app before and after |
| 2026-12-30 | PDFKit's `PDFView` (used without its page view controller since the crash below) turns pages by a swipe only with `usePageViewController(true)`; that also does it two at a time (`.twoUp`), with the title page alone (`displaysAsBook`) and from right to left. But it takes another layout only when switched off and on again; turned on its side it does not fit the page to the new size; it forgets the zoom at each page; and for some time after a jump or a new layout it says it is at another page, the first as a rule. A reader that believes it writes page 1 over the page it was to open at | A trial app with real swipes, iOS 27.3; then the test that opens a file again, which came up at page 1 |
| 2026-12-30 | **When the keyboard's focus moves in the midst of a SwiftUI update, the update never ends** and the app stands still at full load. SwiftUI's paged `TabView` turns its pages inside an update, and `PDFView` takes and loses the focus by itself: opening a menu or going to the next file was enough. So: files are turned outside SwiftUI, by a view of Ferry's own that is told to turn after the update (first a `UIPageViewController`, and since its crash, below, a scroll view of Ferry's own); and `PDFView` is a subclass that refuses the focus (selected words still get it, for they have a view of their own) | Interface tests that hung; `sample` on the app, iOS 27.3 |
| 2026-12-30 | `PDFView.go(to: currentDestination)` does not stay where it is: it missed by up to a page each time a pane changed its size. The line at the top is kept by converting it to the page and back. And two pages from right to left stand the wrong way round until the first turn, unless the view is given its document anew | Pictures of two panes; a trial app, iOS 27.3 |
| 2026-12-30 | An iPad's number pad (`.numberPad`) floats over the window, and the first tap outside, on Go for one, only sends it away. A view with the focus, though it takes no text, brings up the screen's keyboard when a menu opens; an empty `inputView` stops that. And a menu inside the viewer's menu closed by itself in the right one of two panes; why is not known | Interface tests on an iPad, iOS 27.3 |
| 2026-12-30 | macOS seems to let go of the `flock` of a process that is killed a moment before that process's last call is done (a small program made for it did not show it in 1,700 kills). Whoever takes the lock at once can see a file appear that the dead one made: git's `index.lock`, 1 ms after the kill, which nobody then took for Ferry's. Ferry waits 50 ms when it finds the mark of a run that was cut off | Two in about 6,600 rounds of switches, looks and kills; none in 8,100 rounds since |
| 2026-12-30 | On an exFAT drive macOS lists an accented name spelled apart (`e` and an accent), however it is stored. It finds, opens and renames the file by either spelling, and removes it only by the stored one; for the other it answers that there is no such file. `rm -r` fails there too, and Rust's `remove_dir_all` says it worked and leaves the folder. So a delete of a listed file changed nothing. Every removal by a listed name goes through `ferry_store::remove`, which tries the other spelling of the same file and never says `NotFound` of one that is still there | Adding a location left `.~probe-…/café` behind; a cut-off switch of branches with such names could not be finished. macOS 27.3, a disk image; not tried on an iPhone |
| 2026-12-30 | The strip that says what is syncing went for a moment between a run's last file and the line about how it ended, and what is centered above it moved down and up again: a tap on “Choose One Share” met “Try Again”. The strip keeps its last line until the next one is there | The film of a failed interface test on GitHub's Mac, where the moment took half a second; the tap was sent to where the button had stood |
| 2026-12-30 | A row's action after a long press comes when iOS has brought up the menu: 0.17 s after the finger lifted on a fast Mac that was idle, 0.3 s on a slowed app, and later still on GitHub's Mac, where the menu came up and the row opened behind it. The refusal had ended after 0.35 s by the clock. A limit by the clock is shortest just where it must be longest. `-FerryPressStall 0.2,1.2,0.6` (debug builds) shows it on purpose, the third number being the time the menu takes | The film of two failed tests on GitHub's Mac; the times and the call stack of each action, on an iPhone simulator |
| 2026-12-30 | SwiftUI gives a button's keyboard shortcut and its accessibility activation the button's own action, past a `PrimitiveButtonStyle`: a button that the style makes of it, and what that one asks first, is met by fingers only. An ordinary button that asks in its own action is met by all three, and needs an `accessibilityAction` of its own. A gesture recognizer hears no key unless `allowedPressTypes` names the keyboard's. In the simulator Full Keyboard Access takes the keys and moves to nothing | A trace of who asked, in the iPad simulator, iOS 27.3 |
| 2026-12-30 | XCUITest gives up on one question to the app after three times half a minute, and fails the test by itself, inside whatever wait asked it. The app is not at fault: it reads the screen for XCTest and is held up in writing to the simulator's log. The tests' waits count it as a look without an answer, twice in a row at most (`Patience`) | Two failed tests on GitHub's Mac; the spindump that the system adds to each |
| 2026-12-30 | Git's own maintenance, which a commit starts in the background, can make the next `git add -A` fail: 4 of 72 times in a script that set up a repository. The script did not look, both branches held the same files, and its run then reported thousands of wrong files that were none. A test script turns it off (`-c gc.auto=0 -c maintenance.auto=false`) and checks how every command ended | Mac; the setup alone, with git only, and again with the setup broken on purpose |
| 2026-12-30 | **A crash of the app can pass for a test's own fault.** Ferry crashed in PDFKit while a device turned; the interface test only said that a page number was not the one it waited for, the next run passed, and the build was packaged. macOS keeps a report of every crash in a simulator (`~/Library/Logs/DiagnosticReports`), with the simulator's number in it. The test runs now look there, and a crash fails them (`scripts/ios/crashes.sh`) | A report found by hand while looking into another failure, minutes before an upload |
| 2026-12-30 | **A `UIPageViewController` can end the app when something else happens within a swipe** (`NSInternalInconsistencyException`: "No view controller managing visible view"). Of five crashes one came as Ferry gave it a page while a swipe ended, one as Ferry changed the paged layout of PDFKit, which has such a controller inside, just after a swipe while the device turned, and three in a swipe with no call of Ferry's in the stack; the last of them with Ferry leaving the controller alone until the pages stood still. **Why is not proven**, and it does not come at will: 480 flicks on the same iPad before the fifth brought none. So nothing in Ferry has one, nor `usePageViewController`: files and the pages of a PDF stand in a scroll view of Ferry's own (`PageRow`), and `make ios-lint` keeps it so. That no finger is on a scroll view and nothing slows down does not say that a turn is done; it is done once a page has stood exactly in the middle for four frames (`PagerRest`) | Five crash reports; an app that acts by itself within every flick, iPhone and iPad simulators, iOS 27.3 |
| 2026-12-30 | (**Wrong in one point**, see 2026-12-31: on one document they can end the app.) Several plain `PDFView`s on one `PDFDocument` do not disturb each other, and a plain one (`.singlePage` or `.twoUp`, no page view controller) is at the right page at once, whatever its size, also from right to left; a spread takes 3 to 9 ms in a document of 1,000 pages. But a tap on a link makes that one view go to the link's page by itself: `go(to:)` is overridden and `PDFViewPageChanged` watched, and the row turns instead | A trial app with three views in a row, and real swipes, iOS 27.3 |
| 2026-12-30 | **PDFKit works about 0.7 s on every page it has shown, one after the other, and holds the view and the document until then**, though both were let go. A new view for each page turned made 81 of them in ten seconds. So the views out of the row are used again, and there are never more than a few. How long the document is makes no difference | Weak references in a trial app and in the unit tests, iPhone simulator, iOS 27.3; on a device not measured |
| 2026-12-30 | PDFKit carries out a jump in a paged layout later than `go(to:)` returns: of two shortly after one another the first can win, and `currentPage` has named the second for a moment. Ferry asks again until the page has stood for some looks, and then takes the page that is shown for the page the person is at | The same trial, which compared at rest what the reader says with what the view shows |
| 2026-12-30 | UIKit scrolls every scroll view round a text field that takes the keyboard's focus, so that the field is seen. In a row of pages a swipe apart that draws the page beside this one in, as soon as its first edge shows and it asks for the focus. A scroll view that is to move for a finger only refuses `scrollRectToVisible` and animated offsets that are not its own | A unit test in which something moved the pages between two steps |
| 2026-12-30 | SwiftUI's `onAppear` in a hosted page comes when its view gets a window, whatever the controller round it says with `beginAppearanceTransition`. A page beside the one on screen has to stay out of the view until it is seen. And a `Binding` kept from an earlier update reads the newest value: what is new in an update is found only against a value kept apart | The same tests of the viewer's pager, iOS 27.3 |
| 2026-12-30 | A vault that locked left its files on the screen: the core dropped its keys, listings and thumbnails, but a viewer has the whole file by then and asks the vault for nothing, so nothing told it. It held for every viewer, and for a file of a vault in the other pane, until an interface test locked a vault under an open PDF. The same fact seen from the other side: reading an open file for ten minutes was no use of the vault, so closing the viewer with the lock alone would have taken the page from under a reader's eyes. |
| 2026-12-30 | A thumbnail of 256 pixels is soft in an icon of 104 dp: the picture is cut to a square, so of a tall one only its width counts, 118 pixels for a phone's screenshot, spread over 273 dots | Seen in a picture of the emulator's screen |
| 2026-12-30 | On Android a drag that begins ends the touch for the row under it, with a last event that looks like a finger lifted but is consumed already. Code that watches for the finger to go has to look at that, or it takes every drag for a tap or a long press | An attempt that opened a row's menu at each drag; the walk of the two panes stopped at it, and the attempt was taken out |
| 2026-12-30 | Google's `androidx.pdf` 1.0.0-beta01 runs on Android 12, and there it only draws. Searching, reading the text, links and passwords need Android 15, or on Android 12 to 14 the system update that brings SDK extension 13: without it the first three throw `UnsupportedOperationException`, and a locked PDF is refused with "Incorrect password" even when the password is right | A small app with two PDFs made for it, in emulators: Android 12 with extension 1, and Android 17 with extension 22, where text, search and the password worked. A link to another page of the same file was not found on Android 17 either; whether the test file or the library is at fault was not looked into |
| 2026-12-31 | **`PDFView.go(to:)` throws the zoom away where one page is shown at a time**: with `displayMode` `.singlePage` and `autoScales` off, a scale of 1.21 was 0.92, the fitted one, right after it. In `.singlePageContinuous` it stays. To move within a page, the view's scroll view is moved instead. | Found by a picture: two taps on a column did nothing, and the test for it asked nothing (iOS 27.3 simulator) |
| 2026-12-31 | **`PDFView` reads the text in pictures by itself.** A scanned page that stands on screen has words within two seconds (`PDFPage.string`), the next pages and a document without a view have none | Six lines in a picture, iOS 27.3 simulator |
| 2026-12-31 | **WebKit's content rules do not see WebRTC.** With every `http`, `https`, `ws` and `wss` load blocked, a page's script still sent packets by `RTCPeerConnection`; with scripts off none came. So iPhone and iPad run no script without the internet allowed, as Android does. Found by the Windows machine on Android first | A listener on macOS with Ferry's own rules, and `WebSandboxTests` |
| 2026-12-31 | **An iPad's film goes into picture in picture by itself when the app is left**, also in an app that does not declare sound in the background, where the player allows it and fills the window. It goes on behind the lock screen too if the window was showing when the device was locked | Ferry 0.11.0's player on an iPad simulator, iOS 27.3; not tried on a real one. Whoever pauses a film on leaving takes that away: the delegate's `willStart` comes before `didEnterBackground`, so the two can be told apart |
| 2026-12-31 | **A choice in a menu can be lost, cause unknown.** Of 17 runs of an interface test on an iPad, two tapped One Page in the menu of a second pane, opened there for the first time; every row dimmed for 0.3 s, the menu stayed, and nothing was chosen. Opened again and again in a pane that was there already, 0 of 112 were lost, and nothing of Ferry was drawn between the menu's opening and the tap | Seen by film in 0.11.0's app. A test asserts that a choice in a menu was taken before it goes on |
| 2026-12-31 | **Now and then an interface test waits a whole minute at every step though Ferry is at rest**: "App animations complete notification not received, will attempt to continue". XCTest counts in the app how many of UIKit's animations began and how many stopped; when one stop is missing it waits its full minute before and after each step, until the app is started again, and the test runs into its time limit. The app is idle meanwhile. **Two kinds were seen, and the cause of neither is proven.** In one, two of UIKit's animations were still alive in the app's memory, with nothing running; the version before the pages that Ferry turns itself has this kind as often. In the other none was left in memory, and only the count was wrong; whether an older version has this kind was not tried. Such a failure says nothing of what the test tests: look for that line in the log first, and run the test again. Which kind it is, `heap <pid> -addresses 'UIViewAnimationState\|UIViewPropertyAnimator'` tells while the app still hangs | The first: New File > Text in a folder, 3 of 112 on b7f74d3 and 3 of 138 on fce2cc4, two simulators side by side. The second: a PDF in two pages, the iPhone turned under drags; seen only while a second simulator of the same trial was at work, and in none of 12 whole runs without it (4 on 29c2c74, 3 on 687dc5d, 5 on 37384bb) |
| 2026-12-31 | **Nothing in an Android WebView keeps a script from sending by WebRTC.** `blockNetworkLoads`, `shouldInterceptRequest` and a Content-Security-Policy of `default-src 'none'` stop pictures, frames, `fetch` and sockets, but not an `RTCPeerConnection`, which sent packets from a page that might load nothing. The policy's `webrtc 'block'` is in the specification and in no WebView tried (91 and 145: "Unrecognized directive"). So Ferry runs no script without the internet allowed. Silence at a listener proves nothing until the same page has been heard there with everything allowed: the newer emulator's packets never arrived in either case | `make android-walk-files`, the step `pages`, on Android 12 |
| 2026-12-31 | Android's PDF reader reports a link to another page only when it is an action that names a position (`/A` with `/XYZ`). One that says "fit the page" (`/Fit`), or that has a bare `/Dest`, is left out without a word | Android 17, `PdfRenderer.Page.getGotoLinks` on files made for it. Ferry can follow only what is reported |
| 2026-12-31 | A Compose `pointerInput` block keeps the values of the drawing in which it began. A double tap that should have made a PDF's page whole again made it larger still, because the block still saw the page as it was first drawn. Whatever changes goes in the keys, or through `rememberUpdatedState` | The PDF walk on Android 12 and 17. Colour at one dot had not shown it; the page's own bounds did |
| 2026-12-30 | A Material sheet on Android is a window that hands the system's Back to the dispatcher it was made under. Each of Ferry's panes has one of its own, so a sheet opened in a pane never heard of Back, and Back left the screen under it | Seen in the emulator: Get Info stayed. `ui/common/Sheet.kt` gives the sheet's own window its own |
| 2026-12-30 | Compose starts a `pointerInput` block with the first touch. A second watcher launched inside it begins a moment later and misses that touch, unless it is started `UNDISPATCHED` | The first push on a PDF's page passed for a tap and hid the bars |
| 2026-12-30 | A menu of Android's that is still open, or still closing, takes the next touch wherever it lands. A switch in a menu over a page to swipe has to close the menu | A swipe right after Right to Left turned no page |
| 2026-12-30 | Ferry's `network_security.xml` refuses plain http to every address but 127.0.0.1, in a web view too. So a test that a page sends nothing proves nothing against another address: the silence is Android's. It has to be made against 127.0.0.1, and shown to be loud once the page is allowed | The walk's step `pages` |
| 2026-12-31 | **Giving a `PDFView` its document can end the app while that document's pages are drawn.** The drawing settings are the document's, one set for all its pages. `setDocument` puts the view's own there, on the main thread, and PDFKit's threads read them as they draw, with nothing between the two. So two views must never share a `PDFDocument`, and a view must not get the same one again after it has drawn it. Ferry gives every view a copy of its own, once (`PDFSheet.take`): `copy()` shares what was read of the file, keeps an entered password and how pages are cut, and goes on reading the old file when that is replaced or deleted | Once in 34 runs of the test that disturbs a page turn, iPad simulator, iOS 27.3: the thread that drew read `0x400000000000bad0` in `-[PDFPage renderingProperties]`. In a trial app with threads that only read the settings, one shared document ended the app at once, and copies lived through 584 views. Five copies of a file of 85 MB took 1 MB at most. An earlier form of this row blamed settings that were freed: 486 changes recorded in that test showed none |
| 2026-12-31 | **PDFKit's search for form fields stands still for good once very many documents are shown in a short time.** Each document waits for Vision on a thread of its own, and Vision needs one more of the same threads: with about 95 of them none went on, and every view and document stayed in memory. With a copy for each view thirty files were enough. What starts it is the view's own notification, `PDFViewVisiblePagesChanged`, which it asks for once, as it is made; `removeObserver` takes it away for good, and there is no other effect than that nothing is searched for forms and no words are read in pictures. So only a page without text, and the scroll, are shown by a view that reads, and at most 24 documents are read at once (`PDFSheet.mostRead`) | The page turner's test 105 times in one process, iPhone and iPad: 165 threads, the same ones in three samples. A trial app, iOS 27.3: 200 documents as they are, 269 threads and 194 documents still held after 40 s; 300 with the notification taken away, no search, 28 threads and none held. Not tried on a device |
| 2027-01-01 | **Cutting a page that a `PDFView` shows can end the app a moment later.** `PDFPage.setBounds` makes PDFKit lay the view out once more, by a block put off on the main queue, and that block reads a null pointer where the view has gone by then (`-[PDFDocumentView layoutDocumentView]`, from `didRotatePageNotification:`). Ferry did that wherever Trim Margins was switched while a file was open, 0.12.0 too. So a document is cut only where no view has it, and the views get a new copy (`PDFCanvas.cut`) | Once in Ferry's own tests, iPhone simulator, iOS 27.3. A trial app that cut the pages and closed the window at once ended 3 times of 3; with the first document cut and a new copy given to the view it lived 3 times of 3, 240 views each |
| 2027-01-01 | In Compose, a drag measured from the thing that is dragged is measured from something that moves under the finger: `draggable` on the line between two panes put it 128 px too far after one jump of 300 px, and 21 px short, the system's touch slop, after a slow one. The finger's place in the window, counted from where it came down, is exact in both | Measured with `input motionevent` on Android 17, before and after |
| 2027-01-01 | **On Linux, looking at a watched file is told like a change to it.** `notify` 8 reports every opening and closing, so a program that reads what it watches whenever it is told of something starts itself again without end. With whole folders it is worse: each run opens all of them, and the system's queue overflows, which counts as "anything may have changed". `notify` 9 can be asked for changes alone (`EventKindMask`), and then the system does not send the rest | An idle daemon in a Linux container used almost two processors; with the openings left out none in 20 seconds. No test had seen it |
| 2027-01-01 | **The first start of a newly built program can take a Mac a minute**, while the system checks it and the disk is busy. The second start takes milliseconds. A test that gives a new program a few seconds to answer fails only on the first run after a build | `ferry daemon run` in the tool's own tests on macOS, after a build and again |
| 2027-01-01 | `uiautomator` lists a Compose paragraph, and the links inside it only as nameless buttons: a walk has to press such a link by its place, and can do so only where the paragraph has one | The walk through Help, Android 17 emulator |
| 2027-01-01 | Android 17 shows only those of an app's notification categories that were used already; the others are behind "Show unused categories", under "Other" | The walk through Settings, emulator |
| 2027-01-01 | All settings read in one go can come back older than a change that was written meanwhile, and a switch then jumps back. Reading and writing take turns in Ferry for Android | `SettingsStore.kt`, found by its unit test |
| 2027-01-01 | A sync that another app's broadcast starts while Ferry is closed is refused a foreground service (Android 12 and later), so it has WorkManager's ten minutes and goes on at the next run | `AutomationReceivers.kt`, Android 17 emulator |
| 2027-01-01 | The page a plug-in shows needs the category `DEFAULT`, or an app that opens it by its action alone finds nothing. Answers reached an app Ferry had never seen without `<queries>` | A small test app on the Android 17 emulator |
| 2027-01-01 | The emulator's H.264 decoder (`c2.goldfish.h264.decoder`) fails on films that the emulator itself recorded: a film is to be looked at on a phone | The walk through the slideshows |
| 2027-01-01 | Android ends every app that has a file open on a card that is being taken out: its volume daemon (`vold`, `KillProcessesUsingPath`) sends SIGINT at once and SIGTERM five seconds later. Ferry was ended so in the middle of a copy. It ignores SIGINT now and lets go of its files by itself; a player that keeps one open longer probably still ends it | The walk of the places, with Android's virtual card, `dumpsys` and the log |
| 2027-01-01 | Android gives an app the right to read USB drives (`/mnt/media_rw/<ID>`) only as it starts, and All Files Access given while it runs does not change that. Cards are at `/storage/<ID>`; formatting gives a new ID, and a cloned card has the same one | The same, with the virtual disk mounted as USB drives are |
| 2027-01-01 | No packet of the computer's network reaches the emulator, so a server's announcement has to be sent from inside it | The walk of the places: `NsdManager` heard an answer sent there |
| 2027-01-01 | A Compose `Surface` stretches what is in it: a line of 1 dp made only to be read aloud covered the whole window, and hid everything else from the screen reader | The accessibility tree, Android 17 emulator |
| 2027-01-01 | Escape closes a Compose dialog but not a bottom sheet, and Android gives `onKeyShortcut` only the keys pressed with Ctrl | The walk through the keys |
| 2027-01-01 | The core's log pads its levels with spaces (`INFO `), so a filter has to trim them | `LogLines.kt` |
| 2027-01-01 | Android's PDF renderer follows a link that is an action and passes over one that only names its place (`/Dest`), which many documents have | `PdfFile.links` gives both; Android 17 |
| 2027-01-01 | The text of a PDF page and `selectContent` do not count alike on Android: after each word parted at the end of a line, the number to ask for is two lower than the letter's place in the text. Words went missing until every letter was compared | `LetterPlaces`, Android 17 |
| 2027-01-01 | One emoji on a PDF page makes Android give each letter as a line of its own | `PageRows`, Android 17 |
| 2027-01-01 | Closing a file on the shared storage that was deleted meanwhile throws `EIO` on Android 17. Ferry ended with it while a PDF was open | `PdfBytes.close()`; the walk through the PDF reader |
| 2027-01-01 | The buttons of headphones go to the app that last made a sound itself. A speech engine sounds in its own process, so they went nowhere until Ferry played half a second of silence | `PhoneStage.beHeard` |
| 2027-01-01 | A speech engine that is only starting answers that it failed: it has to be asked again before the phone is said to have no voice | `PhoneVoice` |
| 2027-01-01 | A Compose layout that says it is taller than its room is put in the middle of it, so a page made larger landed in the wrong place | `PdfCanvas.kt` |
| 2027-01-01 | The system's bar over a selection is in no `uiautomator` dump: a walk has to press it by its place | `walk_pdf_words.py` |
| 2027-01-01 | A trailing block goes to the last parameter of a Compose function, also to a new one. One more parameter at the end of `EmptyState` made four screens do at once, while drawing, what their button was for: no error, and no unit test saw it | `Common.kt`; found by walking the joined app |
| 2027-01-02 | tmux from 3.1 on gives a session open in two places the size of the one last typed in; to 3.0 the smaller one decides. From 3.2 on `attach-session -f ignore-size` leaves the size to the others, also while somebody types there, and `refresh-client -f '!ignore-size'` takes it back | tmux 2.3, 2.6, 2.9a, 3.0a, 3.1c, 3.2a, 3.3a, 3.4, 3.5a and 3.6 in containers |
| 2027-01-02 | A tmux client whose line died in silence stays listed as attached, so the session looks open to everybody and may keep a wrong size | The same |
| 2027-01-02 | `session_activity` of tmux changes when somebody attaches or types, and not when a program prints | The same |
| 2027-01-02 | tmux expands `#{…}` and `#(…)` in the name after `new-session -s` and in the folder after `-c` (2.9 and later): a folder's name could run a command. Ferry changes into the folder first and passes no `-c`, and its names have letters, digits and hyphens only | The same |
| 2027-01-02 | tmux without `-u` turns every letter that is not ASCII into `_` in what it lists | The same |
| 2027-01-02 | A newer tmux program with an older server says "server version is too old for client" to most commands, yet a plain `attach-session -t` works. An older program with a server of 3.5 prints nothing and ends with 0, as if there were no sessions, or waits for ever | tmux 2.3, 2.6 and 3.0a against 3.5a |
| 2027-01-02 | `destroy-unattached on` in a person's settings ends a session made with `new-session -d` at once, unless the same command sets it off for that session | tmux 2.3 to 3.6 |
| 2027-01-02 | `send-keys -X` came with tmux 2.4: before that copy mode can only be moved by keys, and does not end by itself at the last line. What is typed in copy mode never reaches the program | tmux 2.3 |
| 2027-01-02 | `display-message -c` with a terminal's name is a usage error in tmux 3.2a; `list-clients` answers the same question everywhere | tmux 3.2a |
| 2027-01-02 | A tmux command changes how its input is read. In a loop of `sh` that reads its steps from the same input, the second step never came, until tmux was given `/dev/null` | tmux 2.3, busybox `sh` |
| 2027-01-02 | A tmux server keeps the output of a program whose version it does not understand, for as long as it runs. Whoever reads that output to its end never finishes, the SSH channel included | tmux 2.6 as the server, 3.5a as the program |
| 2027-01-01 | The `age` tool picks an scrypt cost of 2^18, which is 256 MB of memory for one try; a file may name any cost up to 2^63. So a limit belongs in the reader, and a phone's background copy is written with 2^17 | `ferry-backup/src/seal.rs` |
| 2027-01-01 | scrypt built without optimization takes so long that a test looks hung. The packages it is made of are built with `opt-level = 3` in the development profile too | `core/Cargo.toml` |
| 2027-01-01 | A device location with an empty path is the top of the disk, or the folder the program runs in, to all code that joins paths. A folder that waits to be picked has a path below `/dev/null`, where nothing can be and nothing can be made | `ferry_db::unpicked_root` |
| 2027-01-01 | `serde_json` can change the last digit of a fraction when it is read back. A round-trip test over random fractions fails by chance | `ferry-backup/tests/file.rs` |
| 2027-01-02 | The app gives the core its `Documents` folder with a `/` at the end, and its path is another one on each installation. A backup that compared paths as they are wrote the whole container path into the file and asked for Ferry's own folder to be chosen | A wipe and restore on a simulator; `ferry-ffi/src/backup/gather.rs` |
| 2027-01-02 | On iOS 27, `accessibilityIdentifier` on a list takes the place of the identifiers of what `safeAreaInset` puts under it: a button there cannot be found by its own | `BackupFlowTests`, `restore.go` |
| 2027-01-02 | **A replaced version was lost for good when the answer to the overwrite was lost** (P1), in every release through 0.13.0, with S3 and a computer over SSH. The engine copies the old file to the trash, overwrites, and took the copy away again after any error, as if nothing had been replaced. The model and the scenarios had not met it: it takes a fault after the effect, on a store with whole writes and a copy of its own | Trials on Linux, a computer that stopped for 45 to 90 s; `spec_6_8_the_replaced_version_survives_a_lost_answer` |
| 2027-01-02 | **An error taken for "nothing happened" was found in more places than the one that lost a file.** None of these lost one: a file in the trash that no list had; 50 copies in the trash and a file that could not be replaced that day; a conflict copy made twice; a deletion nobody made, carried to the other side's trash; a `.syncignore` left aside under a hidden name | The scenarios, once the simulated store could do its work and then say that it had not. With the mend for the lost version taken out they find that loss in one history of ten |
| 2027-01-02 | On a store that takes `Docs` for `docs`, or holds no empty folders, a change feed can pass over a folder that went. A run then said "done" with the folder still on the other side, until the next walk. Since 0.6.0; no real store is known to be both and to have a feed | Five of 20,000 generated histories; `spec_6_23_a_folder_removed_by_another_spelling_is_gone` |
| 2027-01-02 | The command-line program had no Google Drive when it was built alone, and said so only to somebody who tried to sign in: its list of features left `drive` out. A build of the whole workspace adds up the features of all its crates, so every test run with `--workspace` had it. What is shipped is to be built, and tried, the way it is shipped | The first test of a sign-in in `ferry-cli` alone |
| 2027-01-02 | Homebrew on a Mac refuses a formula without a bottle when Apple's Command Line Tools are older than it wants, even one that only unpacks a program and compiles nothing | Installing Ferry's formula with a copy of Homebrew in a temporary folder on macOS 27 |
| 2027-01-02 | A completion script for zsh that lacks `#compdef ferry` in its first line works with `eval` and is never loaded as a file; and with it, the first Tab only loads it, unless the file ends by answering that Tab itself | Trying the file that Homebrew makes, in a terminal |
| 2027-01-02 | A repository cloned into a folder of its own (`ferry repo clone --into`) was forgotten, its files untouched, by the next change of the setup file: what tidies away folders that nothing uses looked at a folder alone, and not at the repository's own location inside it | `a_repository_stays_when_the_setup_file_changes`, `ferry-cli/tests/repo_by_itself.rs` |
| 2027-01-02 | A run on a computer whose files come in another way now ended as `unsupported`, "This storage cannot do that", and only trying the connection by hand brought up the question that was the real reason. The run keeps the reason now, as it does for a failing disk | A computer without SFTP whose connection said SFTP, `make stores-up` |

---

## 28. Ferry on a computer

Decided by the owner on 2027-01-01 (D-21). On a Mac, on Linux and in Windows through WSL2, Ferry is **one program for the terminal**, `ferry`, that is three things:

- a **daemon** that keeps syncs running with nobody there;
- a **terminal screen** that shows how they are and sets everything up;
- the **commands** of §24.6, for scripts and for people who prefer them.

There is no desktop app with windows. Previews, media, a PDF reader and a file manager are left to what the computer already has.

**Built so far:** everything in §28.2 to §28.10 but what each section says it lacks: `keep_wsl_running` (§28.4) and the gaps of the screen (§28.9). Copying a setup to another computer and taking one over from the phone (§28.11) are built as commands, and not yet on the screen's first page. The downloads of §28.15 are built and published nowhere yet. The order is ROADMAP §4.4, the construction ARCHITECTURE §15.

### 28.1 What it is for

| It does | It does not |
|---|---|
| Runs syncs by themselves: on change, on a schedule, after sleep, after a restart | Show or play files |
| Reaches everything the phone apps reach through the core: SMB, S3, WebDAV, Google Drive, SSH, a folder of this computer | Offer a file manager with two panes. Single copies and listings stay as commands |
| Uses a vault as a folder of a sync, so that a server can keep an encrypted copy in a bucket | Mount anything as a drive |
| Keeps chosen Git repositories up to date with the one-button sync (§11) | Edit code, or resolve a merge |
| Is set up completely from the screen, completely from commands, or from one text file | Need an account, a browser page or a second device |
| Waits quietly until somebody looks | Send notifications, mail or web calls (§28.8) |

Five rules settle what the rest leaves open:

1. **The promises are the same.** §7 and the guards of §6.9 hold on a computer without exception. Being unattended never makes a run bolder.
2. **Everything the screen does, a command does.** The screen changes nothing except through a command, and shows which one.
3. **The setup is a text file the person owns.** The screen and the commands edit that file; they keep no second truth beside it.
4. **One thing that is stuck stops only itself.** A sync that waits or needs approval holds up no other.
5. **Nothing listens on the network.** The daemon is reached through a socket file that only its user can open. A server is managed with `ssh -t server ferry`.

### 28.2 One program

| Typed | Result |
|---|---|
| `ferry` in a terminal | Opens the screen (§28.9). With no setup yet, the first steps (§28.10) |
| `ferry` with no terminal | Help, and status 2. A script never hangs on a screen |
| `ferry <command>` | Runs the command (§24.6) |
| `ferry daemon …` | Manages the daemon (§28.3) |

**Who does the work.** One process at a time has the data folder open, held by a lock on `ferry.lock` in it. The system lets go of the lock when a process ends, however it ends. (Before there was one, a second command took the first one's run for one left behind by a process that had been killed, ended it as interrupted, and the first command failed.)

- **A daemon runs:** every command is carried out *by the daemon*, with its output, its questions and its exit status passed through to the terminal that asked. The commands, their flags, their JSON and their statuses do not change. Three are never given to it: `daemon`, which is about it, and `errors` and `completions`, which open nothing.
- **No daemon runs:** the command takes the lock and does the work itself. Nothing is started behind anyone's back.
- **Another command has the lock:** it says which, and waits up to ten seconds, or as long as `--wait` says. Then status 12, *busy*.

A command given to the daemon keeps the folder it was typed in, so relative paths mean what they say. Ctrl-C stops the command, not the daemon. Closing the terminal stops a command that was printing, but not a sync run that it started.

What differs in a daemon, all of it because one core stays open:

- **Secrets are in one place**, the daemon's. A command that names another with `--secrets` or `FERRY_SECRETS` is refused and told how to go on; one that names none uses the daemon's.
- **A vault is open for the commands that use it**, and locked when the last of them ends. Another command of the same user can use it meanwhile without the password. A command with `--skip-unreadable` and one without never have a vault open together: the later one waits (§10.4).
- **`ferry due --network …` and its like** state the device's circumstances for the whole core, so two such commands take turns, and what was true before is put back.
- **Folders that no sync uses any more** (§6.21) go at the earliest an hour after they were made. Alone they go at the next command, because each starts the core.
- **If the daemon is killed**, a command that it had not begun is done anyway, by the next daemon or alone. One that had begun ends with status 1, `cli.daemon.lost`, because nobody can say how far it came.

### 28.3 The daemon

| Command | What it does |
|---|---|
| `ferry daemon install` | Starts the daemon now and at every login or start of the computer, in the way that computer has (below). It says what it will do first. Run again, it repairs what is there, and leaves a daemon alone that is as it should be. One that somebody started by hand ends, and the system's takes over |
| `ferry daemon uninstall` | Undoes exactly that. Setup, history and files stay |
| `ferry daemon start`, `stop`, `restart` | `start` puts it in the background and returns once it answers; started twice, it is one daemon. `stop` stops what is under way between two pieces of a file, waits for it up to 30 seconds, and returns once the daemon has gone. Nothing half-copied is left under a real name, and the next run carries on (§7, P4). `restart` keeps secrets where they were |
| `ferry daemon run` | Runs it in the foreground, for a container or a supervisor of one's own. Ctrl-C, `SIGTERM` and `SIGHUP` do what `stop` does |
| `ferry daemon status` | Running or not (status 25), since when, which version, started by what, where secrets are kept |
| `ferry daemon log [--follow]` | The log of §14.6, with the same rule: no secret and no file content. Each command is in it by its name alone, never with its arguments |

| Computer | What `install` uses | To know |
|---|---|---|
| Mac | A launch agent of the user, `com.roadwaffle.ferry.daemon` | It runs while the user is logged in. macOS guards Desktop, Documents, Downloads, iCloud Drive and other disks: `install` has the daemon look into each folder that a sync names, and says which one needs permission and where to give it ⚠ V-51 |
| Linux with systemd | A user service, `ferry.service` | Without `loginctl enable-linger` a user's services stop at logout. `install` says so and offers to turn it on; `--linger` and `--no-linger` answer beforehand. Where only an administrator may, it prints the line for them. `uninstall` turns off only what `install` turned on |
| WSL2 with systemd | The same user service | Windows stops a WSL system soon after its last terminal closes. The daemon keeps it running for as long as it runs itself; `keep_wsl_running = false` turns that off ⚠ V-52 |
| WSL2 without systemd | Nothing yet | It says how to switch systemd on, in two lines of `/etc/wsl.conf` ⚠ V-52 |
| Anything else | Nothing | It prints the one line, `ferry daemon run`, to put into whatever starts programs there |

Installed, `start`, `stop` and `restart` go through the system's own tool. A daemon that crashed is started again after half a minute; one that somebody stopped stays stopped until the next login. It belongs to one data folder, and a second one is refused (7). Where there is neither launchd nor systemd the status is 8.

**An update of the program** changes nothing in what is installed: the path in it is the one that was typed or that the shell found, not the file behind it, which a package manager puts into a folder of each version.

It never runs as root. Asked to, it refuses, and says why: files would belong to the wrong user.

**A new version.** A command that finds a daemon of another version does nothing, says so, and on a terminal offers to restart it and then goes on. Without a terminal, or with `--json`, the status is 12 and the code `cli.daemon.other-version`. Runs under way end as with `stop`. `ferry daemon stop`, `restart` and `status` work with a daemon of any version.

**What it costs when idle** is a target to measure, not a promise: under 40 MB of memory, and no work at all between events beyond one look at the clock a minute. Measured on 2027-01-01 with one sync of 400 files: 27 MB for a release build on Linux (arm64), and a few hundredths of a second of processor time in two minutes.

### 28.4 The setup file

`$XDG_CONFIG_HOME/ferry/ferry.toml`, by default `~/.config/ferry/ferry.toml`, on a Mac too. `FERRY_CONFIG` names another. A data folder that is given with `--data-dir` or `FERRY_DATA_DIR` has a setup of its own, `ferry.toml` in it, so that two data folders never share one by accident. `ferry config path` says which it is. It is meant to be read, edited by hand and kept in Git.

```toml
version = 1

[connection.NAS]
kind = "smb"
address = "nas.local"
user = "sam"

[connection.Bucket]
kind = "s3"
address = "s3.example.com"
bucket = "backups"
key_id = "EXAMPLE"

[vault.Private]
in = "Bucket:private"
unlock = "stored"                  # or "ask", the default

[sync.Photos]
folders = ["~/Pictures", "NAS:photos"]
mode = "two-way"                   # or "mirror", "add-only"
when = ["change", "every 15 minutes"]

[sync."Papers, encrypted"]
folders = ["~/Documents/Papers", "Private:"]
mode = "mirror"
when = ["02:00"]
skip = ["*.tmp", "Drafts/"]
computers = ["mini"]               # only here; without the line, everywhere

[repository.notes]
folder = "~/notes"
when = ["change after 30 seconds", "every 15 minutes"]
```

- **A folder** is a path of this computer (`~/…` or `/…`), or `name:path`, where the name is a connection, a vault or a named location; these three share their names, and no name has a colon in it. `name:` is all of it. On SMB without a `share` line the first part of the path is the share. An S3 connection names its `bucket`, and the path is inside it. The first folder in the list is the first folder of the sync (README).
- **A missing line means the default.** `ferry config show --all` prints every setting with its value.
- **No password, key or token is ever in it.** A word that looks like one (`password`, `secret`, `token`) is refused, with the command that stores it properly, and so is an address with a password in it. What was written there is not repeated in the message.
- **The screen and the commands change only the lines they must.** Comments, order and blank lines stay. The file is written whole to a new file and moved into place, and the version before is kept as `ferry.toml.before`. A file that is a link stays one. What was set up before there was a file is written into it by the first command that changes the setup, or by the daemon.
- **A command that changes the setup uses the file first**, so that it works on what the person wrote. If the file has a mistake, the command is refused and nothing is done. If the file is missing or empty, it is written again from the last good one, and the command says so.
- **If the file changed since the screen read it**, the screen reads it again and applies its one change to the new text. If the same line changed, it shows both and asks.

The tables and their lines:

| Table | Lines |
|---|---|
| `[connection.NAME]` | `kind`, `address`, and by kind: `away_address`, `port`, `share`, `sign_in`, `user`, `domain`, `region`, `bucket`, `prefix`, `key_id`, `bucket_in_address`, `certificate`, `folder_id`, `public_key`, `host_key`, `folder`, `terminal` (`"automatic"`, `"mosh"`, `"tmux"`, `"plain"`: how the apps open a terminal there, §8.12), `account` |
| `[location.NAME]` | `folder`: a folder with a name, for use as `NAME:path` |
| `[vault.NAME]` | `in`, `unlock` |
| `[sync.NAME]` | `folders`, `mode`, `when`, `skip`, `conflicts` (`"keep-both"`, `"newest"`, `"first-folder"`, `"other-folder"`), `enabled`, `guard_percent`, `trash`, `trash_days`, `review_first_run`, `include_git`, `max_file_size`, the conditions (`only_on_power`, `only_on_networks`, `only_on_wifi`, `only_with_tailscale`, `not_on_low_power`), and `computers` and `not_on`: the only computers it runs on, and those it does not |
| `[repository.NAME]` | `folder`, `when`, `computers`, `not_on`: a clone on this computer, when it syncs (§28.7), and on which computers |
| The top | `version`, `keep_wsl_running` (checked, not yet followed: step 5) |

`when` is a list of `"change"`, `"change after 30 seconds"`, `"every 15 minutes"` (or hours, days), `"02:00"`, `"cron 0 3 * * 0"`, `"open"`, `"by hand"` and `"automation"`. A computer is called by the first part of its name in the network, or by what `FERRY_COMPUTER` says; `ferry config path --json` shows it.

**What Ferry does with a change** of the file: the daemon within a second or two of it being saved, and without a daemon the next command:

| The file | Ferry |
|---|---|
| Is right | Applies it. A sync that is running finishes its run with the old setup first |
| Is right, but something in it cannot be done now: a server does not answer, a disk is not plugged in, a vault is locked, a password is missing | That entry waits and is tried again; the rest is applied. `ferry config check` and `ferry daemon status` say what waits and for what |
| Has a mistake anywhere, or cannot be read | Applies none of it, goes on with the last good setup, and reports line, column and what would be right. `ferry config check` does the same without applying, and `ferry config restore` writes the last good file again and keeps the other as `ferry.toml.before` |
| Is missing, or sets nothing up and did before | The same: goes on, and reports it. **A lost file never counts as "remove everything"** |
| Changes the mode or a folder of a sync that has run | That sync shows its changes and waits for approval once (§6.9, `needs_preview`) |
| No longer has an entry | It is **set aside**, not removed: a sync no longer runs, and no file is touched. Put back later, it goes on where it was. A connection or vault keeps its stored password. Only `ferry sync remove`, `connection remove` and `vault remove` forget one for good |
| Has a sync under a new name, with the same folders and mode, and the old name is gone | A rename. Its history stays |
| Is one this computer has never seen (a copied file, a new computer) | Nothing runs yet. `ferry status` and the screen list what would start here, and one yes starts it: `ferry config apply --yes`. Choosing only some syncs and repositories (`--only NAME,NAME`) writes this computer into the `not_on` line of the others. A `computers` line would switch them off everywhere else |

**Kept in the database instead**, because it is not setup: what each sync remembers, history, conflicts, trash, approvals, a pause, and the files told not to sync one by one (§6.14).

### 28.5 Secrets

As in §24.6, the place is chosen once and said out loud, never changed silently. `ferry` picks the first that works, **names it**, and remembers it in the data folder (`secrets.place`). `--secrets` and `FERRY_SECRETS` go before it, and the first place they name is remembered as well, but for `memory`. If a remembered place does not answer, that is an error and never a reason to take the next one. `ferry secrets list` and `ferry daemon status` show it; the first also says which password is stored or missing, and `ferry secrets ask [<name>]` asks for what is missing. `ferry secrets move <place>` moves everything to another, with a daemon running too: each is copied and read back, then the new place is used, and only then are the old ones deleted.

| Order | Place | Works when |
|---|---|---|
| 1 | `keychain`: the login keychain | On a Mac |
| 2 | `keyring`: the desktop's keyring (Secret Service) | On a Linux desktop, if it is open and the daemon does not run while nobody is logged in (lingering). Ferry never asks anybody to open it: a locked one is an error (11), and what needs the password waits |
| 3 | `systemd`: a file in the data folder that `systemd-creds` encrypts for this user on this computer | With systemd 256 or later: Ubuntu 26.04 and Debian 13, not Ubuntu 24.04 |
| 4 | `file`: a file only the user can read | Everywhere. It is not encrypted, and `ferry` says so once, when it is chosen |

**A vault's password** is not kept unless the setup says `unlock = "stored"`. With `"ask"`, its syncs wait after a start until `ferry vault unlock <vault>`, or Unlock on the screen, and then it stays unlocked until the daemon stops or somebody locks it: idleness locks nothing here, because an unattended sync is always idle to a person. The password goes over the daemon's socket, into memory, and nowhere else. Its waiting syncs start at once. Who wants a vault to lock by itself all the same gives it a time: `ferry vault set <vault> --lock-after`.

`ferry vault unlock <vault> --keep` writes `unlock = "stored"` and keeps the password in the place above; `ferry vault lock` forgets it again. A kept password is there for syncs with nobody around: that is what it is kept for. So a vault whose line says `"stored"` opens by itself after a restart.

**Google Drive** is signed in to in the browser, with a client ID of the Desktop type (§8.5). On a computer without a browser `ferry drive login` prints the address to open on any other one; the page that then fails to load has the answer in its address, and that address is pasted back ⚠ V-54. Over SSH it always does so, since a browser would open in front of somebody else. What is pasted is not shown, and a wrong paste says what is wrong and asks again. The account and its client are in the secret store of this computer and not in the setup file, so each computer signs in once.

### 28.6 When a sync runs

The rules are those of §5.3 to §5.7. What a computer adds:

- **On change is real.** The daemon watches the folders of this computer and runs the sync once they have been quiet for five seconds. What a watcher reports is a hint; every run still compares everything. When the system has lost count of the changes, everything is looked at.
- **A folder that is never quiet** gets its run all the same, after 60 times the delay: five minutes. A file that is still being written is taken by a later run.
- **What a sync writes does not start it again.** After a run, each reported path is compared with what that run left there. Only a difference counts, so a change that somebody makes during the run is not lost.
- **Folders that cannot be watched are looked at on a timer**, every 5 minutes: Windows folders seen from WSL2 (`/mnt/c`), network mounts, and any folder once the system has no watches left. The sync says so: "Checked every 5 minutes: Windows folders cannot be watched from here."
- **The other end** is looked at every 15 minutes, by comparing all of it. Google Drive has a list of changes that would make this cost almost nothing; using it is not built yet.
- **A new sync** therefore has `when = ["change", "every 15 minutes"]` unless it is given something else. Times (`"02:00"`), intervals and cron expressions (`"cron 0 3 * * 0"`) can be mixed.
- **After sleep or a restart**, whatever was missed is one run, not one for each time missed. A server that did not answer before is tried again at once.
- **A time of day is the local one**, also on the nights the clocks change: a time that comes twice runs once, and one that is left out runs at the next moment there is. A clock that is set back or ahead costs one run at most.
- **Conditions** start out empty: any network, on battery too. `only_on_power = true` and `only_on_networks = [...]` exist for laptops.
- **A disk that is not plugged in** makes its syncs wait until it is back; only a run that was the first to find it gone has failed. Within a minute of its return they run once. An empty folder where the disk should be stops the run, which then needs approval (§6.9, §6.19); when the disk is back, that run is made again and nobody needs to answer.
- **Up to three syncs run at once**, and never two that share a folder.

`ferry pause [<sync>] [for 2h]` holds all syncs, or one, until the time is up or `ferry resume`. A pause outlasts a restart, and the screen and `ferry status` always show it. A run under way ends first, and `ferry sync run` still works. The pause belongs to this computer and is not in the setup file. While all are paused, one alone cannot go on.

### 28.7 Git repositories

Each `[repository.…]` names a folder that is a clone. The daemon does the one-button sync of §11 on its triggers: get, commit, send. Whatever §11 stops for stops here as well and needs a person; the working copy is left as it was. A commit made unattended has the message template of §11, with this computer's name.

- **When.** `when` is that of a sync. Left out of the file it means `["change after 30 seconds", "every 15 minutes"]`: with a shorter wait every pause in writing would be a commit. `ferry repo add` and `repo clone` write `["by hand"]`, and `ferry repo set <repo> --when "…"` or `e` on the screen gives it a time: nobody's half-finished work is sent because they let Ferry show a repository.
- **A change** is any in the folder. Ferry looks whether there is something to commit or to send before it starts a run, so git's own files start none. A commit made with another program is sent.
- **The folder must be a clone.** If nothing is there, the entry waits and names `ferry repo clone`: a file that is copied from another computer must not fill a disk by itself.
- **How it signs in is not in the file.** `ferry repo set <repo> --user` or `--account` says it once on each computer.
- **Out of the file** it no longer syncs by itself; the clone stays. Its folder cannot change under the same name: that is another repository.
- **Pauses** hold repositories with all the syncs; one alone is paused with `--when "by hand"`.

### 28.8 What needs a person

The daemon sends nothing. It is asked: on the screen, or with `ferry status`.

```text
$ ferry status
2 need you · 1 waiting · 6 fine                       daemon running 12 days

  Papers, encrypted   Needs approval   would delete 412 of 980 files in Private
                                       ferry sync plan "Papers, encrypted"
  Photos              1 conflict       IMG_2041.jpg changed in both folders
                                       ferry sync conflicts Photos
  Music               Waiting          NAS does not answer, since 09:12
```

- **What needs somebody is on top, each with the command that deals with it.** What is fine is a number, until `--all`.
- **`--short`** is one line for a shell prompt or tmux, and nothing at all when all is well: `ferry: 2 need you`. It answers in under 50 ms, and never waits for a server.
- **`--watch`** keeps it up to date. **`--json`** has everything.
- **Exit status**: 0 when nothing needs anybody, 20 for problems or conflicts, 21 for needs approval, 23 for a failed run; the worst wins. Waiting is 0: it clears by itself. So does a run that was cut off, by a crash or the end of the computer's day: it waits, with the time at which it goes on, and is not a failed run unless the sync only runs by hand. If no daemon runs, the first line says so, and the status is 25 if the setup has syncs that should be running.

What counts as needing a person: a run that needs approval, a conflict, files that could not be copied in two runs in a row (the same file both times: on a busy computer some other one is open at any moment), a sign-in that was refused, a computer over SSH whose key was not accepted yet or whose files come in another way now (§8.12), a folder from an export that is not picked yet, a vault to unlock, a full disk, a mistake in the setup file, a repository that stopped, and anything that has waited for more than a day. A setup file that is new to this computer needs one too, and `ferry status` names the syncs it would start. A refused sign-in counts as a failed run for the exit status; all the others without a status of their own count as problems. What is paused, and a sync whose disk is away, wait and need nobody.

**A question that is a person's is never answered by a run**, nor by `--yes`. A sync on a computer whose files come in another way reads, writes and deletes nothing, and the status names `ferry connection files <connection>`. On the screen Enter on that sync, `o` on the connection, and trying the connection all ask the same question.

### 28.9 The screen

Calm, and readable at 80 by 24. It is a view of the daemon: closing it stops nothing, and several can be open at once.

```text
 Ferry   1 Syncs  2 Connections  3 Vaults  4 Repositories  5 Activity  6 Settings
 2 need you: Papers, encrypted · Photos                            n next one
────────────────────────────┬───────────────────────────────────────────────────
 ! Papers, encrypted        │ Photos                                two-way
 ! Photos                   │ ~/Pictures  ⇄  NAS:photos
 ~ Music           waiting  │
 ● Camera             64%   │ 1 conflict      IMG_2041.jpg changed in both
 ✓ Books             09:41  │ Last run        09:40 · 14 copied · 38 s
 ✓ Recipes           09:30  │ Next            on change, or 09:55
 ✓ Music videos      02:00  │ Last 24 hours   ··▂···▁····█··▁···!
 – Old laptop          off  │
                            │ s sync now   p preview   c conflicts   e edit
────────────────────────────┴───────────────────────────────────────────────────
 Camera: uploading DSC_0192.raw  31 of 48 MB   11 MB/s       : commands   ? keys
```

| Tab | Shows | Does |
|---|---|---|
| **Syncs** | Every sync with its status, the chosen one in full: folders, last and next run, the last 24 hours, problems | New, edit, sync now, stop, preview, approve, resolve, pause, turn off, remove, history, trash and put back |
| **Connections** | Each with how it is, and what uses it | Add, test, sign in again, edit, remove |
| **Vaults** | Locked or unlocked, where its encrypted files are, which syncs wait for it | Create, add, unlock, lock, keep the password |
| **Repositories** | Branch, what is to get and to send, when it syncs, the last sync | Add, clone, sync now, edit, stop syncing |
| **Activity** | What is being copied, and the runs so far, newest first, each down to its files | Stop, filter, open a run |
| **Settings** | Defaults, the daemon, where secrets are, the setup file | Change, install the daemon, open the file in `$EDITOR`, check it |

**Keys.** `j` `k` and the arrows move, Enter opens, Esc goes back, Tab changes panes, `1`–`6` change tabs, `/` finds, `n` goes to the next thing that needs somebody, `?` shows the keys that work here, `q` leaves. The mouse works: click, double-click, wheel. `:` opens **the list of all commands**, found by typing a few letters. There is no prefix key, since nothing else runs inside it.

**Rules for it:**

- **Each action says its command.** The list of commands and the foot of every form show what would be typed in a shell, and Ctrl-Y copies it (letters are typed there). It reaches the clipboard of the person's own terminal, over SSH too, where that allows it (OSC 52). Whoever sets up one sync on the screen can script the next ten.
- **A form is one page**, with the defaults filled in, checked while it is typed in, and with the exact lines that it will put in the setup file shown on request. Adding a connection tries it at once.
- **A folder is chosen by looking**, on this computer, in any connection, in any unlocked vault; a new one can be made there. That is the one place where files are browsed.
- **Preview is the centre of trust.** It lists what would be copied, replaced and deleted, in which folder, largest first, and Approve is on that page.
- **Nothing that is offered is then refused.** Remove says what goes with it, and does all of it after one yes (§16).
- **Asks only when it matters**: a deletion, an approval, a removal. Never "are you sure you want to leave".
- **Colour is never the only sign.** Each status has its character and its word. `NO_COLOR`, light and dark terminals, and terminals without Unicode are supported.
- **The words are the README's.**

**When it opens**, the line under the tabs says what happened since it was last looked at: "Since yesterday 18:04: 31 runs, 412 files, 1 needs you".

**`ferry why <file>`**, and Why? on the screen, answer the question every sync program leaves open: is this file synced, by which sync, what was last done with it and when; or, if not, which rule in which line of which file leaves it out. The file is given as a path of this computer or as `<location>:<path>`, and need not be there any more.

**What is in the setup file and waits** is on the screen too, before the others, with the reason, and can be edited, tried again or removed.

**What the screen does not do yet.** It installs no service, and takes over no setup from another computer but by using a `ferry.toml` that is there; an export is brought in with `ferry config import`. A connection cannot get another name, here or by a command. In Activity, a run is stopped from its sync. The places of this computer, the connections and the vaults are at the top of every choice of a folder; hidden folders are listed with the others.

### 28.10 The first five minutes

`ferry` on a computer that has no setup shows one page, each part of which can be skipped:

1. **Bring a setup**: a `ferry.toml`, or an export from a phone (§28.11; with the command, not yet on this page). Or start fresh.
2. **Where passwords will be kept**: the place found (§28.5), already chosen.
3. **Connect something**: a server, a bucket, Google Drive, a computer over SSH, or nothing yet.
4. **Make a sync**: two folders, and Start Syncing.
5. **Keep it running**: install the daemon, with what that means here.

The same without a screen: `ferry setup --yes`, and then the commands.

### 28.11 From one computer to another, and from the phone

Devices stay separate; only the setup is copied.

- **Computer to computer:** copy `ferry.toml`, by hand, with Git, or `ferry config export`. Then `ferry config apply --yes` starts it, `ferry secrets ask` goes through what is missing and asks for each, and a computer over SSH whose key is not in the file is accepted with `ferry connection trust`. `ferry config export --with-secrets` makes one file with everything instead, `ferry.toml` included, and asks for a passphrase to encrypt it with (§13); `--no-passphrase` leaves it readable, says so, and makes the file with mode 0600. `ferry config import <file> --yes` brings it in, and each sync is then switched on with `ferry sync set <sync> --enable`.
- **Phone to computer, and back:** the export of §13. `ferry config import <file>` shows what the file has, lets each item be taken or left, and adds it to `ferry.toml`. A folder of the phone has no counterpart, so its syncs wait, and `ferry status` and the screen ask for a folder of this computer.
- **Google Drive** needs a client ID for each kind of device (§8.5). Whether a sign-in made on the phone can be used here with the phone's own client ID is ⚠ V-55.
- A sync that came from elsewhere starts as a first run. It deletes nothing (P8).

### 28.12 Windows

First WSL2, with the Linux program as it is. Windows folders are reached under `/mnt/c`, looked at on a timer (§28.6), and a Linux system that cannot keep the difference between `a.txt` and `A.txt` there is treated as any other store that cannot (§6). Names that Windows cannot use (`con.txt`, a dot or a space at the end, any of `\ / : * ? " < > |`) are skipped and reported there, as on an SMB share (§6.5): WSL2 would write them without a word, some with other characters in them, and Windows programs could not open them. A Windows share mounted with `cifs` is not treated so yet.

Native Windows comes later, and is kept possible: the socket, the service, the watcher and the secret store are each behind one interface (ARCHITECTURE §15), and no other part of the daemon or the screen may assume Unix.

### 28.13 Public surface

Added to §24.3: the setup file's format and its `version`, the daemon's commands, `ferry status` with its JSON and statuses, `--wait`, and the statuses 12 and 25. The messages between `ferry` and its daemon are *not* public; the two are always the same version.

### 28.14 Left out on purpose

| | Why |
|---|---|
| Notifications, mail, web calls | The owner looks at the screen or asks `ferry status`. What a person wants to send can be built on `ferry status --json` |
| One Ferry managing another over the network | It needs pairing, permissions and a port. SSH does it already |
| Loosening a guard for a sync | The same guards everywhere |
| Desktop apps, a menu bar icon, mounting a vault as a drive | D-21 |
| Running as root for several users | One user, one daemon |

### 28.15 What people download

The page for a person, from installing to removing, is `docs/guides/command-line.md`, and it is in each package. **Nothing is published yet**: when, and under which signature, is the owner's to say.

| Package | Runs on |
|---|---|
| `ferry-macos-arm64.tar.gz`, `ferry-macos-x86_64.tar.gz` | macOS 13 or later |
| `ferry-linux-arm64.tar.gz`, `ferry-linux-x86_64.tar.gz` | Linux and WSL2 with glibc 2.31 or later (Ubuntu 20.04, Debian 11). Not Alpine, whose C library is another |

In each: the program, this licence, the licences of everything linked in, and the page. Beside them are `ferry-checksums.txt` (SHA-256), `install.sh` and the Homebrew formula `ferry.rb`.

- **Every kind of storage is in every package**: SMB, S3, WebDAV, Google Drive and SSH. mosh is not: it is for the terminal of the phone apps (§8.12), and `ferry` opens no terminal on another computer.
- **The install script** puts one file, `ferry`, into `~/.local/bin` (`FERRY_INSTALL_DIR`), never as root, and changes no shell file: it says which line is missing. A download whose checksum differs, or a program that does not run here, leaves what was there. Run again it updates, and restarts a daemon that runs.
- **Homebrew** installs the same files, with completions for bash, zsh and fish.
- **The Mac's signature** names nobody until the owner has a Developer ID certificate used for it (`FERRY_SIGN_IDENTITY`). Until then a package fetched with a browser is stopped by Gatekeeper, one fetched by the script or Homebrew is not, and after an update macOS may ask again for the keychain and for the folders it guards ⚠ V-51.
