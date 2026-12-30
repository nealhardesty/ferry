# Working on the Android app on a Windows computer

Ferry's build is `make` and bash. On Windows it runs inside **WSL 2 with Ubuntu**, where it is an
ordinary Linux build; nothing here supports `cmd`, PowerShell or Git Bash as the build shell. The core
and the iPhone app stay on the Mac. The rules for two machines are in `AGENTS.md`.

> **What has been tried.** Lines marked ⚠ come from the official documentation linked beside them, or
> from how the tools are known to work, and **nobody has run them for Ferry yet**. Take the ⚠ away when
> you have. What has been run, and where, is in `docs/handoff/android.md`.

## 1. Before you start

- Windows 11, version 22H2 or later, on an Intel or AMD (x86_64) processor. Windows 10 can run WSL 2,
  but without two settings named below. **An ARM Windows computer will not do:** Google's NDK and build
  tools for Linux exist only for x86_64, and `make android-setup` says so.
- Virtualization on in the computer's BIOS.
- About 40 GB free, and 16 GB of memory; 32 GB is comfortable with an emulator.

## 2. WSL and Ubuntu ⚠

In PowerShell **as administrator**, then restart
([Microsoft: install WSL](https://learn.microsoft.com/en-us/windows/wsl/install)):

```powershell
wsl --install
```

That installs Ubuntu, the default. `wsl --list --verbose` must say `VERSION 2`.

WSL may use half of the computer's memory unless told otherwise. A build of the core and Gradle
together wants 8 GB or more. With 31 GB for WSL no settings were needed (2026-12-29). On a smaller
computer, put this in `%UserProfile%\.wslconfig`, with numbers that fit it
([Microsoft: settings](https://learn.microsoft.com/en-us/windows/wsl/wsl-config)):

```ini
[wsl2]
memory=12GB
processors=8
networkingMode=mirrored
```

`mirrored` (Windows 11 22H2 or later) lets WSL and Windows reach each other at `127.0.0.1`, which an
emulator on the Windows side relies on (§5); one inside WSL does not need it. Then `wsl --shutdown`,
and open Ubuntu again.

## 3. The repository

Clone **inside the Linux file system**, never under `/mnt/c`. Microsoft recommends it for speed
([file systems](https://learn.microsoft.com/en-us/windows/wsl/filesystems)), and the Windows disk also
ignores case and loses the executable bit, both of which this repository depends on.

```bash
mkdir -p ~/dev && cd ~/dev
git clone https://github.com/nealhardesty/ferry.git && cd ferry
make android-setup
```

Setup never uses `sudo`. On a fresh Ubuntu it stops and prints the one `apt` line that needs it, and
then the address of rustup; do what it says and run it again until it finishes. The JDK comes from
that `apt` line. The SDK goes to `~/Android/Sdk`. Running it again changes nothing.

Where only builds are wanted, `make android-setup-build` does the same without the emulator and its 5 GB
image. CI runs that form on Ubuntu; nobody has under WSL. `make android-setup` and these were run under
WSL 2 with Ubuntu 24.04 on 2026-12-29:

```bash
make android-lint    # formatting and Android lint
make android-test    # the unit tests, over the real core
make android-build   # the debug APK
make doctor          # says what is missing
```

`make doctor` fails until `make setup` has also installed `cargo-deny`, `cargo-audit` and `git-cliff`.
The Android commands above do not need them.

To open the files from Windows, use `\\wsl$\Ubuntu\home\<you>\dev\ferry`.

## 4. A phone ⚠

Android 12 or later, on the same Wi-Fi as the computer
([Android: wireless debugging](https://developer.android.com/tools/adb#connect-to-a-device-over-wi-fi)).
On the phone: Developer options › Wireless debugging › Pair using pairing code. In Ubuntu, with the
addresses the phone shows (the pairing port and the connecting port are different):

```bash
export PATH="$HOME/Android/Sdk/platform-tools:$PATH"   # for this shell only
adb pair    192.168.1.20:37123
adb connect 192.168.1.20:41234
make android-run
```

This needs nothing on the Windows side. USB into WSL needs extra software (usbipd) and is not covered.

## 5. An emulator

Google's documentation says that an accelerated emulator **cannot run inside another virtual machine**
([emulator acceleration](https://developer.android.com/studio/run/emulator-acceleration)), and WSL 2 is
one. In practice it can. Try it inside WSL first; the Windows side is the way out.

### Inside WSL

WSL 2 offers nested virtualization, on by default on Windows 11 (`nestedVirtualization`). Google does
not support it, but it worked on the first computer tried (2026-12-29): the emulator was ready in 20 to
60 seconds, and every `make android-` command that needs a device works as it does on the Mac. It needs
neither Android Studio nor mirrored networking.

```bash
ls -l /dev/kvm                                   # must exist
sudo gpasswd -a "$USER" kvm                      # then wsl --shutdown, and open Ubuntu again
~/Android/Sdk/emulator/emulator -accel-check     # must say KVM is usable
make android-emulator
make android-run
```

If the check fails, use the Windows side. An emulator without acceleration is too slow to use.

### On the Windows side ⚠

1. Turn on *Windows Hypervisor Platform* under "Turn Windows features on or off", and restart. (The
   older Android Emulator hypervisor driver ends on 31 December 2026.)
2. Install [Android Studio](https://developer.android.com/studio) on Windows and make a virtual phone
   in its Device Manager: Android 17 (API 37), x86_64, preferably the image with 16 KB pages. Start it.
3. With mirrored networking, `adb` in Ubuntu should find it at `127.0.0.1`:

   ```bash
   adb devices                    # emulator-5554
   adb connect 127.0.0.1:5555     # if the list is empty
   make android-run
   ```

   Run only one `adb` server. If the Windows one holds the emulator, stop it first, in PowerShell:
   `& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" kill-server`.

## 6. The test servers (Samba, WebDAV, S3)

Docker Desktop for Windows with its WSL integration on for Ubuntu (Settings › Resources › WSL
integration), then `make stores-up` in Ubuntu, and `make git-stores-up` for the Git server.

**If `docker` crashes with `SIGBUS: bus error`** and `/var/run/docker.sock` is missing, the disk image
Docker Desktop mounts into WSL cannot be read (`dmesg` shows `I/O error, dev loop0`). It happened when
Docker Desktop was installed while Ubuntu was running, and turning the integration off and on did not
help. Quit Docker Desktop, run `wsl --shutdown` in PowerShell, start Docker Desktop, open Ubuntu again.

The servers listen on `127.0.0.1` only (`scripts/stores/compose.yml` has the ports and the made-up
account).

| From | Samba's address |
|---|---|
| Ubuntu | `127.0.0.1`, port 11445 |
| An emulator | `10.0.2.2`, port 11445: the emulator's name for the computer it runs on |
| A phone ⚠ | `127.0.0.1`, port 11445, after `adb reverse tcp:11445 tcp:11445` |

With the servers up and an emulator running, this goes through the first minutes with Ferry by itself
and says at which step it stopped. It removes Ferry's debug copy from the emulator first, and refuses
to run on a phone:

```bash
make android-walk               # a failure leaves android/build/walk-failed.png
make android-connected-test     # the other tests that need a device
```

## 7. What stays on the Mac

Anything under `apple/`, `make ios-*`, and changes to the core. `make check` on Linux does not run the
iPhone parts by itself. The release key is the owner's, on whichever machine they choose:
`android/README.md`, "The release key".
