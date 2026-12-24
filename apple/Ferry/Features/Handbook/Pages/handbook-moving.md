# Moving to another phone

*Export your setup, and hand it over with a QR code.*

> **Note:** Arrives in a later build. Export the Configuration, in Diagnostics, says so too and writes nothing. This page describes how it will work.

## What an export holds

One file with your connections, locations, syncs with their filters and exclusions, favourites, shares, repositories and settings. It never holds history or caches.

| Item | On the new phone |
|---|---|
| Connections | Each asks for its password on first use, unless secrets were included |
| Remote locations | Ready |
| Device folders | Each is picked again. Paths do not carry between devices |
| Syncs | Switched off until their folders are ready. The first run is a first run, so nothing is deleted |
| Vaults | Added locked. Each asks for its password |

## Secrets

Passwords and keys are left out unless you set a passphrase. With one, the whole file is encrypted in the `age` format, which the standard `age` tool can also open.

## Phone to phone

The sending phone serves the export once, encrypted with a one-time key, and shows a QR code. The receiving phone scans it and fetches the file. Both phones need to be on the same network or tailnet.

Sending the file any other way and opening it in Ferry works too.
