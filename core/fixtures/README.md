# core/fixtures/

Test material that tests read and never write. **Empty until phase 1.**

| Will hold | Made by | Used by |
|---|---|---|
| `vaults/` | The official Cryptomator desktop, iOS and Android apps, with a **published test password** | `ferry-vault`'s tests: each fixture is read and compared with its known plain contents (ARCHITECTURE §13.3) |
| `trees/` | By hand, or generated | Sample folder trees for the engine's example-based tests |

## Rules

- **Everything here is synthetic or made for the purpose.** Nothing from anyone's real data, ever (SPEC §25).
- The vault fixtures cover both ciphers (AES-GCM and AES-CTR with HMAC), long names, deep trees, empty files, and files of exactly one chunk.
- A fixture vault's password is public on purpose and is recorded beside it. It guards sample data. `make secrets-check` skips this folder for that reason, so **nothing else may be put here to get past the check.**
- Each fixture has a short note saying which app and version made it, on which date.
