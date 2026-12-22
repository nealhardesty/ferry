# Ferry

<img src="docs/design/icon.svg" alt="The Ferry icon: a brass porthole looking out at a ferry in the waves" width="128" align="right">

**A file manager for iPhone, iPad and Android whose main job is sync.**

Ferry keeps folders on remote stores mirrored to folders you choose on your device, in either direction, on a schedule or on change. SMB shares, Google Drive, S3, WebDAV, iCloud Drive, git repositories and Cryptomator vaults are all just *locations*, and any location can sync with any other.

> [!IMPORTANT]
> **Nothing here is usable yet.** This repository holds the specification, the build and the scaffolding. No feature of Ferry exists. [ROADMAP.md](ROADMAP.md) says what arrives when.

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
| [docs/](docs/README.md) | Setup guides |

## Getting Ferry

Not yet. When there is something to install:

| Platform | How | From |
|---|---|---|
| iPhone and iPad (iOS 27 or later) | TestFlight | Version 0.2.0 |
| Android 12 or later | A signed APK on [GitHub Releases](https://github.com/nealhardesty/ferry/releases) | Version 0.4.0 |
| Mac and Linux | The `ferry` command-line tool, built from source | Version 0.1.0 |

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
```

You need [rustup](https://rustup.rs) to begin; `make setup` does the rest it can: the pinned Rust toolchain, the iOS and Android targets, the cargo tools and the linters. It never uses `sudo` and never installs Xcode, a JDK, the Android SDK or Docker; `make doctor` tells you which of those a later phase will want.

```console
$ make version
0.1.0-alpha.0 (4) a1b2c3d

$ core/target/debug/ferry --help
ferry 0.1.0-alpha.0 (4) a1b2c3d
Sync-first file manager: the command-line build of the Ferry core.
...
```

A target for something that does not exist yet says so, names its phase, and fails. Nothing pretends to pass:

```console
$ make ios-build
ferry: 'make ios-build' is not built yet.
       It will run the iOS app (apple/Ferry.xcodeproj).
       Arrives in phase 2. See ROADMAP.md.
```

### Useful targets

| Target | Does |
|---|---|
| `make help` | Lists every target |
| `make doctor` | Checks the toolchain |
| `make check` | `lint` then `test` |
| `make core-test` | The core's tests, including the crate-graph rules |
| `make core-deny` `make core-audit` | Dependency licences; known vulnerabilities |
| `make docs-lint` | Every link and section reference in these documents |
| `make stores-up` | Local S3, SMB and WebDAV servers in containers, for integration tests |
| `make hooks` | Checks commit messages before they are made |
| `make bump-minor` then `make release` | Cuts a release. CI builds, signs and publishes from the tag |

## Releases

A release is a tag. `make release` checks everything and pushes the tag; CI does the rest, so every release can be traced to a commit and nothing is ever published from a laptop. Ferry has one version number for the core, the tool and both apps, following semantic versioning as [SPEC.md §24](SPEC.md#24-versioning-and-the-public-surface) defines it for an app.

## Licence

[Apache-2.0](LICENSE). Nothing in the dependency list is GPL without a linking exception, and `make core-deny` keeps it that way.

Ferry is not affiliated with Cryptomator, Tailscale, Google, Apple or any of the apps it learned from.
