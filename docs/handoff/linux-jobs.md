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
| L-12 | `make ssh-test` and the SSH tests of the engine and the store on x86_64 in Ubuntu, then `make stores-up` and `make test-ssh`. The old container on port 11028 has to be built anew, which `stores-up` does | No failure | **Passes.** On `a1b16d54`: `make ssh-test` 26, 18 and 9 tests; `make test-ssh` store 29, engine 8, `ferry-ffi` 12, Dropbear 29 and 12, and 21 on each of 11050 to 11053. On `e34f1825` with the engine's fix: `make ssh-test` 26, 9 and 24; `make test-ssh` not repeated. `make stores-up` was not run, since others were connected to those ports: containers of its own were used, for 11028 one on another port. Load 27 to 48 |
| L-13 | A real OpenSSH server of Ubuntu without SFTP: `/usr/sbin/sshd -D -f` with a configuration, host key and port above 1024 of your own, started as your own user, no `Subsystem` line, listening on 127.0.0.1 only. Nothing in `/etc` changes. Then, with `ferry-cli` or the tests: list, read, write, rename, delete, and a two-way sync of 2,000 files | The way is `sftp-program` where `sftp-server` is installed. In a container without that package it is `commands`. Both sides equal, second run does nothing | **Passes**, on `a1b16d54`. Ubuntu's `sshd` without a `Subsystem` line: `sftp-program`. A container without `sftp-server`: `commands`. 39 odd names written, read, renamed and deleted; a file of 30 MB; a two-way sync of 2,039 files in 25.0 s (`sftp-program`) and 23.6 s (`commands`), development build, load 27 to 48. Both sides equal by their sums, the second run did nothing, and edits, deletions and renames on both sides were carried over. No temporary file left |
| L-14 | The same with other login shells for the account, in containers: `bash`, `zsh`, `fish`, `tcsh`, with start-up files that print a greeting | As L-13, no path or name changed | **Passes**, on `a1b16d54`: `bash`, `zsh`, `fish` and `tcsh`, each with a greeting. 639 files each, the 39 odd names among them, both sides equal, the second run did nothing. Start-up files that do more than greet: see "Found in the second round" |
| L-15 | The server on a slow line: `tc netem` with 80 ms and 1% loss, **inside the container's own network and never the computer's**; if that needs `--privileged`, leave it out (`--cap-add NET_ADMIN` is enough). 1,000 small files and one of 200 MB, each of the ways | The times, written down; nothing lost; no error that goes away by itself | **In part, and with a stand-in.** `tc netem` needs the module `sch_netem`, which is not loaded, and loading it would change the kernel that all share. In its place a program passed the line on: 80 ms on what the computer sends, and a stop of 80 ms for 1% of the pieces of 1,448 bytes. Only `sftp-program` was finished, on `a1b16d54`, load 32 to 42: 1,000 small files there 145.8 s and back 126.3 s; 200 MB there 119.2 s and back 120.2 s; a run with nothing to do 3.7 s. Equal each time, no warning in the log. SFTP as offered and `commands`: not finished |
| L-16 | The line cut 30 times in the middle of a sync that uses commands (`docker pause`, and `docker kill` with a new start), in each mode | Nothing lost, no half file under a real name, and the next run finishes | **Failed on `a1b16d54`: an old version was lost (point 1 of the second round), and that is mended by `2141c69c`.** `docker pause` and `docker kill`: two-way 30 cuts, 30 in the middle of a run, 2 with a loss; mirror 30, 29 in the middle, none; add-only 30, 24 in the middle, 1 with a loss. Cuts of the line alone: 32 in each mode, 93 of the 96 in the middle, no loss seen; temporary files were there after two cuts, and one more two-way cut was marked as bad without the reason being read. A fourth two-way trial lost a version too. No half file under a real name, no current version lost, every next run finished. **With the fix it passes** (`8f9038c2`, which is what `2141c69c` merged, on `e34f1825`): 30 cuts in each mode, half of them pauses of 45 s, the rest pauses of 80 s and kills; two-way 30 in the middle of a run, mirror 29, add-only 26. Nothing lost, old versions included, no temporary file left, and the first run after each cut finished. Load 5 to 22 |

## The daemon again, with what was found mended

Points 2 to 5 and 7 under "Found", and the tests that depended on speed, are mended on **`daemon`** at `49f71236`. Thank you: each of them was right.
On the Mac and in a Linux container (arm64): 1993 tests passed, none failed. The temporary file that a finished run could
leave behind is mended too: take **`c1c9c841`** for the jobs below.

