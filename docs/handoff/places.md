# Places on Android: found servers, certificates, cards, removing

Ranks 19 and 20 of `android-parity.md`. Written 2027-01-01.

## What is where

| What | File (under `android/app/src/main/kotlin/com/roadwaffle/ferry/`) |
|---|---|
| Servers that announce themselves, and which address is kept | `runtime/ServerDiscovery.kt`, `ui/connections/ServerFinder.kt` |
| The certificate question, for WebDAV and Git | `ui/common/CertificateDialog.kt`, `ui/connections/Certificates.kt` |
| A test, line by line | `ui/connections/ReportRows.kt` |
| What goes with a removal, and its one question | `runtime/RemovalPlan.kt`, `ui/places/RemovalDialog.kt` |
| Settings › Locations and Connections, and one location | `ui/places/PlacesScreen.kt`, `ui/places/LocationScreen.kt` |
| SD cards and USB drives | `runtime/Volumes.kt`, and `cards()` in `runtime/Places.kt` |

## Run it

`make android-test` has the rules, a TLS server with a certificate of its own among them.
`make android-walk-places DEVICE=<emulator>` walks all of it and needs `make stores-up` and Docker.

- No packet of the computer's network reaches an emulator, so the walk sends the mDNS answer of a
  server from inside it (`nc` to 224.0.0.251). Android's own NsdManager hears it. A real server on a
  real network has not been tried.
- The TLS server is a container of the walk's own on port 18443, with certificates made each time.
- The card is `sm set-virtual-disk`; `sm set-force-adoptable off` makes Android treat it as a USB
  drive. The walk switches both off at its end. No real card or drive has been tried, and all
  emulators here are Android 17.

## What surprised us

- **Android ends an app that has a file open on a card being taken out.** vold sends SIGINT at once and
  SIGTERM five seconds later. Ferry does not heed the first (`CardSignal`), pauses what touches the
  card, and goes on by itself when the same card is back (`Transfers.away`). A player or a viewer
  that keeps its file open longer than that is still ended, and Ferry with it.
- **The right to read USB drives comes with the start of a process.** A Ferry that was running when it
  was given All Files Access sees the drive and cannot open it: Browse says so, and a tap starts
  Ferry again.

## Not there, and why

- **Nothing on a card or a drive is synced, and no repository is cloned there.** The core cannot tell
  a listing cut short by a card that was pulled out from files the person deleted. Before it is
  offered, the core needs:
  1. from the app, the ID of the volume a device location is on and whether it is still the same
     mount; the ID stands for the top folder's identity (SPEC §6.19);
  2. a look at that before and after every scan: a volume that went makes the run wait, never a plan;
  3. a second walk a little later, with the volume still mounted, before a plan that removes or
     replaces anything because of what a removable volume's listing lacks (as in SPEC §6.23);
  4. no trust in file numbers on FAT and exFAT (`keeps_file_numbers`).

  `PlacesState.isOnCard` is then the one switch to remove in the app.
- **An S3 server's own certificate cannot be trusted:** `S3Settings` has no field for one. The form
  says so in words.
- A card without an ID of its own file system is left out: it could not be told from the next one.
