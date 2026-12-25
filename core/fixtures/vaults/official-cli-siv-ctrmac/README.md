# official-cli-siv-ctrmac

| | |
|---|---|
| Made by | The official Cryptomator command-line tool, `cryptomator-cli` 0.7.1 (github.com/cryptomator/cli), macOS arm64 |
| Date | 2026-12-22 |
| Cipher choice | `SIV_CTRMAC` |
| Password | `ferry-test-password` (public on purpose; it guards sample data) |
| Recipe | `make vault-fixtures`, which runs `core/fixtures/vaults/make-official.sh` |

**One thing here was not written by the official tool.** `cryptomator-cli create`
always makes an AES-GCM vault and has no option for AES-CTR with HMAC. The
script therefore replaced `vault.cryptomator` with a token naming `SIV_CTRMAC`,
signed with this vault's own keys by OpenSSL (not by Ferry), and removed the
root's `dirid.c9r` backup that `create` had written with AES-GCM. The official
tool then opened the vault and wrote **every file, folder and name under `d/`**
with the older cipher. `masterkey.cryptomator` is as the official tool made it.

`MANIFEST.tsv` lists what the vault holds: kind, size in bytes, SHA-256 of the
cleartext, and path, separated by tabs. Each file was uploaded through the
official tool's own WebDAV server and read back through it before this was
written. File content is sample data from the script; nothing here is from
anyone's real files (SPEC §25).
