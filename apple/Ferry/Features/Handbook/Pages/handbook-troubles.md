# When something goes wrong

*Each kind of error, in plain words.*

Every error in Ferry says what happened, to which item, and what to do next. The technical code is under Details; quote it, with the version from About, when reporting a problem.

## The kinds

| Ferry says | What it means | What to do |
|---|---|---|
| The sign-in was not accepted | A password, key or token was refused or has expired | Open the connection and sign in again |
| The server is not answering | The address was not found, refused the connection, or took too long | Check the network. Ferry tries again by itself |
| That file or folder is no longer there | It was moved or deleted while Ferry was looking at an older list | Refresh the folder |
| Ferry is not allowed to do that here | The server or iOS refused access | Check the folder's permissions, or choose the folder again |
| The file changed while Ferry was working on it | Something else edited it at the same moment | Try again |
| This location cannot do that | This kind of location has no such ability, or the feature is not available yet | Use another location |
| The file is damaged | A check failed on what was read. In a vault, a file could not be decrypted | Try again. If it keeps happening, check the file where it came from |
| There is no room left, or the service asked Ferry to slow down | The server or the device is full, or the service is limiting requests | Free some space, or wait a while and try again |
| This is locked | A vault is locked, or the app is | Unlock it |
| That file is Ferry's own | It is the small file or the trash a sync keeps at the top of its folder. A sync keeps its record there, so it cannot be changed by hand | Nothing. Files a sync removed are in that sync's Trash |
| That folder belongs to a sync or a vault | It is a folder a sync or a vault uses, and cannot be renamed or removed by itself | Remove the sync or the vault that uses it, and it goes with it |
| This server vouches for itself | The server's certificate is signed by no authority. Normal at home, and also what an impostor looks like | Compare the fingerprint with the server's own, and trust it only if they match. See Connections and locations |

## Waiting is not failing

A server that cannot be reached and a vault that is locked are states, not faults. Ferry shows them as waiting and continues when it can.

A sync that says **Waiting for a vault to be unlocked without skipping** is waiting on purpose: that vault is unlocked skipping damaged files, which hides the files it cannot read, and a sync would take a hidden file for a deleted one. Choose **Unlock Without Skipping…** and the sync runs. The Vaults page explains.

## Common cases

- **A home server works at home and not away.** Add its Tailscale address as the away address, and check that Tailscale is on.
- **A certificate warning for a home server.** Compare the fingerprint Ferry shows with the server's own before accepting. If a certificate you accepted has changed and you did not change it, do not accept. If you renewed it yourself, edit the connection, choose **Remove Saved Certificate**, and test again.
- **A folder from Files stopped working.** iOS can take the permission back after a restart or an update. Ferry says **Needs to be chosen again**; choose the folder again.
- **A vault will not unlock.** "That password does not open this vault" means only that. Any other message is about the vault's encrypted files or the server they are on; see the Vaults page.
- **A folder in a vault will not list.** Ferry refuses to show a folder with a file it cannot read, because hiding the file would make it look deleted. Conflict copies left by another sync service are the usual cause; remove them with Cryptomator's own tools.
- **A file in a vault says Damaged.** It was cut short while another program was writing it. It cannot be opened. Rename it, delete it, or put a good copy in its place.
- **A file or folder is dimmed and says Not on this device.** A sync does not copy it to this device. Opening it opens the original. Sync This Again brings it back.

## Diagnostics

Settings, then Diagnostics, has a self-test that checks Ferry's folders, the Keychain and the engine, and a check of Ferry's database.

When something keeps going wrong, open **Diagnostic Report** there. It is one page of text: the version of Ferry, the model of the device, what the self-test and the database check said, and how many locations, connections, vaults and syncs there are, of which kind and in which state. You can read all of it before it goes anywhere, and then share it with whoever is helping. Run the self-test first, so its results are in it.

The report holds no names, paths, addresses, user names or file contents. Quote the code under an error's Details alongside it.

Diagnostics also has Ferry's **Log**: what Ferry did and when. Set to Normal it holds numbers only: which sync, which run, how many files, which error. Set to Detailed it also holds the names and paths of the files it worked on, so that one file's story can be followed. It never holds a password or a key. **Export Log…** writes it to a file you can share, and **Clear the Log…** removes it.
