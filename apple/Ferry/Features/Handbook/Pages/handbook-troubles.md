# When something goes wrong

*Each kind of error, in plain words.*

Every error in Ferry says what happened, to which item, and what to do next. The technical code is under Details; quote it, with the version from About, when reporting a problem.

## The kinds

| Ferry says | What it means | What to do |
|---|---|---|
| The sign-in was not accepted | A password, key or token was refused or has expired | Open the connection and sign in again |
| The server is not answering | The address was not found, refused the connection, or took too long | Check the network. Ferry tries again by itself |
| That file or folder is no longer there | It was moved or deleted while Ferry was looking at an older list | Refresh the folder |
| Ferry is not allowed to do that here | The store or iOS refused access | Check the folder's permissions, or pick the folder again |
| The file changed while Ferry was working on it | Something else edited it at the same moment | Try again |
| This location cannot do that | The store has no such ability, or this build does not include the feature | Use another location |
| The data did not arrive intact | A check failed on what was read. In a vault, an entry could not be decrypted | Try again. If it persists, look at the file at its source |
| There is no room left | The store is full, or the service asked Ferry to slow down | Free some space, or wait |
| This is locked | A vault is locked, or the app is | Unlock it |

## Waiting is not failing

A server that cannot be reached and a vault that is locked are states, not faults. Ferry shows them as waiting and carries on when it can.

## Common cases

- **A home server works at home and not away.** Add its Tailscale address as the away address, and check that Tailscale is on.
- **A certificate warning for a home server.** Compare the fingerprint Ferry shows with the server's own before accepting. If a certificate you accepted has changed and you did not change it, do not accept.
- **A picked folder stopped working.** iOS can forget the permission after a restart or an update. Pick the folder again.
- **A vault will not unlock.** "The password is not right" means only that. Any other message is about the vault's files or the storage under them; see the Vaults page.
- **A vault lists as damaged.** Ferry refuses to show a folder with an entry it cannot read, because hiding the entry would make it look deleted. Conflict copies left by another sync service are the usual cause; remove them with Cryptomator's own tools.

## Diagnostics

Settings, then Diagnostics, has a self-test that checks Ferry's own folders, the Keychain and the engine, and a check of Ferry's database. Run them before reporting a problem, and include what they say.
