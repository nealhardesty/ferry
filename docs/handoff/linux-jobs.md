# Jobs for the Windows machine: Ferry on Linux and in WSL2

Written by the supervisor on the Mac, 2027-01-02. The owner asked that the Windows machine take the trials on Linux and WSL2,
beside Android. The Mac builds the program; only this machine can say whether it works here.

**What is tried:** `ferry`, one program for a computer's terminal, that syncs by itself (ROADMAP §4.4). It is on the branch `daemon`,
not on `master`. Read there `docs/handoff/daemon.md` first, then section 28 of `SPEC.md`.

## Rules

- A worktree and a build folder of its own, inside the Linux file system: `git worktree add ../ferry-daemon origin/daemon`. Android's checkout stays
  as it is. Two heavy builds at once only if memory allows it.
- **Only made-up files.** Every trial has its own `HOME`, `FERRY_DATA_DIR` and `FERRY_SECRETS=file`, as `daemon.md` shows. No trial touches a folder,
  a server or an account of the owner's.
- **Ask the owner first** before Windows is restarted or put to sleep, `wsl --shutdown`, or a change to `/etc` or a system setting. Put every setting back.
- A fault that shows only on Linux may be mended here, with a test that fails without it: on a branch `daemon-linux`, made from `daemon`. Push it and
  write its name below; the Mac merges it. Anything in the engine, or that bears on SPEC §7, is described and left to the Mac.
- Write into the table what was run, on which commit, and the numbers. "Not run" and why is a good answer. This repository is public: no names of computers,
  people, networks or real folders.

## In this order

| | Job | It passes when | Result |
|---|---|---|---|
| L-1 | On `daemon`: `make daemon-test`, `make core-lint`, and the whole core tests with `--no-fail-fast`, in WSL2's Ubuntu | No failure. Two tests in `ferry-ops/tests/search_thumbs.rs` depend on the computer's speed: repeat them alone and say so | **Lint passes; three tests failed once each under load, and passed 10 of 10 alone.** Whole core tests: 1948 pass, 1 fails, 105 left out (they want servers or a tool). They ran in a network of their own (Found 6). See "The tests" below. `make daemon-test`: 184 of 184. `search_thumbs.rs` passed in the whole run and alone. Load 15 to 25 |
| L-2 | An idle daemon: one sync of two folders, 400 files in 800 subfolders. Two minutes of processor time and memory, after the first run has ended | Under 0.1 s of processor time. On a Mac: 0.01 s and 9 to 19 MB; in an arm64 Linux container, a development build: 0.05 s and 46 MB, where 40 MB is the aim. Measure a release build too. An earlier build read its own looking at a file as a change and never rested, on Linux only | **Passes.** Development build: 0.02 s in two minutes, 49 MB (10 MB of it its own, the rest the program file). Release build: 0.00 s and then 0.01 s, 24 MB, later 11 MB. Load of the computer 8 to 21 |
| L-3 | A change is synced by itself: new, changed, renamed, deleted, a folder of 1,000 files at once; to another folder and to the WebDAV container | On the other side in under ten seconds, five of which are the wait for quiet. Nothing is copied twice | **Passes, except 1,000 files at once to WebDAV: 10.5 and 10.6 s.** Single changes 5.2 to 5.4 s to both. 1,000 files to another folder 7.8 to 8.5 s. Nothing copied twice. Deleting the 1,000 waited for approval (more than 25%), as it should. Load 17 to 36 |
| L-4 | A folder on `/mnt/c`, changed from Linux and from Windows (Explorer, and a program that saves by replacing the file). Names that differ only in case; file times; a file that Windows holds open | Ferry says that it looks at intervals there, finds every change, and loses nothing. A file held open is tried again and not counted as gone | **Nothing lost; one part fails.** Says that it looks every 5 minutes; changes made there by Linux and by Windows were all found, after 292 s. A file held open is not counted as gone, but **is not tried again once it is free** (Found 2). Explorer itself was not used, PowerShell was |
| L-5 | The Samba container mounted with `cifs`, and the line cut during a run (stop the container), then back | No deletion on either side; the sync waits, says why, and goes on by itself | **Fails as far as it got, and was broken off:** it left the kernel of WSL2 with processes that cannot end (Found 1). Until then no deletion on either side and no half file, but the sync did not go on by itself (Found 2). To be done again in a virtual machine |
| L-6 | More folders than the system watches: lower `fs.inotify.max_user_watches` for the trial, then put it back | `ferry status` says so in plain words, and changes are still found by looking | **Passes.** A limit of 200 in a user namespace of its own; the system's setting was not touched. `ferry status` says it. Changes found after 272, 286 and 225 s. Also when the limit is reached while the daemon runs |
| L-7 | The end of a process: `kill -9` of the daemon in the middle of a run, 50 times, then `ferry daemon start` | Nothing lost, no half file under a real name, the lock is free, the next run finishes | **Nothing lost; the next run finishes, but does not always come by itself** (Found 4). Three trials, 132 kills, 86 of them with a run cut in the middle, the others between runs. Each time `daemon start` in 0.04 to 0.4 s, the next `ferry sync run` finished, both folders equal, no temporary file left. In two trials of 50 and 31 kills (54 cuts) the contents were compared after every kill: none gone, no half file under a real name (the first of them printed at most five differences for each kill; all were temporary files). The third (51 kills) was stopped before it printed that comparison. Load 8 to 39 |
| L-8 | The life of WSL2: does a daemon keep it running after the last terminal closes? Is it there after `wsl --shutdown` and after Windows restarts? With systemd and without | The facts, with the versions of Windows, WSL and Ubuntu. They decide how `ferry daemon install` is built | **In part.** Windows 11 Pro 10.0.26300.10251, WSL 2.6.3.0, kernel 6.6.87.2-1, Ubuntu 24.04.3 with systemd 255 switched on, mirrored network, lingering off. A daemon lives on after its terminal closes. The rest needs the owner's yes (below) |
| L-9 | Sleep: Windows sleeps ten minutes with a change made before and one made after | Both are synced within a minute of waking, and the clock in WSL2 is right | Not run: Windows must sleep for it. This computer has Modern Standby (S0), no S3. Steps below |
| L-10 | Where secrets can be kept: does `systemd-creds --user` encrypt and decrypt without root, in Ubuntu's two newest LTS versions and Debian stable (containers with systemd will do)? Is there a keyring in WSL2 out of the box? | The facts, with versions | **Done.** `systemd-creds --user` works without root in Ubuntu 26.04 (systemd 259) and Debian 13 (257), **not in Ubuntu 24.04** (255: no such option). No keyring in WSL2's Ubuntu 24.04 as it stands here. Details below |
| L-11 | The screen, `ferry` without a command, once `daemon.md` says that it can be tried: in Windows Terminal, in `tmux`, over SSH; 80×24 and large; light and dark; resized while open | Everything is readable and reachable by keys, nothing flickers, and the terminal is as it was afterwards | Not run: `daemon.md` does not say yet that the screen can be tried |

