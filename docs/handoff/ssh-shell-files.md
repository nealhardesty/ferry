# Files over SSH without SFTP

Built on the branch `ssh-shell-files`, 2027-01-02. What it does is SPEC §8.12, how it is built ARCHITECTURE §7.10. This page has
the calls for the apps, what was measured, what is open, and the choices that were made.

## What there is

One connection takes the first way to the files that works: the SFTP server the computer offers; its `sftp-server` program,
started by Ferry; the computer's own commands (`find`, `stat` or `ls`, `mv`, `ln`, `rm`, `dd`, `cat`, `scp`, `cksum`). Browsing,
viewing, copying, renaming, deleting and syncing work in each. Nothing is installed on the computer, and no Python or Perl is used.

Code: `core/crates/ferry-store/src/backend/ssh/`, where `ways.rs` chooses, `files.rs` is SFTP (the first two ways) and `shell/`
is the third (`tools.rs` what the computer has, `script.rs` what is said to its shell, `listing.rs`, `put.rs`).

## For the apps

| Call | What |
|---|---|
| `core.ssh_files(connection_id)` → `SshFiles` | `Sftp`, `SftpProgram`, `Commands`: how the files are reached, for the connection's details. Signs in if nothing has. Fails with `store.ssh.no-files` when there is no way |
| `ssh_files_code(way)` | `sftp`, `sftp-program`, `commands`: stable, for a report |
| `core.accept_ssh_files(connection_id)` → `SshFiles` | A person's yes to `store.ssh.files-another-way` (also allowed at `store.ssh.files-failed`). Finds the way that works, keeps it, and returns it. Syncs on the connection then begin with a first run that waits for approval, and unfinished transfers on it are ended. Changes nothing when the known way works after all |
| `SshSettings.files: SshFiles?` | The way that is kept. Ferry writes it. `update_connection` and `test_connection_edit` ignore what a draft has here, so a form needs no change |
| The report of a connection's test | A new line `Files` between `Terminal` and `Listing`, in words |

**Screens on iPhone and iPad that should change** (nothing in `apple/` was touched):

- The connection's details: one line for `ssh_files`. Words that fit: "SFTP", "SFTP, started by Ferry", "The computer's own commands".
- **New: `store.ssh.files-another-way`** wherever a connection's error is shown (its details, its folder, a sync that stopped). Words that
  fit: "This computer no longer gives its files as before. Another way may show other folders." with the button **Use the Other Way**,
  which calls `accept_ssh_files`, and beneath it "Syncs show what they would do before they change anything."
- **New: `store.ssh.files-failed`**: "This computer's SFTP did not start." It is tried again by itself. Offer the same button.
- `FerryError+Words.swift` says for `store.ssh.no-files` "Switch SFTP on in the SSH server of the computer to reach its files."
  That is no longer the usual reason. The code now means that there is no SFTP, no `sftp-server`, and no shell with the usual
  commands. Better: "This computer gives no way to its files. SFTP, or a shell with the usual commands, is needed."
- Help, and the text beside "Add It for the Terminal", should no longer say that SFTP is needed.
- A connection that was added for its terminal only needs nothing: the next time it is opened its files are there. If a screen
  keeps in mind that a connection is for a terminal only, it must not; the code comes fresh with each try.
- `SSHLiveTests.swift` and `StoresFlowTests.swift` use port 11028, which is still a computer with no way to its files. They were
  not run with this change.

## Running the tests

| Target | What |
|---|---|
| `make ssh-test` | No server needed. `tests/ssh_shell.rs` is a computer in the test's own process that runs the commands with this machine's shells and programs: the BSD forms on a Mac, GNU's on Linux. It can lack programs, print greetings, and die before or after any single thing it is told |
| `make stores-up`, `make test-ssh` | The containers: 11050 (file server installed, not offered), 11051 (GNU, `scp`), 11052 (Dropbear, BusyBox, `scp`), 11053 (the same without `scp`, `stat`, `cksum`), 11028 (no way) |

## Choices

- **`cat` and `dd` read, not `scp`.** `scp -f` starts a sign-in shell for each file and gives no promise that `cat` with an end mark
  and a size does not. `scp` writes, where there is one.
