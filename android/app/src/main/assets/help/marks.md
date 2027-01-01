# What the status words mean

*What a file, a sync and a location can say, and what to do about it.*

## On a file

A file or folder in a sync says nothing when all is well. **Get Info** then says **Synced**. Otherwise a line under its name says one of these.

| It says | What it means |
|---|---|
| **Waiting to be sent** | It changed here and is not copied to the other folder yet |
| **Waiting to be fetched** | It changed in the other folder and is not copied here yet |
| **In conflict** | It changed in both folders, and Ferry needs your answer. See [Conflicts and trash](help:conflicts) |
| **Not on this device** | It is only in the other folder. Opening it opens the original |
| **Not synced** | You chose not to sync it, or the sync cannot copy it |
| **Damaged** | A file in a vault that was cut short. See [Vaults](help:vaults#files-that-cannot-be-read) |

In a git repository a file can also say **New, not committed yet** or **Changed since the last commit**.

## On a sync

| It says | What it means |
|---|---|
| **Not run yet** | It has no run so far. The first one deletes nothing |
| **Up to date** | The last run finished, and nothing has changed since |
| **Syncing** | It is running now |
| **Done, with problems** | It finished, with conflicts to resolve or files it could not copy |
| **Needs approval** | It stopped before it changed anything. **Review Changes** shows why |
| **Due** | Its time has come. It runs at the next chance |
| **Overdue** | A scheduled run is late. The line says why when Ferry knows |
| **Paused, continues later** | Android's time for it ran out. What was copied is kept |
| **Stopped** | You stopped it. The next run goes on from there |
| **Could not run** | It could not go on. The reason is on the sync's screen |
| **Off** | You switched it off |

### Waiting

Waiting is not a fault, and nothing was changed.

| It says | It runs when |
|---|---|
| **Waiting for a network** | The phone is online |
| **Waiting for Wi-Fi** | The phone is on Wi-Fi |
| **Waiting for one of its Wi-Fi networks** | The phone is on a network you named for this sync |
| **Waiting for power** | The phone is charging |
| **Waiting for Battery Saver to end** | Battery Saver is off |
| **Waiting for Tailscale** | Tailscale is connected |
| **Waiting for the server to answer** | The server can be reached |
| **Waiting for a vault to be unlocked** | You unlock it |
| **Waiting to try again** | The last try did not finish. Ferry tries again by itself, a little later each time |

A sync that waits for Wi-Fi, power, Tailscale or Battery Saver can be started by hand all the same: **Sync Now** needs only a network.

## On a location

- **Can’t reach it**: the server does not answer now. Ferry shows what was there last time.
- **Needs sign-in**: the sign-in was refused. Choose **Sign In…** in the location's menu. For Google Drive, open the **Google account** there.
- **Tailscale is off**: the server is reached through Tailscale. Connect it.
- **Locked**: a vault. Tap it to unlock it.