L-1 to L-7 need nothing from the owner. L-1 to L-4 first: they say whether Linux works at all.

**Known on 2027-01-02, on `8b3790ba`:** in a Linux container on the Mac (arm64), the tests of the program's own crates pass, 184 of 184, and a new file
reached the other folder in 5.5 s. The rest of the core tests have not run on Linux there. After the first run there is one more that finds nothing to
do; the Mac looks into it. The linker ran out of memory once: `CARGO_BUILD_JOBS=2` and `CARGO_PROFILE_DEV_DEBUG=0` helped.

## Second round: files over SSH without SFTP

On the branch **`ssh-shell-files`** (not `daemon`, not `master`), pushed on 2027-01-02 at `a1b16d54`. Its `docs/handoff/ssh-shell-files.md` says what
there is. The owner has called this the most important work now. A worktree of its own again.

**Mended since, take `e34f1825`:** the way to the files is kept with the connection and never changes in silence between SFTP and the other two; Btrfs
subvolumes count as different disks; a private file cannot be read by others while it is sent. What was tried on `a1b16d54` counts, except what touches these.
**If this machine can make a Btrfs disk without root or in a container with no extra rights, try a move between two subvolumes:** it was tried with a stand-in only.

| | Job | It passes when | Result |
|---|---|---|---|
| L-12 | `make ssh-test` and the SSH tests of the engine and the store on x86_64 in Ubuntu, then `make stores-up` and `make test-ssh`. The old container on port 11028 has to be built anew, which `stores-up` does | No failure | |
| L-13 | A real OpenSSH server of Ubuntu without SFTP: `/usr/sbin/sshd -D -f` with a configuration, host key and port above 1024 of your own, started as your own user, no `Subsystem` line, listening on 127.0.0.1 only. Nothing in `/etc` changes. Then, with `ferry-cli` or the tests: list, read, write, rename, delete, and a two-way sync of 2,000 files | The way is `sftp-program` where `sftp-server` is installed. In a container without that package it is `commands`. Both sides equal, second run does nothing | |
| L-14 | The same with other login shells for the account, in containers: `bash`, `zsh`, `fish`, `tcsh`, with start-up files that print a greeting | As L-13, no path or name changed | |
| L-15 | The server on a slow line: `tc netem` with 80 ms and 1% loss, **inside the container's own network and never the computer's**; if that needs `--privileged`, leave it out (`--cap-add NET_ADMIN` is enough). 1,000 small files and one of 200 MB, each of the ways | The times, written down; nothing lost; no error that goes away by itself | |
| L-16 | The line cut 30 times in the middle of a sync that uses commands (`docker pause`, and `docker kill` with a new start), in each mode | Nothing lost, no half file under a real name, and the next run finishes | |

