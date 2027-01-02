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
| L-1 | On `daemon`: `make daemon-test`, `make core-lint`, and the whole core tests with `--no-fail-fast`, in WSL2's Ubuntu | No failure. Two tests in `ferry-ops/tests/search_thumbs.rs` depend on the computer's speed: repeat them alone and say so | |
| L-2 | An idle daemon: one sync of two folders, 400 files in 800 subfolders. Two minutes of processor time and memory, after the first run has ended | Under 0.1 s of processor time. On a Mac: 0.01 s and 9 to 19 MB; in an arm64 Linux container, a development build: 0.05 s and 46 MB, where 40 MB is the aim. Measure a release build too. An earlier build read its own looking at a file as a change and never rested, on Linux only | |
| L-3 | A change is synced by itself: new, changed, renamed, deleted, a folder of 1,000 files at once; to another folder and to the WebDAV container | On the other side in under ten seconds, five of which are the wait for quiet. Nothing is copied twice | |
| L-4 | A folder on `/mnt/c`, changed from Linux and from Windows (Explorer, and a program that saves by replacing the file). Names that differ only in case; file times; a file that Windows holds open | Ferry says that it looks at intervals there, finds every change, and loses nothing. A file held open is tried again and not counted as gone | |
| L-5 | The Samba container mounted with `cifs`, and the line cut during a run (stop the container), then back | No deletion on either side; the sync waits, says why, and goes on by itself | |
| L-6 | More folders than the system watches: lower `fs.inotify.max_user_watches` for the trial, then put it back | `ferry status` says so in plain words, and changes are still found by looking | |
| L-7 | The end of a process: `kill -9` of the daemon in the middle of a run, 50 times, then `ferry daemon start` | Nothing lost, no half file under a real name, the lock is free, the next run finishes | |
| L-8 | The life of WSL2: does a daemon keep it running after the last terminal closes? Is it there after `wsl --shutdown` and after Windows restarts? With systemd and without | The facts, with the versions of Windows, WSL and Ubuntu. They decide how `ferry daemon install` is built | |
| L-9 | Sleep: Windows sleeps ten minutes with a change made before and one made after | Both are synced within a minute of waking, and the clock in WSL2 is right | |
| L-10 | Where secrets can be kept: does `systemd-creds --user` encrypt and decrypt without root, in Ubuntu's two newest LTS versions and Debian stable (containers with systemd will do)? Is there a keyring in WSL2 out of the box? | The facts, with versions | |
| L-11 | The screen, `ferry` without a command, once `daemon.md` says that it can be tried: in Windows Terminal, in `tmux`, over SSH; 80×24 and large; light and dark; resized while open | Everything is readable and reachable by keys, nothing flickers, and the terminal is as it was afterwards | |

L-1 to L-7 need nothing from the owner. L-1 to L-4 first: they say whether Linux works at all.

**Known on 2027-01-02, on `8b3790ba`:** in a Linux container on the Mac (arm64), the tests of the program's own crates pass, 184 of 184, and a new file
reached the other folder in 5.5 s. The rest of the core tests have not run on Linux there. After the first run there is one more that finds nothing to
do; the Mac looks into it. The linker ran out of memory once: `CARGO_BUILD_JOBS=2` and `CARGO_PROFILE_DEV_DEBUG=0` helped.

## To come

Files on SSH computers without SFTP, and terminals that go on in `tmux`, are being built on the Mac (ROADMAP §4.10). When their branches are here,
real servers under WSL2 are wanted: Ubuntu's OpenSSH with SFTP switched off, and its own `tmux`. Android's half of both follows the core.

## Found

Newest first: what happened, the commit, how to see it again.
