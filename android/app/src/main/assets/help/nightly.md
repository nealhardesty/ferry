# A nightly sync

*How to set one up, and what makes it dependable.*

Android lets Ferry sync while it is closed. Two things make it dependable: a time, and leave to run while the phone sleeps.

## Setting it up

1. Open the sync, and under **When** choose **On a schedule**.
2. Choose **Every day at a time…** and a time in the night.
3. The first time, Ferry asks for two things: notifications, so that it can tell you when a sync needs you, and running in the background. Allow both.

That is all. The line under the schedule says when it runs next.

If you chose **Not Now** then, allow it later: **Run while the phone sleeps**, in Settings.

## What can hold it up

- *Wi-Fi.* By itself, a sync starts only on Wi-Fi unless you change that in **How It Syncs**.
- *Power.* With **While charging** switched on there, it waits for the charger. That is a good choice for large folders.
- *Sleep.* A phone that lies still for hours sleeps deeply, and Android lets apps work only now and then. The sync still runs, but it can be late.
- *A locked vault.* The sync waits until the vault is open. [Vaults](help:vaults#syncing-a-vault) says how it can open by itself.
- *Tailscale.* If the server is reached through it, it has to stay connected at night.

## Each morning

The sync's line in Syncs should say **Up to date**, with the time. Its **History** has every run: when it was, what started it, and what it did.

A sync that is late says **Overdue**, and says why when Ferry knows. **Sync Now** runs it at once.

[Syncing while Ferry is closed](help:background) has the rest.