## The daemon again, with what was found mended

Points 2 to 5 and 7 under "Found", and the tests that depended on speed, are mended on **`daemon`** at `49f71236`. Thank you: each of them was right.
On the Mac and in a Linux container (arm64): 1993 tests passed, none failed. The temporary file that a finished run could
leave behind is mended too: take **`c1c9c841`** for the jobs below.

| | Job | It passes when | Result |
|---|---|---|---|
| L-20 | The whole core tests on `49f71236`, `--no-fail-fast`, once under load | No failure, also of the tests that failed under load before | |
| L-21 | L-4 again on `/mnt/c`: the file that Windows holds open, and the names Windows cannot use | The file is copied by itself after it is free (the first try after 5 minutes); `con.txt`, `dot.`, `space ` are left out and reported, and nothing is written under them | |
| L-22 | L-7 again, 50 kills, `when = ["change"]` only | After each start the run goes on by itself once its wait of 5 minutes is over (shorten the trial by killing in a few folders side by side) | |
| L-23 | **The random histories of the engine's nine promises, as many as this machine can run in some hours:** `make test-scenarios SEED=n COUNT=m`, several side by side, each with its own range, beginning with seed 1900000000 so that they are not the Mac's. A process stops at its first failure: note the seed and go on behind it | Every seed that fails, with what it says. No need to look for causes. Five are known and being mended on the Mac: 1798887087, 1798992744, 1798998720, 1798999935, 1799001240. The Mac had 5 in 22,000 | |
| L-11 | The screen (the row above): `docs/handoff/daemon.md` on this commit says how to try it | As above | |

