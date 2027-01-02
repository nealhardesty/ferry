# Ferry

<img src="docs/design/icon.svg" alt="The Ferry icon: a brass porthole looking out at a ferry in the waves" width="128" align="right">

**A file manager for iPhone, iPad and Android made for syncing.**

Ferry keeps folders on servers and cloud accounts the same as folders you choose on your device, in either direction, on a schedule or when a file changes. SMB shares, Google Drive, S3, WebDAV, iCloud Drive, git repositories and Cryptomator vaults are all just *locations*, and any location can sync with any other.

That is the design. The notice below says how much of it exists today.

> [!IMPORTANT]
> **Ferry is early, and unfinished.** The core, the `ferry` command-line tool and the iPhone and iPad app are built and pass their tests on a Mac and in the simulator, and test builds of the app are on TestFlight. Syncs run while the app is open; syncing in the background, git, web shares and the Android app are not built. Nothing has yet been proven on a physical phone or against a real service outside a test container. [ROADMAP.md §1](ROADMAP.md#1-where-things-stand) says exactly what exists, and the rest of it what arrives when.

> [!WARNING]
> **Ferry's Cryptomator implementation is unaudited.** It is written from the published vault format, not built on Cryptomator's own libraries. Keep a second copy of anything you cannot afford to lose.

> [!NOTE]
> **Ferry is distributed outside the app stores**: TestFlight on iOS, a signed APK on GitHub Releases on Android. There is no account, no paywall and no telemetry.

## Why another file manager

Five good apps were studied: Documents, FileBrowser, Owlfiles, Solid Explorer and FolderSync. None combines scheduled sync to a destination you choose, a stated rule for conflicts, hidden files one tap away, and an interface that stays out of the way. Ferry is that combination, built on six principles:

| | |
|---|---|
| **Sync is the product** | Browsing, viewing and editing exist to serve files that sync |
| **Show everything** | Dotfiles and hidden files are one toggle away, on every location |
| **Native on each platform** | SwiftUI on Apple devices, Jetpack Compose on Android. No cross-platform skin |
| **Simple first, deep on demand** | Three questions: from where, to where, how often. The rest has a default |
| **Light tools, good handoffs** | View common formats, edit text, hand anything heavier to the right app |
| **No paywall, no account, no telemetry** | Credentials live in the Keychain or Keystore, never in this repository |

And on three promises about your files, which the engine's tests assert after every run:

- **Nothing is lost.** Whatever a sync removes or overwrites goes to that sync's trash for 30 days. When a file changes in both folders, Ferry keeps both versions.
- **A first run never deletes.** Nor does a run against a folder that suddenly lists as empty; it stops and asks.
- **Waiting is not failing.** A sync that cannot run says what it is waiting for.

## Words Ferry uses

Ferry uses one plain word for each thing, everywhere: in the app, in Help, on the command line and in these documents. The pictures may have a theme (a small ferry crosses the status strip); the words never do. `make words-check` fails when a retired word comes back; the list is in [`scripts/words/retired.tsv`](scripts/words/retired.tsv).

| Word | What it means |
|---|---|
| **Location** | A folder Ferry can open: on this device, on a server, in a cloud account, or inside a vault. |
| **Connection** | The saved address and sign-in for one server or account. One connection can have several locations. |
| **Server**, **account** | What a connection reaches. A server is a NAS, a computer or a web address; an account is Google Drive or iCloud. |
| **Ferry on My iPhone**, **Ferry on My iPad** | Ferry's folder on the device, the one the Files app shows under On My iPhone › Ferry. Its folder in iCloud is **Ferry in iCloud Drive**. |
| **On My iPhone**, **iCloud Drive** | The whole of it, as in the Files app. **Use All of iCloud Drive** and **Use All of On My iPhone** add it as a location. |
| **A folder from Files** | A folder of another app or drive, chosen once in the system's folder picker. |
| **Hidden from Other Apps** | A folder kept inside Ferry that the Files app does not show. |
| **Sync** | Two or more folders that Ferry keeps the same. |
| **Folder** (of a sync) | What a sync joins, called by its own name ("NAS › Photos"). A sync has a **first folder** and one or more **other folders**; the order matters only for Mirror and Add Only, where files go from the first folder to the others. |
| **Run** | One time a sync compared its folders and copied what changed. **Sync Now** starts one; **Stop** ends it, and what was already copied stays. |
| **Changes** | What a run would copy, replace and delete. **Preview Changes** shows them without doing them. |
| **Needs approval** | A sync found something risky, changed nothing, and waits for you to **Review** the changes and **Approve**, or choose **Don't Run**. |
| **Safety check** | A rule that stops a run before it deletes or replaces too much. |
| **Waiting** | A sync that will run when something clears: the server answers, a vault is unlocked, Wi-Fi returns. Always shown with the reason. |
| **Overdue** | A scheduled run that has not happened yet. |
| **Off** | A sync that is switched off. **Turn On** and **Turn Off**. |
| **Problems** | Files a sync could not copy, each with its reason. |
| **Conflict** | A file that changed in both folders since the last run. You **Resolve** it by keeping one version or with **Keep Both**; the version set aside is a **conflict copy**. |
| **Don't Sync This** | Tells a sync to skip a file or folder; **Sync This Again** undoes it, and the list is **Not Synced**. **Filters** skip by name. |
| **Trash** | Where a sync puts files it deleted or replaced, for a number of days. **Put Back** returns one; **Empty Trash** and **Delete Permanently** do what they say. |
| **Delete** | Destroys a file. |
| **Remove** | Takes a location, connection, vault or sync out of Ferry. No file anywhere is touched. |
| **Vault** | A folder whose contents are encrypted with a password. Its **encrypted files** are what is stored; Cryptomator can open them too. **Lock** and **Unlock** close and open it. |
| **Damaged** | A file that cannot be read whole. |
| **Transfer** | One copy, move, upload or download in progress. |
| **Favorites**, **Recents** | Folders and files you bookmarked, and the ones you opened lately. |
| **Status icon** | The small symbol on a file: synced, waiting, in conflict, not on this device. |
| **Background sync** | A run made while Ferry is closed. |
| **App Lock** | Locks Ferry itself, with Face ID, the device **passcode** or a **PIN** of Ferry's own. |
| **Help** | The manual inside the app. |
| **Not available yet** | Something this build does not do. |

Things Ferry makes are **New** (New Sync, New Vault, New Folder) and confirmed with **Create** (a sync: **Start Syncing**); things that already exist are **Added** (Add Location, Add Existing Vault). **Edit** opens a form, and its lesser choices are under **Options**. Spelling is American.

The specification and the code have a few working words of their own that the app never shows: *hub* and *target* (a sync's first folder and its others), *plan* (the changes a run would make), *guard* (a safety check), *store* and *backend* (the code that talks to one kind of location), *wake* (iOS giving Ferry time in the background). On the command line the names of commands and flags keep these words (`--keep hub|target|both`, `sync exclude`, `--unattended`) because scripts depend on them; their help text and output use the words above.

<!-- words-check: off -->
## How it is built

One Rust core does the work; each platform gets a thin native app.

```mermaid
flowchart TB
    ios["iPhone and iPad app<br/><i>SwiftUI</i>"] --> ffi
    android["Android app<br/><i>Jetpack Compose</i>"] --> ffi
    cli["ferry<br/><i>command-line tool</i>"] --> ffi
    ffi["Generated bindings (UniFFI)"] --> core
    subgraph core[Shared core, in Rust]
        direction LR
        engine[Sync engine] ~~~ vault[Vault layer] ~~~ git[Git] ~~~ serve[Built-in server] ~~~ db[(SQLite)]
    end
    core --> stores["One storage interface: device · SMB · S3 · Google Drive · WebDAV · iCloud Drive"]
```

| Read | To learn |
|---|---|
| [SPEC.md](SPEC.md) | What Ferry does, and the exact rule for each case |
| [ARCHITECTURE.md](ARCHITECTURE.md) | How it is built and why |
| [ROADMAP.md](ROADMAP.md) | The six phases to 1.0, what is still unknown, and what is parked |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to work in this repository |
| [docs/](docs/README.md) | Setup guides, design, and the handoff notes for each area |

<!-- words-check: on -->
## Getting Ferry

There is no finished release yet. What exists are builds for testing.

| Platform | How | From | Today |
|---|---|---|---|
| iPhone and iPad (iOS 27 or later) | TestFlight | Version 0.2.0 | Test builds are on TestFlight for internal testers, who are members of the developer team. There is no public link |
| Android 12 or later | A signed APK on [GitHub Releases](https://github.com/nealhardesty/ferry/releases) | Version 0.6.0 | A first test build, `apk-v0.6.0`. It syncs only while it is open, and has been run in an emulator only, not on a real phone |
| Mac (macOS 13 or later), Linux, and Windows through WSL2 | The [`ferry` command](docs/guides/command-line.md): syncs by itself, with a screen in the terminal to set it up | No release yet | The downloads are not available yet. Until they are, build it from source: `make cli-install` |

The Android APK is signed with one release key. This is its certificate's SHA-256 fingerprint, so anyone can check a download:

```sh
$ apksigner verify --print-certs ferry-<version>.apk
Signer #1 certificate SHA-256 digest: 2d689eaf7160350af9f066818f7e9df5e88b93fb7c80b2a70e68c1b8712f225a
```

<!-- words-check: off -->
## Building

Every task in this repository is a make target. `make` alone lists them all.

```sh
git clone https://github.com/nealhardesty/ferry && cd ferry
make doctor     # what this machine has and what it is missing
make setup      # installs what can be installed without asking
make check      # lint, then test: exactly what CI runs
make build      # the core, the command-line tool, and the apps that exist
make ios-run    # on a Mac with Xcode 27: the app in a simulator
```

You need [rustup](https://rustup.rs) to begin; `make setup` does the rest it can: the pinned Rust toolchain, the iOS and Android targets, the cargo tools and the linters. It never uses `sudo` and never installs Xcode, a JDK, the Android SDK or Docker; `make doctor` tells you which of those a later phase will want.

```console
$ make version
0.2.0 (178) a1b2c3d

$ make cli-build && core/target/debug/ferry help
ferry 0.2.0 (178) a1b2c3d
Sync-first file manager: the command-line build of the Ferry core.
...
```

`ferry help <command>` has each command's flags, and SPEC §24.6 the whole tool.

A target for something that does not exist yet says so, names its phase, and fails. Nothing pretends to pass.

### Useful targets

| Target | Does |
|---|---|
| `make help` | Lists every target |
| `make doctor` | Checks the toolchain |
| `make check` | `lint` then `test` |
| `make core-test` | The core's tests, including the crate-graph rules |
| `make cli-build` `make cli-test` | The `ferry` command-line tool; its tests, the built binary end to end |
| `make test-scenarios` | The long randomised sync run that asserts the engine's promises |
| `make core-deny` `make core-audit` | Dependency licences; known vulnerabilities |
| `make docs-lint` | Every link and section reference in these documents |
| `make stores-up` then `make test-stores` | Local S3, SMB and WebDAV servers in containers, and the backends' tests against them |
| `make ios-run` `make ios-test` | The app in a simulator; its unit and interface tests |
| `make ios-release-check` | The release build of the app, unsigned, checked for what TestFlight requires |
| `make ios-release` | Archives, exports and uploads a TestFlight build. Needs an App Store Connect API key, which is never in this repository |
| `make ios-status` | Lists the builds App Store Connect holds and how far Apple has processed each |
| `make hooks` | Checks commit messages before they are made |
| `make bump-minor` then `make release` | Cuts a release. CI builds, signs and publishes from the tag |

<!-- words-check: on -->
## Releases

A release is a tag. `make release` checks everything and pushes the tag; CI does the rest, so every release can be traced to a commit and nothing is ever published from a laptop. No release has been tagged yet. The builds on TestFlight so far are test builds of untagged commits. Ferry has one version number for the core, the tool and both apps, following semantic versioning as [SPEC.md §24](SPEC.md#24-versioning-and-the-public-surface) defines it for an app.

## License

[Apache-2.0](LICENSE). Nothing in the dependency list is GPL without a linking exception, and `make core-deny` keeps it that way.

Ferry is not affiliated with Cryptomator, Tailscale, Google, Apple or any of the apps it learned from.
