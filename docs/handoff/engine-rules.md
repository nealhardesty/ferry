# Handoff: engine-rules

Written 2026-12-23. Two rules the owner decided, left open in `engine-fix.md` ("For the owner to
decide", 1 and 3). Both are in `core/`; nothing in `apple/` was touched. The rules are in SPEC §6.5,
§6.18, §6.20 (22 and 24) and §10.4.

## 1. A name collision: the name already there keeps its place

**Before.** Of two names a store cannot tell apart (`Docs`, `docs`), the first in sort order was
synced, whatever the store already held. A `Docs` arriving later displaced a `docs` carried for
months, and with several targets which one a target ended with depended on the order its pair met
the hub (scenario seed 2689).

**Now** (`plan/mod.rs`: `build_side`, `incumbent`, `read_side`). The name already there is synced
and the other is the collision reported. "Already there" is asked in this order, and evidence that
fits both names or neither is no evidence:

1. the other side's listing holds that name, letter for letter, else the same but for Unicode form;
2. the snapshot's row was written for one of them: the same stable ID, or a file unchanged since;
3. for a folder, it holds a file the snapshot shows was synced;
4. otherwise neither is there, and the first in sort order is synced, as before.

It is the same for a file and a folder, on whichever side the two names are, and for
`unicode_collision` as for `case_collision`. The issue codes have not changed; **which path carries
the issue has**: it can now be the name that sorts first.

A listing with no collision is read once, as before. With one, the side is read again with the
losing names set down, so a collision inside a folder that lost is not reported.

**Not changed:** a store that lists no folder entries (two files under `Docs/` and `docs/` with no
entry for either folder) still merges the two into one folder without a collision; only its files
collide. A collision between a real entry and such an implied folder keeps the old rule.

### What still depends on the order, and the proof

Two colliding names that are **both new** to a target. Met together, the first in sort order is
synced; but a run killed after one reached the hub has that target's pair meet it alone on the
restart and take it, and then it is the name already there. No rule that looks at what is there can
join those two ends. `spec_6_20_of_two_new_colliding_names_the_one_a_target_gets_depends_on_the_order`
(`tests/engine.rs`) plays both and shows each is settled and loses nothing.

`check_p4` (`tests/scenarios.rs`) now compares what lies below a collision. It leaves out one thing,
`given_differently`: a key at which both histories report a collision and not of the same names.
**In 22,000 seeds that never happened** (0 of 49,462 P4 checks), so the exception is proven by the
hand-played test and not by a generated history: the generator has one folder name that can collide.

## 2. No sync through a vault unlocked with "skip unreadable entries"

A listing that skips what does not decrypt cannot tell a skipped file from a deleted one.

| Where | What |
|---|---|
| `ferry-store` | `Abilities.partial_listings` (a field, not an `Ability`: `Abilities::all()` leaves it off). `with_partial_listings`. `intersect` keeps it if either has it. Every layer passes it on because every layer passes abilities on |
| `ferry-vault` | `VaultStore::skips_unreadable()`; `abilities()` and `probe()` set the field for a handle unlocked with `Undecryptable::Skip` |
| `ferry-engine` | `SKIPPING_UNREADABLE = "locked.skipping_unreadable"`. A run opens the hub and each target and asks; a pair with such a side ends `Waiting` with detail `locked.skipping_unreadable:hub` or `…:target`, before anything is read, cleared or planned. As the hub it holds every target. `preview` returns the same string as the pair's error and plans nothing |
| `ferry-ffi` | `VaultStatus.skipping_unreadable` (default `false`). `error_words` knows `skipping_unreadable`, and now takes a waiting detail with its side (`locked:target`). `unlock_vault(…, skip_unreadable: false)` on a vault unlocked to skip **replaces the handle**, locked in between or not; before, it unlocked the same skipping handle again and nothing short of restarting ended it |
| `ferry-cli` | `sync run` and `sync plan` print the detail and its words; exit 22 as for any wait. `vault show` says "unlocked, skipping unreadable entries: no sync runs through it" |

**Why `locked.…` and not a new code.** The app starts waiting syncs again on `vaultUnlocked` only
where the waiting code is `locked` (`SyncsSession.resumeWaiting`), and reads the code as the leading
letters of the detail. With a kind and a finer reason the app as it is shows "Waiting for a vault to
be unlocked" and resumes the sync when the vault is unlocked the ordinary way, without a change.

### For the app

- `VaultStatus.skippingUnreadable`: show it on the vault, and say that syncs wait while it is on.
- A run, pair or preview with `locked.skipping_unreadable` in `detail` / `waiting`: better words than
  the locked ones. `errorWords(code:)` gives a sentence for the whole detail string.
- Unlocking normally after that is all it takes; the core emits `vaultUnlocked` as for any unlock.
- If the vault really holds an unreadable entry, the run after a normal unlock **fails** with
  `corrupt:hub` or `corrupt:target`. That is the old behaviour and the truth.
- Whoever was reading the vault through the handle that was replaced gets `Locked` once and
  carries on at the next call, as when skipping was switched on.

## How to run it

```sh
cargo test --manifest-path core/Cargo.toml -p ferry-engine --test plan_tables spec_6_5
cargo test --manifest-path core/Cargo.toml -p ferry-engine --test engine -- spec_6_20 spec_10_4
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib -- skip_unreadable codes::
cargo test --manifest-path core/Cargo.toml -p ferry-vault --lib partial
make test-scenarios ONLY=2689
make test-scenarios SEED=1 COUNT=5000
```

## What was run

| Check | Result |
|---|---|
| `make core-lint`, `cli-lint`, `docs-lint`, `secrets-check` | Pass |
| `make core-test` | Pass, once. Ignored as before: the benchmarks, the Google test, the official-tool tests, the store tests `make test-stores` runs |
| Scenarios, 22,000 seeds from seven starts (1 ×5,000; 2000 ×2,000; 20000 ×3,000; 55000 ×2,000; 31337000 ×3,000; 987654321 ×4,000; 4000000000123 ×3,000), with the reference model beside each | No failure. 49,462 P4 checks, none leaving anything out below a collision. Run on the collision rule before the vault rule was written |
| The same again on the committed tree: `SEED=1 COUNT=5000`, `SEED=2000 COUNT=2000`, `ONLY=2689` | No failure, the same numbers |
| `cargo build -p ferry-ffi --target aarch64-apple-ios` | Builds |
| `make bindings-swift`, without a private build directory | Generates; `skippingUnreadable` arrives in `VaultStatus` with the default `false` |

Not run: `make core-bench` (a listing without a collision is read once, as before, but nothing was
measured), `make test-stores`, `make core-deny` (no dependency changed), `make vault-official`.

## Not done

- **The CLI cannot reach the refusal end to end.** Each command is its own process and `sync run`
  unlocks its vaults the ordinary way, so no CLI test drives a skipping vault into a run. The words
  it prints are tested (`a_waiting_run_says_what_for_in_code_and_in_words`); the refusal is tested
  through `ferry-ffi` with a real vault and a damaged name.
- **Other engine calls are not refused**: `exclude` with removal, `resolve_conflict`, emptying
  trash, the merged listing. None reads a listing as "what is missing was deleted".
- SPEC §16.3 (the Waiting row) and §24.6 (exit codes) do not name the new reason; they were not
  mine to edit. ARCHITECTURE §6.3's abilities table does not list `partial_listings`.
- Android: nothing reads `skipping_unreadable` there either.

## What surprised me

- Unlocking normally did not end the skipping. `unlock_vault` reused whatever handle the vault had,
  so the comment "a sync never asks" was true and beside the point: the sync got the handle the
  browser had asked for.
- The tightened P4 check passes with nothing left out. The order-dependence the old check excused
  203 times in 21,000 seeds was all of the kind the new rule removes.
