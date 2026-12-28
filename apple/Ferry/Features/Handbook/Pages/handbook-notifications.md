# Notifications

*What Ferry tells you, and what it never does.*

Ferry notifies only when a sync that runs by itself needs you. A run you started yourself never notifies: its result is on the screen in front of you.

## What it tells you

| Notification | Button | To start with |
|---|---|---|
| A scheduled sync is overdue | Sync Now | On |
| A sync needs approval | Review | On |
| A sync found conflicts | Review | On |
| A sync failed | Open | On |
| An account's sign-in expired | Open | Always on |
| A sync is waiting for a locked vault | Unlock | On, once a day at most |
| A background sync finished | | Off |

Each can be switched off in Settings › Notifications. Switching one off changes only the notification: the sync's row still says what happened.

## The buttons

- **Sync Now** runs the sync without opening Ferry.
- **Review** opens the changes that need your approval, or the conflicts.
- **Unlock** opens Ferry to unlock the vault. Face ID is asked inside Ferry, never from the notification.

## When Ferry asks permission

Not at first launch. When you give a sync a schedule, the form shows **Tell Me When a Run Is Late or Needs Me…**, because that is when there is something to tell. Tap it and iOS asks for the permission. If you said no, the sync form and Settings › Notifications both say so and lead to the system's Settings.

## What a notification never holds

No file name, from a vault or from anywhere else. It names the sync and says what happened.

## The number on the icon

It counts the syncs that need approval and the conflicts not yet resolved. It is zero when nothing needs you.

## Overdue, even when Ferry got no time

An overdue notification is set in advance, for the moment a scheduled run would become overdue, and withdrawn when the run happens. So it arrives even on a night when iOS gave Ferry no time at all, which is exactly when it matters.