| | Job | It passes when | Result |
|---|---|---|---|
| L-20 | The whole core tests on `49f71236`, `--no-fail-fast`, once under load | No failure, also of the tests that failed under load before | **Passes**, on `3771bb2b` (the newest of `daemon`, 26 commits after `c1c9c841`): 2,025 tests passed, none failed, 105 left out (servers or a tool). At a load of 13 to 18, in a network of their own (Found 6) |
| L-21 | L-4 again on `/mnt/c`: the file that Windows holds open, and the names Windows cannot use | The file is copied by itself after it is free (the first try after 5 minutes); `con.txt`, `dot.`, `space ` are left out and reported, and nothing is written under them | **Passes**, on `3771bb2b`. Two files held open by a program of Windows, one changed here meanwhile: both failed and nothing was lost. Let go after 21 s, they were copied by themselves 241 s after the failed run, at the next look of every five minutes. Held over that look too, they were tried again about ten minutes after it and copied; the status had then said "needs you, 2 files could not be copied". `con.txt`, `dot.`, `space `, `nul`, `aux`, `COM1.log`, `a:b?.txt` and the folders `con`, `folder.` and `sp ` are left out, stay here, and nothing stands for them in Windows; `ferry why` gives the reason. One given a good name was copied after 5 s. Two small things: points 8 and 9 of the second round |
| L-22 | L-7 again, 50 kills, `when = ["change"]` only | After each start the run goes on by itself once its wait of 5 minutes is over (shorten the trial by killing in a few folders side by side) | **Passes**, on `3771bb2b`: 50 kills in ten folders side by side, each with a daemon of its own, `when = ["change"]` only, nobody running the sync. 37 hit the middle of a run. Each of those went on by itself 300 to 308 s after the start, and its folders were equal, except for one file in one of them: the trial had put an empty file in the place of a full one, and Ferry asked about it, as it should ("empty replacement"). After the other 13 the folders were equal too. No content lost, no half file under a real name, no temporary file left. `ferry status` said "The last run was cut off. It goes on by itself. Tried again in 5 minutes." Load 12 to 26 |
| L-23 | **The random histories of the engine's nine promises, as many as this machine can run in some hours:** `make test-scenarios SEED=n COUNT=m`, several side by side, each with its own range, beginning with seed 1900000000 so that they are not the Mac's. A process stops at its first failure: note the seed and go on behind it | Every seed that fails, with what it says. No need to look for causes. Five are known and being mended on the Mac: 1798887087, 1798992744, 1798998720, 1798999935, 1799001240. The Mac had 5 in 22,000 | **Three seeds fail, all on P4, and all three still on `653c9d25`.** On `3771bb2b`, release build, 4 side by side: about 34,500 histories from 1900000000, 1910000000, 1920000000 and 1930000000 (to 1900006499, 1910009355, 1920009719 and 1930008923), and 32,800 of the model's, which all passed. What the seeds say: point 13. 1799011727 passes on `653c9d25`. New on `653c9d25`: 9,600 histories and as many of the model's, 2,400 from each of 1940000000, 1950000000, 1960000000 and 1970000000, and none failed |
| L-11 | The screen (the row above): `docs/handoff/daemon.md` on this commit says how to try it | As above | **Passes in `tmux` and over SSH**, on `3771bb2b`; Windows Terminal not tried, since it wants somebody at the screen. Looked at as text at 80×24, 100×30, 200×60 and 60×15: the first page, a new sync by its form, all six tabs, a preview, the files of a run, the keys, the list of commands. All of it readable and reached by keys. 40 changes of size in quick succession while open: right afterwards. In 20 s at rest it sent 1,100 bytes, none of them letters, so nothing flickers. It uses the terminal's own colours and one more (cyan), so light and dark were not looked at apart; with `NO_COLOR` none; without Unicode it draws with `-`, `|` and `+`. After `q`, Ctrl-C and `SIGTERM` the terminal was as before, also over SSH. Small things: points 10 and 11 of the second round |

