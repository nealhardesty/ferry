# Ferry documentation

The four documents at the top of the repository are the specification:

| Document | Answers |
|---|---|
| [README.md](../README.md) | What Ferry is, how to get it, how to build it |
| [SPEC.md](../SPEC.md) | What Ferry does, and the exact rule for each case |
| [ARCHITECTURE.md](../ARCHITECTURE.md) | How it is built and why |
| [ROADMAP.md](../ROADMAP.md) | What is planned, what is unknown, what is parked |

This folder holds what sits beside them.

## Setup guides

| Guide | For | State |
|---|---|---|
| [Your own Google client ID](guides/google-client-id.md) | Signing in to Google Drive (SPEC §8.5) | Corrected against Google's documentation and a first pass through the console. The sign-in screens exist in the app; no sign-in has been completed with Ferry on a phone (V-03) |
| [Nightly sync with a Shortcuts automation](guides/nightly-sync-ios.md) | Dependable scheduled sync on iPhone (SPEC §21.1) | Written; describes this build |
| [Starting syncs from other Android apps](guides/automation-android.md) | Tasker and the like, and apps of one's own (SPEC §21.2, §21.3) | Written; describes this build |
| [Ferry on a computer](guides/command-line.md) | Installing the `ferry` command, the first sync, starting at login, updating, removing (SPEC §28.15) | Written; the downloads it names are not published yet |
| Installing Ferry's certificate authority | Web shares without a browser warning (SPEC §12.6) | Phase 6 |

## Help

Ferry has its own manual, called Help in the app: short pages bundled with the app, shown under Settings, searchable and readable offline (SPEC §22.5). The code and the file names call it the handbook.

The pages are Markdown, one file each, in [`apple/Ferry/Features/Handbook/Pages/`](../apple/Ferry/Features/Handbook/Pages/). That folder is the one source: the app's build copies it into the bundle, and it reads well enough on GitHub to serve as the published copy. Nothing is generated into `docs/`, and there is no `docs/handbook/`.

| Page | File | State |
|---|---|---|
| Connections and locations | `handbook-connections.md` | Describes this build |
| Tailscale | `handbook-tailscale.md` | Describes this build |
| Browsing and saving to Ferry | `handbook-browse.md` | Describes this build |
| How a sync works | `handbook-sync.md` | Describes this build |
| What the status icons mean | `handbook-marks.md` | Describes this build |
| Choosing what not to sync | `handbook-leaving-out.md` | Describes this build |
| Nightly sync on iPhone | `handbook-nightly.md` | Describes this build |
| Syncing while Ferry is closed | `handbook-background.md` | Describes this build |
| Notifications | `handbook-notifications.md` | Describes this build |
| Shortcuts | `handbook-shortcuts.md` | Describes this build |
| Conflicts and trash | `handbook-conflicts.md` | Describes this build |
| Vaults | `handbook-vaults.md` | Describes this build |
| iCloud Drive | `handbook-icloud.md` | Part built, and says which part |
| Sharing on your network | `handbook-sharing.md` | Not available yet: describes how it will work |
| Git | `handbook-git.md` | Not available yet: describes how it will work |
| Moving to another phone | `handbook-moving.md` | Not available yet: describes how it will work |
| App Lock and privacy | `handbook-app-lock.md` | Describes this build |
| When something goes wrong | `handbook-troubles.md` | Describes this build |

A page describes only what is built. What is not has a note that begins "Not available yet". Every word a page uses is from the glossary in [README.md](../README.md), "Words Ferry uses", and every button it names is the app's current label; `make words-check` reads the pages. The order of the list, and which screens link to which page, are in `HandbookTopic` (`apple/Ferry/Features/Handbook/HandbookPage.swift`); CONTRIBUTING.md says how to add a page.

## Design

[`design/`](design/README.md) holds the app icon's master artwork and its colours. `make icon` renders it.

## Handoffs

[`handoff/`](handoff/) holds a short note from whoever last worked on each area: what exists, how to run and test it, what is unfinished, what surprised them. AGENTS.md describes the form.

A note is true of the day it was written, which it gives. Later notes say where they overtook an earlier one.

| Note | Covers |
|---|---|
| [scaffolding.md](handoff/scaffolding.md) | The build, the workspace skeleton and the documents |
| [store.md](handoff/store.md) | `ferry-store`: the storage interface, the layers, the simulated store, device folders |
| [smb.md](handoff/smb.md) | The SMB backend, and the checklist for a real NAS |
| [s3-webdav.md](handoff/s3-webdav.md) | The S3 and WebDAV backends |
| [drive.md](handoff/drive.md) | The Google Drive backend and its fake |
| [db.md](handoff/db.md) | `ferry-db`: the schema and its migrations |
| [vault.md](handoff/vault.md) | `ferry-vault`: reading, writing and creating Cryptomator vaults |
| [engine.md](handoff/engine.md) | `ferry-engine`: the planner, applying a plan, the scenario tests |
| [engine-fix.md](handoff/engine-fix.md) | Five faults in the core fixed at their cause; damaged files |
| [engine-rules.md](handoff/engine-rules.md) | Name collisions, and no sync through a vault that skips unreadable entries |
| [ops.md](handoff/ops.md) | `ferry-ops`: the transfer queue, Browse support, archives, search |
| [serve.md](handoff/serve.md) | `ferry-serve`: the loopback player |
| [api.md](handoff/api.md) | `ferry-ffi` and `ferry-cli`: the core's one API and the `ferry` command |
| [core-gaps.md](handoff/core-gaps.md) | What the iOS screens asked of the boundary, added |
| [core-fix.md](handoff/core-fix.md) | Six faults the iOS integration pass found in the core |
| [ios-foundation.md](handoff/ios-foundation.md) | The Xcode project, the bindings, the `ios-*` targets up to a signed package |
| [ios-setup.md](handoff/ios-setup.md) | Connections, locations, vaults, Settings, App Lock, Welcome, the Help screens |
| [ios-browse.md](handoff/ios-browse.md) | Browse, Transfers, the viewers, the editor, the player |
| [ios-syncs.md](handoff/ios-syncs.md), [ios-syncs-adopt.md](handoff/ios-syncs-adopt.md) | The sync screens, and their move to the core's newer calls |
| [ios-integration.md](handoff/ios-integration.md) | The app as one thing, walked as a first-time user |
| [phase2-gaps.md](handoff/phase2-gaps.md) | What closed phase 2 in the app, iCloud Drive as far as it goes, and the final test runs |
| [docs-upkeep.md](handoff/docs-upkeep.md) | The documents brought back in step with the code on 2026-12-24, and what is still out of step |
