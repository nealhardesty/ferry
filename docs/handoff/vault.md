# Handoff: vault

`core/crates/ferry-vault` reads, writes and creates Cryptomator vaults of
format 8, written from the published specification (SPEC §10). Fixtures are
in `core/fixtures/vaults/`.

## What exists

**The format layer, `ferry_vault::format`.** Pure: no I/O, no clock, no
async. Bytes in, bytes out.

- `VaultCryptor::{unlock, create, from_keys}`: one unlocked vault. Names
  (`encrypt_name`, `decrypt_name`, `decrypt_full_name`, `dir_path`),
  contents (`new_file`, `open_file`, `encrypt_content`, `decrypt_content`,
  `encrypt_dir_id_backup`).
- `VaultConfig` (`peek`, `verify`, `sign`, `sign_with`), `CipherCombo`
  (`SivGcm`, `SivCtrMac`, and all the size maths: `header_len`,
  `cleartext_size`, `ciphertext_size`, `span`), `unlock_masterkey`,
  `seal_masterkey`, `ScryptParams`, `MasterKeys`.
- `DirId`, `StoredName::classify`, `EncryptedName`, `shorten_name`.
- Streaming `Encryptor` and `Decryptor`; `FileCryptor` for one chunk at a
  time; `ChunkSpan` for ranged reads.
- `FormatError` with `WrongPassword`, `Corrupt`, `Unsupported`,
  `InvalidName`, `Random`.

**The store layer, `ferry_vault::VaultStore`.** Implements
`ferry_store::Store` over any `Arc<dyn Store>`.

- `VaultStore::detect(&dyn Store) -> VaultKind` (`Cryptomator`, `Legacy`,
  `Uvf`, `NotAVault`), without a password.
- `VaultStore::unlock(inner, password, VaultOptions)`,
  `VaultStore::create(inner, password, CreateOptions, VaultOptions)`.
- `lock()`, `is_locked()`, `unlock_again(password)`, `idle_for()`,
  `config()`, `inner()`, `read_link(path)`, `create_link(path, target)`.
- `VaultOptions { undecryptable: Undecryptable::{Fail, Skip} }`.
- Every `Store` method. `copy` and `changes` answer `MissingAbility`.

Keys are in `KeyBytes`, wiped on drop, with a redacted `Debug`. scrypt runs
on Tokio's blocking pool, so `unlock` and `create` must be called inside the
runtime.

## How to run it

| Command | What it does |
|---|---|
| `make vault-test` | Every test, the official fixtures included. About 30 seconds, most of it scrypt at real cost |
| `make vault-official CRYPTOMATOR_CLI=…` | The official tool opens, reads and changes vaults Ferry made. Needs the tool (below) |
| `make vault-fixtures CRYPTOMATOR_CLI=…` | Makes the fixtures again. Refuses while the fixture folders exist |

The official tool is `cryptomator-cli` from github.com/cryptomator/cli
(0.7.1 was used). It is never committed. Download a release, compare its
SHA-256 with the one the release publishes, verify the `.asc` signature
against Cryptomator's release key (fingerprint
`58117AFA1F85B3EEC154677D615D449FE6E6A235`), and point `CRYPTOMATOR_CLI` at
`cryptomator-cli.app/Contents/MacOS/cryptomator-cli`.

## What the evidence is

| Evidence | State |
|---|---|
| Published vectors (RFC 3394, 7914, 5297, 7515, 4231; NIST SP 800-38A; 147 Wycheproof AES-SIV) | Pass |
| Fixtures by the official command-line tool, both ciphers | Read in full; sizes and hashes match |
| Official tool reads and changes Ferry-written vaults, both ciphers | Pass, when run with the tool; ignored otherwise |
| Store conformance suite over the vault | Pass (48 checks, 3 not applicable) |
| Model test: random runs of changes, vault against a plain store | Pass (96 cases by default; 2000 run once) |
| Every multi-step change interrupted at each inner call | Pass: the entry is whole or invisible |
| A second implementation by someone else (oxcrypt) | **Not done** (below) |
| Fixtures by the desktop, iOS and Android apps | **Not done**; needs a person |
| V-10: the GUI apps open and modify a Ferry-written vault | **Open**; needs a person |

## Unfinished, and decisions for the supervisor

- **oxcrypt.** It is not on crates.io, only a git repository, and
  `deny.toml` has `unknown-git = "deny"`. A harness outside the workspace
  would have got round that rule, and was refused for that reason, rightly.
  Using oxcrypt means either allowing that one git source in `deny.toml`
  with the reason beside it, or dropping the plan. The official tool is the
  stronger check and is in place. ARCHITECTURE §14's table still lists
  `oxcrypt` as a part; that row is not mine to edit.
- **ARCHITECTURE §6.3** still says a vault changes two abilities. It
  changes more: no content hash, no copy, no change feed; always empty
  folders and case-sensitive names; names up to 255 bytes. SPEC §10.4 has
  the true sentence. §6.3 is not mine to edit.
- **The SIV_CTRMAC fixture's settings file was signed by OpenSSL, not by
  the official tool**, because the tool cannot create that kind of vault.
  Everything under `d/` in it is the official tool's. Its README says so.
- **`mk/vault.mk` is new**, with `vault-test`, `vault-official`,
  `vault-fixtures`. `make check` does not call them; `core-test` already
  runs the crate's tests.
- **Folder IDs are remembered for 15 seconds.** For that long a path can
  lead to a folder another device has since replaced. A miss through a
  remembered ID is always looked up again, so this never reports "gone" or
  "empty" wrongly; it can show a replaced folder's old contents for up to
  15 seconds, and a write into a folder deleted elsewhere in that window
  lands where nothing lists it. The engine verifying after upload (SPEC §7)
  is what catches the second.
- **A file under a folder whose pointer is damaged is `NotFound`**, not
  `Corrupt`; only listing that folder says `Corrupt`. Telling the two apart
  on every miss would cost a request per miss.
- **Changing a password, recovery keys, Hub and UVF** are not built
  (SPEC §10.8). `seal_masterkey` is what a password change would call.
- **Nothing here is wired to `ferry-ffi` or the CLI.**
- **Not measured:** throughput. Nothing was benchmarked.

## What surprised me

All in SPEC §27 with today's date: an empty file is a bare header; shortened
names keep their Base64 padding (32 characters, not 31); the official tool
makes only AES-GCM vaults but reads and writes the older cipher; its WebDAV
fallback mounter needs no mount; oxcrypt is not a crate and puts the master
key somewhere of its own.