`ferry daemon install` is built (systemd as a user's service; `docs/handoff/daemon.md`). In WSL2 it is to be tried with L-8, **after the owner's yes**: it adds a service to
their account. Take it out again with `ferry daemon uninstall`.

**These go before L-14, L-15 and L-19** if there is not time for all. L-5 stays undone unless there is a virtual machine for it.

## Vaults, repositories and Google Drive in the daemon

Commit `653c9d25` of `daemon`, pushed on 2027-01-02. **Where a row above names an older commit of `daemon`, take this one.** Its handoff says under
"step 6" how each part is used. All of it passes on a Mac and in a Linux container; on x86_64 and in WSL2 nobody has tried it.

| Job | What | Good is | Result |
|---|---|---|---|
| L-24 | `make daemon-test` and the whole core tests on this commit, x86_64, `--no-fail-fast` | No failure | **Passes.** `make daemon-test`: 237 tests, none failed. The whole core tests: 2,034 passed, none failed, 105 left out (servers or a tool). At a load of 8 to 17, in a network of their own (Found 6) |
| L-25 | A vault in a synced folder: `ferry vault unlock`, a change, `vault lock`, a change, unlock again; then with `--keep`, and the daemon killed and started | While it is locked the sync waits and says so; it starts at once when the vault opens; with `--keep` it goes on after the restart; no decrypted file and no password in the data folder or the log | **Passes, with one fault in between (point 12).** Seven trials, each with a vault and a daemon of its own. Locked: `1 needs you … the vault "V" is locked`, with the command that opens it, and nothing is run. Opened: what waited was there after 0.2 to 0.3 s, a deletion too. Locked in the middle of 60 files: the run says "waiting" and went on by itself when the vault was opened. With `--keep`, the daemon killed in the middle of a run and started, once in each of five trials: it went on by itself and all was equal after 311 to 322 s (the wait of 5 minutes). At the end of these five another `ferry` with the password alone read the same 89 files, byte for byte, and no temporary file was left. Looked for in the data folder, the log, the socket folder, the encrypted folder and the daemon's environment: no content and no name of a file, and no password, except in `secrets.json` (mode 600) while it was kept, because these trials keep secrets in the file. `vault lock` took it out again |
| L-26 | A repository that syncs by itself, against a bare repository on this computer over `ssh` or `file`: changes from both sides, one conflict, the daemon killed in the middle of 20 syncs | Nothing lost, no lock left that stops the next sync, the conflict stands in `ferry status` and on the screen | **Passes, over `http` on 127.0.0.1.** `ssh` and `file` addresses are refused by Ferry, as the tests of `address.rs` want, so the server was git's own `http-backend` with a made-up token. Two trials, 30 kills (`kill -9`) in the middle of a sync, both sides changed before each: at five points of the fetch and the push, and at a moment by chance. At 20 of them the two sides still differed. Each time all was equal by itself 0.2 to 7 s after the start; no half rebase, `git fsck` clean on both sides, every file had the text that was written last. One kill left `refs/remotes/origin/main.lock`, and the next start was not held up by it. Conflict: in `ferry status` after 1.6 s, on the screen in the line at the top and under Repositories, and still there after another kill; theirs on the server, mine in the folder, and `push-to-new-branch` sent mine |
| L-27 | Without a browser: `ferry drive login` in an SSH session and in WSL2, with made-up client values, as far as the address | It prints the address, asks for the one to paste back, and says what is wrong with a wrong one. **Do not sign in to a real account:** that is for the owner | **Passes**, as far as the address; nobody signed in. In WSL2 (no browser that Ferry finds), with `--no-browser`, with the daemon running, and over Ubuntu's own OpenSSH: it prints the address and asks. Over SSH it does not try to open a browser, also when there is one. Seven wrong answers, each with a right reason and the question again: only Enter, a word, another site, the address to open itself, an answer without `state`, one with another `state`, `code` alone. Ctrl-C ends it with 130. Without a terminal it waits for a browser. Without a client ID it says what to set. The made-up secret is not shown, and neither it nor a pasted code is written anywhere |

Of the seeds named in L-23 as known, all are mended on this commit, and so is 1799011727. A seed that fails on `daemon` now is news.

## Terminals that go on in `tmux`

On the branch **`ssh-tmux`**, core only, pushed on 2027-01-02 at `e0325263`. Its `docs/handoff/ssh-tmux.md` has the calls for both apps and the tests.
A terminal uses mosh where it can, else `tmux`, else a plain shell, and comes back to its session by itself.

| | Job | It passes when | Result |
|---|---|---|---|
| L-17 | `make stores-up` and `make test-tmux` on x86_64, and `make test-mosh` | No failure | **Passes, after one failure.** On `e0325263`: `make test-tmux` 10 of 10 (358 s). `make test-mosh` first 9 of 10: `five_minutes_of_silence_end_nothing` measured 286.56 s where it wants 295 to 306, at a load of 29 to 38. Alone it passed, while the wall clock of this WSL fell back by 4.6 s in 310. After a restart of WSL the clock stood still against the steady one, and all 10 passed, at a load of 5 to 16. The waiting time is taken from the wall clock (`State::Waiting.since` is a `SystemTime`), so that is the likely cause, not a proven one. Containers of its own, not `make stores-up` |
| L-18 | Ubuntu's own `tmux` and OpenSSH, the server started as in L-13, with a `tmux` socket folder of its own (`TMUX_TMPDIR`), so that no session of the owner's is seen or ended | The line cut while a program runs: it goes on, and its output is there on coming back. Sessions made by hand are left as they were | **Passes as far as the job goes**, on `e0325263`: 41 cuts while a program ran and 41 more while somebody typed (line cut, silent, closed by the server, server ended, two in a row), in sessions of Ferry's own and in ones made by hand. Always the same session with one client, the program's lines without a gap, back after 0.3 to 5.1 s, a silent line after 16 to 19 s. Nothing was sent twice or out of order. Sessions, windows, keys and options made by hand stayed; only the window Ferry went on in kept the size of Ferry's screen afterwards. **But what is typed into a silent line is lost, mostly without a word:** point 3 of the second round |
| L-19 | `tmux` while the computer itself is busy (a build running): twenty cuts in a row | Always the same session, never a second terminal left in it, nothing typed is sent twice | **Passes**, on `e0325263`, at a load of 35 to 40: 20 cuts while a program ran and 20 more while somebody typed. Always the same session, one client, 740 lines without a gap, nothing sent twice. A second trial of the same kind had ended too, and its result was not read before it was lost |

**Android** can read the calls now, and may begin once this is on `master` together with the files: both branches change the same connection settings.

## Found in the second round

2027-01-02, x86_64, Ubuntu 24.04 in WSL2, development builds. The computer went down at 05:20, and the files of the trials with it: what is from before was read before that, at a load of 27 to 48.
L-16 with the fix, L-20 to L-27, the whole mosh tests and the second part of L-18 are from after it, at a load of 5 to 26. Three faults that the Mac knew already are left out (the way to the files that changes by itself, Btrfs, a private file while it is sent).

1. **The version that is replaced was lost for good. Serious: it breaks P1. Mended by `2141c69c`.** Found in L-16 on `a1b16d54`; the fault was in the engine, on `master` too. The engine copied the old file to the trash, replaced it, got no answer,
   and after its attempts deleted the copy in the trash, which succeeds when the computer is back by then. The next try found the new file in place and called it done. With one file: the computer stops right after it has
   replaced the file, for 80 s with commands (not for 45, 60 or 120 s), for 90 s over SFTP (not for 70 or 80 s). With `--conflicts hub` the lost version was an edit that was nowhere else.
   - *With the fix*, on `e34f1825`: commands, stopped for 45, 80 and 120 s after the replacing and for 80 s before it; SFTP for 70, 80 and 90 s after it. The old version is in the trash each time.
2. **Medium to low, `e0325263`: a silent line is not noticed while somebody types without a pause.** With less than 700 ms between keys, 45 s and more went by, also after `network_changed()`. In `watch` of `hold()`,
   `ferry-ffi/src/ssh/tmux.rs`, the inner loop `while timeout(QUIET, typing.was_sent.notified()).await.is_ok() {}` does not listen to `moved`. What is typed meanwhile does not arrive.
3. **Medium, `e0325263`: what is typed into a silent line is lost, and mostly nothing says so.** SPEC §8.12 says that `terminal.typed-lost` tells of it. Somebody types numbered lines all the while. With the line silent and
   `network_changed()` after at most 0.8 s, 6 of 8 cuts lost 16 to 22 lines each without the notice; without that call 2 of 4 lost 53 and about 60. To see it: cut the line so that nothing passes and nothing is refused, and go on typing.
   No line went missing outside a cut. Cause, from reading: near line 1060 of `ferry-ffi/src/ssh/tmux.rs` `dropped` is set only by what still waits in `line.input`. What was already handed to the dead connection and never confirmed is what makes `sure` false, and it
   is not counted. Proposal: where `sure` is false because of something typed, give the notice whether or not anything more waits.
   - By design, but worth knowing: half a line can arrive before the cut, and what is typed after the return is joined to it (2 lines in each of five trials).
4. **Low: two files in the trash that no list names.** In the kept state of one L-16 trial, 1,079 files were in the trash of the computer and 1,077 in the database. Likely cause, from reading: a move to the trash whose answer is lost returns an
   error, and nothing is noted (`to_trash` in `apply.rs`). Nothing is lost, but they are neither shown nor ever removed.
5. **Low: with `MaxSessions 1` no way to the files works, offered SFTP included.** The report says "the computer allows no more sessions", and sums it up as "it did not answer".
6. **Low: start-up files that replace the shell** (`exec zsh`, `exec bash`, `exec fish`), end it (`exit 0`), or start something that prints for ever: no files, refused after 10 to 30 s, which is safe. But the report contradicts itself: "Terminal no, this account has files only" and "it allows a terminal only, and no files".
   One that prints 6 s late is right and slow: a sync took 14 to 15 s in place of 2.5 s.
7. **Low: a folder that may not be opened (mode 000) stops the whole sync**, with "permission", with commands and `sftp-program` alike. Nothing is lost. Files of mode 200 and 000 are reported, and not removed.
8. **Low, `3771bb2b`: the history of a run gives no reason for a name that Windows cannot use.** `ferry sync history S --run n` shows the files as "skipped" with an empty WHY.
9. **Low, `3771bb2b`: such a name is said to be "tried again with the next run"** in `ferry status` ("Fine … 3 left over"), though no run can copy it. The text on `daemon` about files left over (SPEC §5.7) leaves these out of trying again, so the words are wrong, not the behaviour.
10. **Low, `3771bb2b`: the first page is drawn over itself in a small window.** At 60×15 and 30×8, with nothing set up, the line of commands lies on the text ("Namake a sync keKtconnect something"). The pages with a sync are right at 60×15.
11. **Low, `3771bb2b`: "Last run … 1 file, 4 B" does not say that the run also deleted one.** Activity does ("1 copied, 1 deleted").

12. **Medium, `653c9d25`: a vault that is locked while the last files of a run are being written is not waited for, and the status says "fine".** Found in L-25. To see it: a sync on change into a vault, held open by `ferry vault unlock`;
   write four files of 60 MB (or one of 40 MB); `ferry vault lock` half a second after the run began. The run ends "done with problems", each file failed with `locked`, and `ferry status` says `1 fine` while the vault is locked and nothing has arrived.
   Opening the vault starts nothing: the files came 343 s later, with the next look after 5 minutes, or with the next change. Nothing was lost; `ferry why` is right ("not copied to V. It is locked"). Seen 3 of 3 times. With more files the run says "waiting", and all is right.
   Cause, from reading: `apply.rs` in the engine stops a run as waiting only after five such failures in a row, and here there are not five files left. So nothing waits for the vault in `by_itself.rs`, which looks for `waiting_for` = `locked`.
   Proposal: let one `locked` stop the run as waiting, since no later file can do better, or end it as waiting when all that failed failed with a waiting error. A server that goes away during the last one to four files takes the same way through the code; that was not tried.

13. **Three random histories that end differently after a cut (P4).** Found in L-23 on `3771bb2b`; each fails again on `653c9d25`, alone and every time, with the same words. To see one: `make test-scenarios ONLY=<seed>`. The causes were not looked for.
   - `1930000123`, round 1, after `Lost { side: 0, op: Write, calls: 2, answer: Silence, lasting: true }`, side 3: `d2/deep/er/g.txt` is `1930000123:41:==============` uninterrupted, `1930000123:99:xxxxxxxxxxxx` interrupted.
   - `1920004919`, round 4, after `Lost { side: 0, op: Write, calls: 1, answer: Silence, lasting: true }`, side 1: `d1/a.txt` is `1920004919:160:xxxxxxxx` uninterrupted, and missing interrupted.
   - `1910005355`, round 1, after `Crash { calls: 22, after: false }`, side 1: `big/.syncignore` is `!*.log` uninterrupted, and missing interrupted.

Right as they were, with commands and `sftp-program`: links, pipes, names that are not UTF-8, dates of 1960 and 2200, `sh` as `bash`, aliases, `set -eu`, `stty`, `MaxSessions 2`; 30,001 files in 199.7 s (commands) and 143.8 s (`sftp-program`), and again in 1.6 and 2.1 s.
Ubuntu 26.04, whose `stat` and `dd` come from uutils, was right with commands as well.

**Other places where an answer can be lost**, tried on `e34f1825` with one file, commands, and the computer stopped right after the replacing step. Copying over a file in Browse: after 45 s it is done; after 90 s the job says `unreachable.timeout` and can be resumed, while the new file is in place. The old one is gone,
as was asked. Moving over a file, and saving from the editor, were not tried to the end; from reading, a save that arrived can be reported as an error, or as "changed".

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
