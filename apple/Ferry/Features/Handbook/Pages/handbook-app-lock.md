# App lock and privacy

*What the lock guards, where secrets live, and what Ferry never sends.*

## App lock

The app lock is off until you switch it on in Settings. With it on, Ferry asks for Face ID or Touch ID, with the device passcode as the fallback.

- It applies after a time away that you choose: immediately, or after 1, 5 or 15 minutes.
- When it applies, every vault locks, and Ferry's picture in the app switcher is blanked.
- It guards the interface. It is not a second layer of encryption: the phone's own file encryption does that work, and vaults do it for what is inside them.

### A PIN of Ferry's own

In Settings, Security, **Use a PIN for Ferry** replaces the passcode fallback with a PIN of 6 to 12 digits, so that someone who knows the phone's passcode still cannot open Ferry. Face ID or Touch ID still open it when they recognise you.

- After five wrong tries Ferry waits a minute, and the wait doubles with each further try, up to an hour. Closing Ferry or restarting the phone does not shorten the wait.
- Only the PIN changes the lock: switching it off, choosing a new PIN, or going back to the device passcode all ask for the PIN first. Face ID alone does not.
- If the faces or fingerprints enrolled on the phone change, Ferry asks for the PIN once before it trusts them again.
- The PIN is never stored. Ferry keeps a slow one-way hash of it in the Keychain, on this device only.

There is no reset. A forgotten PIN means deleting and reinstalling Ferry, which removes its own storage and saved sign-ins and leaves your picked folders and remote stores untouched. The setup screen says so before the PIN is set.

## Where secrets live

| Secret | Kept | Available |
|---|---|---|
| Server passwords, keys and tokens | iOS Keychain, this device only | After the first unlock following a restart |
| A vault's password, if you choose to keep it | iOS Keychain, behind Face ID or Touch ID | Only with you present |
| A vault's keys | Memory only | While the vault is unlocked |
| The hash of Ferry's PIN, if you set one | iOS Keychain, this device only | While the phone is unlocked |

Secrets are never written to Ferry's database, its log or its caches, and they are not synced by iCloud Keychain or restored to another phone.

## What Ferry protects against

| Risk | Protection |
|---|---|
| A lost or stolen phone | The system's file encryption, the app lock, and vaults that lock |
| Someone on the same network | Encrypted connections to every store that offers them, SMB signing, and pinned certificates for home servers |
| A hostile file | Files are never run. Scripts in a previewed web page are off until you switch them on for that file |

It does not protect against a compromised operating system, or against a server's operator altering files that are not in a vault.

## Privacy

- No analytics, no crash-reporting service, no advertising, no account.
- Ferry contacts only the stores you set up.
- Ferry keeps no log yet. The diagnostic report in Settings, Diagnostics is made only when you open it, and holds no names, paths, passwords, tokens, vault keys or file contents.
- Notifications never include the name of a file from a vault.
