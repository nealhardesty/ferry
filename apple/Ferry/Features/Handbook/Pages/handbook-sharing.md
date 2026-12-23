# Sharing on your network

*Shares, addresses and certificates.*

> **Note:** Arrives in a later build. This page describes how it will work.

Ferry can serve a folder or a file to the devices around you: a laptop on the same Wi-Fi opens an address in its browser and sees the files. No app is needed on the other side.

## Shares

Long-press a folder or file in Browse and choose Share on Network. Each share has five settings.

| Setting | Choices | To start with |
|---|---|---|
| Shown as | A listing Ferry draws, or the folder's own website | Listing |
| Access | Anyone who can reach the phone, a password, or a secret link | Password |
| Writing | Read-only, or uploads allowed | Read-only |
| WebDAV | Also mountable as a drive, or browser only | Browser only |
| Hidden files | Left out, or included | Left out |

Any location can be shared, an unlocked vault included, which gives a laptop a decrypted view without installing Cryptomator. That share stops when the vault locks.

## Addresses

The Sharing screen shows each address in use, as text and as a QR code: on the local network, by the phone's `.local` name, and over Tailscale. The entry page is the one address to hand out.

## Access

- **Password.** Ferry makes a 20-character password and shows it beside the address.
- **Secret link.** Knowing the address is the key. These shares are never listed on the entry page.
- Five wrong passwords from one device pause that device for a minute.

Shares are managed in the app and nowhere else. Nothing reachable from the network can change what is shared.

## Certificates

Ferry serves over HTTPS. A browser accepts a certificate without complaint only when something it already trusts vouches for it, so there are three ways to go.

| Certificate | What the browser shows |
|---|---|
| Ferry's own, not installed on the visiting device | A warning on first visit. Compare the fingerprint Ferry shows |
| Ferry's own, installed on your devices once | No warning on those devices |
| A certificate of your own | No warning |

## Limits

- **On iPhone the server runs only while Ferry is on screen.** iOS stops it as soon as you leave the app. A Serving screen keeps the display awake and says so.
- The server stops by itself after an hour without a request.
- An upload never replaces a file. A name that is taken gets a number.