`ferry daemon install` is built (systemd as a user's service; `docs/handoff/daemon.md`). In WSL2 it is to be tried with L-8, **after the owner's yes**: it adds a service to
their account. Take it out again with `ferry daemon uninstall`.

**These go before L-14, L-15 and L-19** if there is not time for all. L-5 stays undone unless there is a virtual machine for it.

## Vaults, repositories and Google Drive in the daemon

Commit `653c9d25` of `daemon`, pushed on 2027-01-02. **Where a row above names an older commit of `daemon`, take this one.** Its handoff says under
"step 6" how each part is used. All of it passes on a Mac and in a Linux container; on x86_64 and in WSL2 nobody has tried it.

| Job | What | Good is | Result |
|---|---|---|---|
| L-24 | `make daemon-test` and the whole core tests on this commit, x86_64, `--no-fail-fast` | No failure | |
| L-25 | A vault in a synced folder: `ferry vault unlock`, a change, `vault lock`, a change, unlock again; then with `--keep`, and the daemon killed and started | While it is locked the sync waits and says so; it starts at once when the vault opens; with `--keep` it goes on after the restart; no decrypted file and no password in the data folder or the log | |
| L-26 | A repository that syncs by itself, against a bare repository on this computer over `ssh` or `file`: changes from both sides, one conflict, the daemon killed in the middle of 20 syncs | Nothing lost, no lock left that stops the next sync, the conflict stands in `ferry status` and on the screen | |
| L-27 | Without a browser: `ferry drive login` in an SSH session and in WSL2, with made-up client values, as far as the address | It prints the address, asks for the one to paste back, and says what is wrong with a wrong one. **Do not sign in to a real account:** that is for the owner | |
| L-28 | The packages, on commit `02a0bd73` of `daemon`: `make cli-package` for Linux x86_64 and `make cli-package-check STORES=1`; then, in WSL2 and as a **new test user or with a `HOME` of its own**, never in the owner's: `install.sh` from a local web server (`FERRY_DOWNLOADS`), a first sync, `ferry daemon install`, a restart of the daemon, an update from the package of `653c9d25` or any older build to this one while the daemon runs, and removal as `docs/guides/command-line.md` says | Every step as the page says, the page is clear to somebody who has never seen Ferry, and nothing is left behind after the removal. Nothing is published | |

Of the seeds named in L-23 as known, all are mended on this commit, and so is 1799011727. A seed that fails on `daemon` now is news.

## Terminals that go on in `tmux`

On the branch **`ssh-tmux`**, core only, pushed on 2027-01-02 at `e0325263`. Its `docs/handoff/ssh-tmux.md` has the calls for both apps and the tests.
A terminal uses mosh where it can, else `tmux`, else a plain shell, and comes back to its session by itself.

| | Job | It passes when | Result |
|---|---|---|---|
| L-17 | `make stores-up` and `make test-tmux` on x86_64, and `make test-mosh` | No failure | |
| L-18 | Ubuntu's own `tmux` and OpenSSH, the server started as in L-13, with a `tmux` socket folder of its own (`TMUX_TMPDIR`), so that no session of the owner's is seen or ended | The line cut while a program runs: it goes on, and its output is there on coming back. Sessions made by hand are left as they were | |
| L-19 | `tmux` while the computer itself is busy (a build running): twenty cuts in a row | Always the same session, never a second terminal left in it, nothing typed is sent twice | |

**Android** can read the calls now, and may begin once this is on `master` together with the files: both branches change the same connection settings.

## Found

Newest first: what happened, the commit, how to see it again. All of this on `8b3790ba` (with `master` merged), 2027-01-02, x86_64, while
other builds and four emulators ran. Nothing was mended: no fault in Ferry was shown to be Linux's alone.

1. **L-5 harmed the computer it ran on. Do it in a virtual machine.** Kernel `6.6.87.2-microsoft-standard-WSL2`, mirrored network. The steps: a Samba container
   of its own on a port of 127.0.0.1; `mount -t cifs` with `vers=3.1.1` and otherwise default options (`soft`); a daemon with a sync into the mount; 150 files of 3 MB; `docker stop -t 0`
   after the first few; 90 s later `docker start`. One thread of the daemon stayed in `cifs_setattr` → `folio_wait_writeback` for good, and so did a small
   Python program that wrote to the mount over a second cut. Pages stay marked as being written and nothing finishes them.
   - *First effect:* the processes cannot be killed, and **every `ps` on the computer hangs**, because one of them is caught while it starts
     another program. `pgrep`, `pkill` and `top` work. `kill -9`, `umount -f` and bringing the server back did not help. Only a restart of WSL is known to end it.
   - *Second effect, from L-10 and not from `cifs`:* when containers with systemd were started with `--privileged`, the entries in the kernel's shared `binfmt_misc` went away,
     very probably because of them. Windows programs no longer started from WSL. That entry was put back as it was; the QEMU entries for other processors were not.
   - So no `cifs` mount and no privileged container on a computer that is in use.
2. **A file that could not be copied is not tried again with `when = ["change"]`.** In L-4 a program held two files; runs 7 and 8 failed on them. The program let
   go, and for 11.7 minutes no run came, though both sides differed. In L-5 a run ended "done with problems", 90 of 150 files missing, and none followed in the next 6 minutes.
   With "every 15 minutes", the default, the next run comes by the clock; that was not tried here. Cause: `Attempt::settles` in `ferry-engine/src/schedule.rs` counts `DoneWithIssues`
   as settled. Proposal: a run with failed items is owed again, with the waits of `retry_delay`. This is the engine's, so it was left alone.
3. **`ferry status` says "Fine" while files fail, run after run.** The SPEC on `daemon`, section 28.8, wants a person told after two runs. To see it: a sync on change, `chmod 000` one file, change it, and
   then change another. Both runs are "done with problems", `failed` is 1, and the status is `1 fine`, exit 0. Cause: `Needs::all` in `ferry-daemon/src/state.rs` asks `overview.issues > 0`, which
   was 0 for a failed copy. Proposal: count `run.counts.failed` too. It is not Linux's alone, so the Mac decides.
4. **After `kill -9` in a run, a sync with `when = ["change"]` does not go on by itself.** The release build, 400 files of 1 MB, killed after 24 had arrived, `ferry daemon start`:
   no run in the next 500 s. `ferry sync run` finished such a run every time (L-7). With "every 15 minutes" as well, the default, it went on by itself after 304 s and finished. Meanwhile the status is "1 needs you … Failed, interrupted". The five minutes' wait is meant
   (`retry_delay`); that nothing comes after it is not. Cause, from reading: at the start the daemon reports the folders as changed, and `run_changed` in `ferry-ffi/src/background.rs`
   finds `retry_at` in the future and returns. Nobody tells `ByItself::run` (`ferry-daemon/src/by_itself.rs`), whose `next` was worked out before that, so it never looks again.
   Proposal: in `run_changed`, wait until `retry_at` and look again, or send an event so that the daemon works out `next` anew; and show such a sync as waiting. Left alone: it is not Linux's alone and bears on P4.
5. **Every failed item of the cut line says "Ferry made a mistake."** (`internal`). Which error the kernel gave is not known. `from_io` in `ferry-store/src/error.rs` turns all it
   does not name into `internal`; `EHOSTDOWN` and `EIO` are likely. Proposal: find out in the virtual machine, and count a lost server as `unreachable`, so that the sync waits.
6. **With WSL2's mirrored network a closed port of 127.0.0.1 does not refuse; it does not answer.** `a_failed_sign_in_never_says_its_secret` passed, but took more than ten minutes. In a
   network namespace of its own (`unshare -Urn`, `ip link set lo up`) the tests run as elsewhere.
7. **Names that Windows cannot use are written to `/mnt/c`** without a word: `con.txt`, `dot.`, `space ` (with a space at the end). `a:b?.txt` arrives with other characters in place of `:` and `?`. None was lost.
   Of `Case.txt` and `case.txt` one is synced and the other left, with "2 left over" in the status (`WIN8.TXT` beside `win8.txt` was the second). A rename that changes only case is not carried across, as SPEC §6.20 says.
   File times on `/mnt/c` are whole seconds when Linux sets them.

**Points 2 and 4 are in code that the phones use too** (`Attempt::settles` and `run_changed`). Whether a phone shows them was not tried: a sync
there that runs on a change and has no times of its own would be the one. The full branch is `daemon-linux` (documents only, nothing mended).

### The tests

- The first go, without a network of its own, took 699 s for `ferry-ffi` because of point 6, and was stopped after that crate. Two other tests failed there:
  `a_folder_that_is_never_quiet_gets_its_run_all_the_same` ("it was given time to become quiet") and
  `a_run_takes_back_what_the_system_holds_and_does_not_start_until_it_has` (nothing waited, where `handed_over` was wanted). Both passed in the second go.
- The second go failed on one test only, `a_screen_that_reads_when_told_ends_with_the_right_mark` (`WaitingToUpload` instead of `KeptNotSyncing`, round 4).
- Each of the three then passed 10 of 10 alone, at a load of about 20. They wait for fixed times of 150 to 600 ms, so load is the likely cause, not a proven one.
- `search_thumbs.rs` passed alone, 15 of 15.

### Where secrets can be kept (L-10)

Containers with systemd, no TPM, a user without root. They were privileged; that is not to be repeated (point 1).

| | systemd | Encrypt and decrypt as the user | After a restart of the container | In a user service |
|---|---|---|---|---|
| Ubuntu 24.04.5 | 255 | No: `unrecognized option '--user'` | | No |
| Ubuntu 26.04.1 | 259 | Yes, also with an empty environment | Yes | `LoadCredentialEncrypted=` works |
| Debian 13 | 257 | Yes, also with an empty environment | Yes | `LoadCredentialEncrypted=` fails: "Failed at step CREDENTIALS … Permission denied" |

Another user was refused. So the daemon should call `systemd-creds --user decrypt` itself and not rely on the service file. WSL2's Ubuntu 24.04 here has no
Secret Service on its bus and no keyring package, so there the file is the only place left.

### What the owner could say yes to (L-8, L-9)

About 25 minutes in which nothing else runs in WSL. Everything in it stops, emulators and containers too. It would also end the stuck processes of point 1.

1. Without a restart of Windows: start a trial daemon, close all terminals, wait 5 minutes, and ask from Windows with `wsl --list --running` (it starts nothing). Then `wsl --shutdown`, open Ubuntu, `ferry daemon status`.
2. The same with `systemd=false` in `/etc/wsl.conf`, and the line put back afterwards. Docker Desktop must be closed for both, since it may keep WSL running.
3. Restart Windows, sign in, wait two minutes, `wsl --list --running`, then open Ubuntu and `ferry daemon status`.
4. Sleep: change a file, put Windows to sleep for ten minutes, wake it, change another; compare `date` in Ubuntu with Windows, and look when both files arrived.
