# Moving to another phone

*Export your setup, and hand it over with a QR code.*

> **Note:** Not available yet. **Export the Configuration…**, in Diagnostics, says so too and writes nothing. This page describes how it will work.

## What an export holds

One file with your connections, locations, syncs with their filters and what each does not sync, favorites, shares, repositories and settings. It never holds history or caches.

| Item | On the new phone |
|---|---|
| Connections | Each asks for its password on first use, unless secrets were included |
| Locations on servers and accounts | Ready |
| Folders on the device | Each is chosen again. A path on one device means nothing on another |
| Syncs | Switched off until their folders are ready. The first run is a first run, so nothing is deleted |
| Vaults | Added locked. Each asks for its password |

## Secrets

Passwords and keys are not in the file unless you set a passphrase. With one, the whole file is encrypted in the `age` format, which the standard `age` tool can also open.

## Phone to phone

The sending phone serves the export once, encrypted with a one-time key, and shows a QR code. The receiving phone scans it and fetches the file. Both phones need to be on the same network or tailnet.

Sending the file any other way and opening it in Ferry works too.
