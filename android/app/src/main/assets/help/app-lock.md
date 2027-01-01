# App Lock and privacy

*What App Lock protects, where secrets are kept, and what Ferry never sends.*

## App Lock

App Lock is off until you switch it on. It is in Settings, under **App Lock and Vaults**. [Open it](ferry:security)

With it on, Ferry asks for your fingerprint or face, or for the phone's screen lock.

- **Lock After** is how long you can be away before it asks: at once, or after 1, 5 or 15 minutes.
- When it applies, every vault locks, and Ferry's picture in the list of recent apps is blank.
- Syncs still run.

It hides what is on the screen. It does not encrypt your files a second time.

### A PIN of Ferry's own

**Use a PIN…** takes the place of the phone's screen lock, so that someone who can unlock the phone still cannot open Ferry. It has six to twelve digits. Your fingerprint or face stays the quick way in.

- After five wrong tries Ferry makes you wait a minute, and twice as long after each further one, up to an hour.
- Only the PIN changes the lock or switches it off.
- After a fingerprint or face is added to this phone, Ferry asks for the PIN once before it trusts them again.

> **Caution:** There is no reset. If you forget the PIN, the only way back in is to uninstall Ferry and install it again. That removes your syncs, your sign-ins and the folders that are hidden from other apps. Other folders on the phone and everything on your servers stay.

## Where secrets are kept

| Secret | Where it is | When it can be used |
|---|---|---|
| Passwords, keys and tokens of your servers | Encrypted in Ferry's own storage, with a key that Android does not let out of this phone | After the phone was unlocked once since it started, so that a sync can sign in at night |
| A vault's password, if you keep it | The same | With your fingerprint or face, and for syncs if you allow it |
| A vault's keys | In memory only | While the vault is open |
| Ferry's PIN | Not at all. Ferry keeps only what it needs to check it | |

They are not in Android's backup, and do not go to another phone.

## What Ferry protects against

- A lost phone: the phone's own encryption, App Lock, and vaults that lock.
- Someone on the same network: connections are encrypted where the server offers it, and Ferry warns you about an address that is not.
- A harmful file: Ferry never runs one. A web page from a file runs no scripts until you allow it.

It does not protect against a phone that is itself broken into, or against the owner of a server changing files that are not in a vault.

## Privacy

- No analytics, no crash reports, no advertising, no account.
- Ferry contacts only the servers and accounts you set up.
- For a sync with named Wi-Fi networks, Android wants Ferry to have your location. Ferry uses it only to read the network's name. It never records or sends where you are.
- A notification never has a file's name in it.
