# Ferry

<img src="docs/design/icon.svg" alt="The Ferry icon: a brass porthole looking out at a ferry in the waves" width="128" align="right">

**A file manager for iPhone, iPad and Android whose main job is sync.**

Ferry keeps folders on remote stores mirrored to folders you choose on your device, in either direction, on a schedule or on change. SMB shares, Google Drive, S3, WebDAV, iCloud Drive, git repositories and Cryptomator vaults are all just *locations*, and any location can sync with any other.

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

- **Nothing is lost.** Whatever a sync removes or overwrites goes to that sync's trash for 30 days. When both sides change a file, Ferry keeps both.
- **A first run never deletes.** Nor does a run against a folder that suddenly lists as empty; it stops and asks.
- **Waiting is not failing.** A sync that cannot run says what it is waiting for.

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

## Getting Ferry

No version has been released yet: nothing is tagged, and there is nothing to download.

| Platform | How | From | Today |
|---|---|---|---|
| iPhone and iPad (iOS 27 or later) | TestFlight | Version 0.2.0 | Test builds are on TestFlight for internal testers, who are members of the developer team. There is no public link |
| Android 12 or later | A signed APK on [GitHub Releases](https://github.com/nealhardesty/ferry/releases) | Version 0.4.0 | Not built |
| Mac and Linux | The `ferry` command-line tool, built from source | Version 0.1.0 | `make cli-build`, then `core/target/debug/ferry help`. `make cli-install` installs it |

The Android APK is signed with one release key. Its certificate's SHA-256 fingerprint will be published here when the key exists, so anyone can check a download:

```sh
apksigner verify --print-certs ferry-<version>.apk
gh attestation verify ferry-<version>.apk -R nealhardesty/ferry
```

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

A target for something that does not exist yet says so, names its phase, and fails. Nothing pretends to pass:

```console
$ make android-build
ferry: 'make android-build' is not built yet.
       It will run the Android app (android/settings.gradle.kts).
       Arrives in phase 4. See ROADMAP.md.
```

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

## Releases

A release is a tag. `make release` checks everything and pushes the tag; CI does the rest, so every release can be traced to a commit and nothing is ever published from a laptop. No release has been tagged yet. The builds on TestFlight so far are test builds of untagged commits. Ferry has one version number for the core, the tool and both apps, following semantic versioning as [SPEC.md §24](SPEC.md#24-versioning-and-the-public-surface) defines it for an app.

## Licence

[Apache-2.0](LICENSE). Nothing in the dependency list is GPL without a linking exception, and `make core-deny` keeps it that way.

Ferry is not affiliated with Cryptomator, Tailscale, Google, Apple or any of the apps it learned from.
