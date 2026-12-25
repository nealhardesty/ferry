# official-cli-siv-gcm

| | |
|---|---|
| Made by | The official Cryptomator command-line tool, `cryptomator-cli` 0.7.1 (github.com/cryptomator/cli), macOS arm64 |
| Date | 2026-12-22 |
| Cipher choice | `SIV_GCM` |
| Password | `ferry-test-password` (public on purpose; it guards sample data) |
| Recipe | `make vault-fixtures`, which runs `core/fixtures/vaults/make-official.sh` |

`MANIFEST.tsv` lists what the vault holds: kind, size in bytes, SHA-256 of the
cleartext, and path, separated by tabs. Each file was uploaded through the
official tool's own WebDAV server and read back through it before this was
written. File content is sample data from the script; nothing here is from
anyone's real files (SPEC §25).
