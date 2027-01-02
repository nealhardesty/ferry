# Ferry on a computer

Ferry keeps folders the same between your computers, servers and the cloud, by itself. It is one program for the terminal, `ferry`, for a Mac (macOS 13 or later), for Linux, and for Windows through WSL2.

> **Not available yet:** there is no release with these downloads. Until there is, build it: `make cli-install` in a copy of the repository.

## Install

```sh
curl -fsSL https://github.com/nealhardesty/ferry/releases/latest/download/install.sh | sh
```

This puts `ferry` into `~/.local/bin`, checks the download first, and changes nothing else. If that folder is not in your `PATH`, it says which line to add. It does not need `sudo`.

With Homebrew instead: `brew install nealhardesty/ferry/ferry`. On a Mac it asks for current Command Line Tools from Apple first; the line above needs nothing.

By hand: take the file for your computer from [the releases](https://github.com/nealhardesty/ferry/releases), check it against `ferry-checksums.txt`, and put `ferry` from it where you keep programs.

Linux needs glibc 2.31 or later: Ubuntu 20.04, Debian 11, Fedora 32 and what came after. Alpine has another C library and is not supported.

## The first sync

Type `ferry`. It asks where your files are and which folders to keep the same, and every question can be skipped.

Or with commands. Two folders on this computer:

```sh
ferry sync add Notes --hub ~/Notes --to /mnt/backup/Notes
ferry sync run Notes
```

To another computer over SSH, here one called `pi`:

```sh
ferry connection add pi --kind ssh --host pi.local --user me
ferry sync add Notes --hub ~/Notes --to pi:Notes
ferry sync run Notes
```

The first command shows the other computer's key and sends nothing: type it again with the `--host-key` it names, once that is the right key. `ferry help connection` has the same for a NAS (SMB), S3 and WebDAV, and `ferry help drive` for Google Drive.

A first run deletes nothing. If the two folders have files that differ, it stops and shows you before it changes anything.

## Start at every login

```sh
ferry daemon install
```

From then on Ferry syncs by itself: when a file changes, and on the schedule you chose. Nothing has to be open.

| On | To know |
|---|---|
| A Mac | If a sync has a folder in Desktop, Documents, Downloads or on another disk, macOS lets no program in unasked. Ferry says so, and where to allow it |
| Linux | To sync also while you are logged out: `ferry daemon install --linger` |
| WSL2 | It needs systemd. If that is off, Ferry says how to switch it on |

`ferry status` says what needs you, and `ferry` shows everything.

## Move to another computer

On the old one, `ferry config export setup.age --with-secrets` writes everything you set up into one file and asks for a passphrase. No files of yours are in it. Take it to the new one:

```sh
ferry config import setup.age            # shows what is in it, changes nothing
ferry config import setup.age --yes      # adds it
ferry sync set Notes --enable            # switches a sync on
```

Syncs come in switched off, and their first run deletes nothing. A folder that is not there under the same path is asked for: `ferry status` names it and the command. The file can also come from Ferry on an iPhone or iPad, or go to one.

## When a computer's files are reached another way

Ferry reads a computer over SSH by SFTP, or with its own commands where it has none. If that changes, the same path may be another folder, so Ferry stops and asks. `ferry status` says so, and after you have looked, `ferry connection files pi --other-way` goes on. Syncs there start with a first run, which deletes nothing.

## Update

Type the install line again, or `brew upgrade ferry` and then `ferry daemon restart`. Your syncs and passwords stay.

## Remove

```sh
ferry daemon uninstall
rm ~/.local/bin/ferry        # or: brew uninstall ferry
```

Your files stay where they are, and so does Ferry's setup, in case you come back. To take that away too, remove each connection and vault first (`ferry connection remove <name>`, `ferry vault remove <name>`), which also removes its password, and then delete these folders:

| | Mac | Linux and WSL2 |
|---|---|---|
| Setup | `~/.config/ferry` | `~/.config/ferry` |
| History | `~/Library/Application Support/ferry-cli` | `~/.local/share/ferry` |
