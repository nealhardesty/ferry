# core/fixtures/

Test material that tests read and never write.

| Here | Made by | Used by |
|---|---|---|
| `vaults/official-cli-siv-gcm/` | The official Cryptomator command-line tool, with a **published test password** | `ferry-vault`'s `tests/official_fixtures.rs` (`make vault-test`, and so `make core-test`) |
| `vaults/official-cli-siv-ctrmac/` | The same tool, after the script re-signed the vault's settings for the older cipher. The fixture's own note says exactly what the tool did not write | The same tests |
| `vaults/make-official.sh` | By hand | `make vault-fixtures`, which makes both vaults again. It needs `CRYPTOMATOR_CLI`, the official tool's executable, which is never committed |

Nothing else is here. The folder trees the engine's tests use are generated in the tests themselves (`core/crates/ferry-engine/tests`), and the published test vectors for the vault's primitives are beside the vault crate's tests (`core/crates/ferry-vault/tests/data`), not here.

## What each vault holds

Both vaults hold the same 23 files and 16 folders, listed in each one's `MANIFEST.tsv`: kind, size in bytes, SHA-256 of the cleartext, and path, separated by tabs. The tests read every entry and compare it with its line (ARCHITECTURE §13.3).

| Case | In the vault as |
|---|---|
| An empty file, and one of one byte | `empty.txt`, `one-byte.bin` |
| One chunk less one byte, exactly one, one and a byte, exactly two, several | `chunk-minus-one.bin`, `exactly-one-chunk.bin`, `chunk-plus-one.bin`, `exactly-two-chunks.bin`, `several-chunks.bin` |
| A deep tree | `deep/a/b/…/j/leaf.txt`, ten folders down |
| An empty folder | `empty-folder` |
| Names too long for the format's short form, files and a folder | Under `long-names/`, beside one short name |
| Names in several scripts, and an emoji | Under `unicode/` |
| A hidden file, spaces, several dots | `.hidden`, `name with spaces.txt`, `many.dots.in.a.name.tar.gz` |

## Still to come

| Fixture | Needs |
|---|---|
| Vaults made by the official desktop, iOS and Android apps | A person with the apps (ARCHITECTURE §13.3; V-10 is the other direction, the apps opening what Ferry wrote) |

## Rules

- **Everything here is synthetic or made for the purpose.** Nothing from anyone's real data, ever (SPEC §25).
- A fixture vault's password is public on purpose and is recorded in its note: `ferry-test-password`. It guards sample data. `make secrets-check` skips this folder for that reason, so **nothing else may be put here to get past the check.**
- Each fixture has a note, its `README.md`, saying which tool and version made it and on which date, and anything about it that the official tool did not write.
- A fixture is made by the official tool and never by Ferry: a vault Ferry wrote proves nothing about reading Cryptomator's.
- Tests copy a fixture into memory before they touch it. Nothing writes into this folder but `make vault-fixtures`.