- **A small file (16 KB) travels inside the command**, as text for `printf`. It saves a channel and a sign-in shell for each.
- **A checksum after each write** costs the computer a read of the file. Without it a wrong byte would go unseen, since the size is right.
- **Four shells wait**, and up to three files are written at once. A computer that allows fewer channels gets on with one.
- **The way is kept with the connection**, and SFTP and the other two never replace each other in silence (SPEC §8.12). No proof that
  both are one place is attempted: when the known way is gone there is nothing left to compare with.
- **A connection of 0.13.0 that a sync remembers files over counts as SFTP**, not as "the first that works": there was nothing else.
- **"No files" is believed for 30 seconds**, then the ways are tried again.

## Measured

A Mac with other builds running, debug build, servers in containers on the same Mac, so there is next to no waiting for a line.
The middle of several runs on 2027-01-02; single runs differed by up to three times. A real network was not measured.

| Computer | 10,000 entries listed | 1,000 files of 1 KB, written · read | 64 MiB, written · read |
|---|---|---|---|
| OpenSSH, SFTP | 0.05 s | 1.2 s · 0.4 s | 0.5 s · 0.7 s |
| `sftp-server` started by Ferry | 0.06 s | 1.3 s · 0.4 s | 0.4 s · 0.7 s |
| GNU commands and `scp` | 0.06 s | 1.8 s · 0.5 s | 1.2 s · 0.7 s |
| BusyBox and `scp` | 0.08 s | 1.5 s · 0.5 s | 2.3 s · 0.7 s |
| BusyBox without `scp`, `stat`, `cksum` | 0.09 s | 1.4 s · 0.6 s | 1.8 s · 0.7 s |

Writing large files is slower than SFTP because the computer adds the file up again after it has arrived.

## For the backup of the configuration

`SshSettings` has one new field, `files`: `"sftp"`, `"sftp-program"`, `"commands"`, or nothing. The backup must carry it with the
host key, and give it to `add_connection`, which takes it as it is. Left out, a restored connection takes the first way that
works, which may be another place than the one that was backed up. That is safe only as long as restored syncs begin with a first run.

## Open

- **The apps do not show any of it yet**, and their words still say that SFTP is needed (above). No Apple or Android test was run.
- **No real NAS, router or macOS computer was reached over a network.** The macOS commands were run on the Mac itself through the
  test computer in `ssh_shell.rs`. OpenWrt (a snapshot), BusyBox 1.26 and Ubuntu 25.10 were tried by hand in containers that are
  not part of `make stores-up`. OpenWrt lacks `stty`, so one terminal test that asks for it cannot pass there.
- **Times with plain `ls`**: where there is neither `stat` nor an `ls` with full times, no exact time is known, and the store says so.
- **Transfers of a connection that is led elsewhere** end with the code `led_elsewhere` (SPEC §6.19), for every kind of connection.
  For the apps: a paused import with this code should say why it waits (`error_words`); today its row says only Paused. Files that another app
  shared and that are still in the app's own inbox, with a folder chosen, are filed at the new place without a question: when a
  connection's or a folder's change leads elsewhere, the app should forget the folder chosen for them, so that it asks.
- **Parts of one Btrfs disk on a computer without `stat`** look like one disk, since `df` shows one. `mv` would copy between them.
- **Placing a new file without hard links** goes through `mv -n`, which looks and then moves. Another program that makes the same
  name in between could lose its file. With hard links (nearly everywhere but FAT) there is no such gap.
- **A computer that allows one channel at a time** works, slowly, and a terminal beside the files waits for its turn.
- **Merging with `ssh-tmux`**: both branches add containers in `scripts/stores/compose.yml`, `env.sh` and `test.sh`, and rows in
  `two-machines.md`. The ports differ (11041 to 11043 there, 11050 to 11053 here); keep both.
- **Port 11028 is rebuilt by `make stores-up`**: the old container had no SFTP but did have a shell, so it now has files. A
  machine with that old container running must run `make stores-up` before `make test-stores`.
