# Handoff: scaffolding

Written 2026-12-22, at the end of phase 0. Covers the build, the workspace skeleton and the documents.

## What exists

- **Documents:** `README.md`, `SPEC.md`, `ARCHITECTURE.md`, `ROADMAP.md`, `CONTRIBUTING.md`, `AGENTS.md`, written from the design proposal. `make docs-lint` checks every link, anchor, section citation and `D-nn` / `V-nn` / `P-n` reference, in the documents and in code comments.
- **Build:** a thin `Makefile` that includes `mk/*.mk`. `make` lists every target. Targets for things that do not exist yet fail and name their phase (`scripts/pending.sh`).
- **Environment:** `make doctor` reports, `make setup` installs (never with `sudo`). Versions live in `scripts/toolchain.env` and `rust-toolchain.toml`.
- **Core:** nine crates under `core/crates/` with documentation and no behaviour. `core/tests/tests/architecture.rs` enforces the dependency table of ARCHITECTURE §4. `ferry --version` works.
- **Versioning and release:** `VERSION`, `scripts/version.sh`, `scripts/changelog.sh` (git-cliff), `scripts/release.sh`.
- **CI:** four workflows. A `plan` job runs `make ci-plan`, and platform jobs run only when their project exists.
- **Test stores:** `scripts/stores/compose.yml` (rclone for S3 and WebDAV, Samba for SMB).

## How to run it

```sh
make doctor && make setup
make check                      # lint + test
make core-deny core-audit       # licences, vulnerabilities
DRY_RUN=1 make release          # every release check, no tag
```

## What was run, and what was not

Run on macOS (Apple silicon, GNU Make 3.81, bash 3.2), 2026-12-22:

| Ran and passed | |
|---|---|
| `make setup`, `make doctor` | Yes |
| `make check` (version-check, core-lint, scripts-lint with shellcheck and actionlint, docs-lint, secrets-check, core-test) | Yes |
| `make core-deny`, `make core-audit`, `make core-doc` | Yes. They prove little yet: the lock file holds only Ferry's own ten crates |
| `make changelog`, `make version` | Yes |
| `docker compose config` on the stores file | Yes: the file parses |

| Not run | Why |
|---|---|
| `make stores-up` | Docker was not running. **The containers have never been started**; the Samba image's environment variables and the health checks are unproven |
| Anything on Linux | CI is the first Linux run. `setup.sh` and `doctor.sh` have Linux branches that were written, not executed |
| The release, nightly and TestFlight workflows | They pass `actionlint`. None has run. The signing steps name secrets that do not exist yet |
| `make bump-*`, `make release` for real | They commit and tag. Neither has been exercised; treat the first real release as a test |
| Every `ios-*`, `android-*`, `bindings-*` target | Pending by design |

## What is unfinished

Everything in ROADMAP §2 from phase 1 on. ROADMAP §9 lists the small loose ends: start Docker and prove the stores, create the `release` environment, check the name.

## What surprised me

All of it is in SPEC §27. The ones most likely to bite again:

- GNU Make splits `$(call …)` arguments on commas, including commas inside prose.
- Cargo 1.100 warns about a dependency that is declared and not used, so a stub crate must name its dependencies (`use ferry_store as _;`).
- `minio/minio` no longer resolves as a container image; the S3 test store is `rclone serve s3`.
- This machine has Xcode 26.5 and the app targets iOS 27.0.
- Crate versions in ARCHITECTURE §14 come from the design proposal. No third-party crate is in `Cargo.toml` yet, so none has been resolved by cargo. Check each when it is first added.
