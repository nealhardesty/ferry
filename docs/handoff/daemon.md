# Handoff: the daemon and its screen (steps 1 to 6 of ROADMAP §4.4)

What it does is SPEC §28.2 to §28.10, how it is built ARCHITECTURE §15.1 to
§15.5, §15.8 and §15.9. This is what
somebody who goes on with it needs besides.

## What exists

| | Where |
|---|---|
| The lock on the data folder | `ferry-daemon/src/lock.rs`, taken in `App::core()` and let go in `App::finish()` |
| The messages, the socket, the calling side | `ferry-wire` |
| The server, one command's call, the state of every sync | `ferry-daemon/src/{server,call,outbox,state}.rs` |
| The one difference between alone and in the daemon | `ferry-cli/src/caller.rs`, the trait `Caller` |
| Which of the two carries a command out | `run_typed` in `ferry-cli/src/main.rs` |
| What the commands in one daemon share (vaults, secrets, device) | `ferry-cli/src/within.rs` |
| The setup file: reading, writing, making it true | `ferry-config/src/{read,write,made}.rs`; `Keeper` in `lib.rs` ties them |
| The setup file in commands | `App::{follow_setup,changes_setup,record}` in `ferry-cli/src/app.rs` |
| The daemon following the file | `follow` in `ferry-cli/src/cmd/daemon.rs` |
| `ferry config …`, `ferry secrets …` | `ferry-cli/src/cmd/{config,secrets}.rs` |
| `ferry daemon …` | `ferry-cli/src/cmd/daemon.rs` |
| Starting at every login: launchd and systemd | `ferry-daemon/src/service.rs`; what is said and which program is started: `ferry-cli/src/install.rs` |
| The places for secrets | `ferry-cli/src/secrets.rs`, the Linux keyring in `keyring.rs` beside it |
| Starting what is due, sleep, the clock | `ferry-daemon/src/by_itself.rs` |
| Watching folders, looking at those that cannot be watched, disks that come and go | `ferry-daemon/src/folders.rs` |
| What differs by system: the watcher, power, Wi-Fi, Tailscale | `ferry-daemon/src/system.rs` |
| Reported paths, pauses, `why`, in the core | `ferry-ffi/src/by_itself.rs`, `ferry-engine/src/engine/one_path.rs` |
| `ferry status`, `why`, `pause`, `resume` | `ferry-cli/src/cmd/{status,why,pause,resume}.rs` |
| The screen: behaviour, forms, drawing | `ferry-tui/src/{app,form,view}.rs`; `link.rs` talks to the daemon |
| What the screen needs of the program around it | `ferry-cli/src/screen.rs` |
| Lines typed into the setup file, for the forms | `ferry config set`: `ferry-cli/src/cmd/config.rs`, `ferry-config/src/{typed,write}.rs` |

## Running and testing it

On Linux and in WSL2 it needs a C compiler, `pkg-config` and Rust by `rustup` (`rust-toolchain.toml`
says which); in WSL2 keep the checkout in the Linux home folder, not under `/mnt/c`. Then, from the
top of the checkout, without touching a setup of your own:

```
cargo build --manifest-path core/Cargo.toml -p ferry-cli     # core/target/debug/ferry
mkdir -p /tmp/f/home && cd /tmp/f/home
export HOME=/tmp/f/home FERRY_DATA_DIR=/tmp/f/data FERRY_SECRETS=file
<checkout>/core/target/debug/ferry                           # the screen; it offers to start the daemon
<checkout>/core/target/debug/ferry daemon stop               # afterwards
```

The commands for every day, and the tests:

```
ferry daemon start | status | log --follow | stop
make daemon-test       # the five crates: units, every command both ways, the daemon as processes
```

- `tests/through_daemon.rs` runs `cli.rs` and `repo.rs` a second time with a daemon. A test that
  uses `common::Bench` is run both ways by adding its file there.
- `tests/both_ways.rs` compares the output byte for byte. A new command must be among its steps.
- `tests/command_rules.rs` refuses what a command file may not use, and says what to use instead.
- `ferry-config`'s tests make generated edits and random damage; `tests/setup.rs` of `ferry-cli`
  does what a person does, with the built program.
- `tests/by_itself.rs` of `ferry-cli` is the daemon syncing by itself, as a process: a change to a
  server and how long it took, folders changed in the file, pauses over a restart.
- With `FERRY_DATA_DIR` the setup file is in that folder, so no test reaches a real one.
- To try a command against a data folder of your own: `FERRY_DATA_DIR=/tmp/x FERRY_SECRETS=file`.

A second user cannot be had in a test. By hand, in a Linux container on 2027-01-01: with the folder
and the socket opened to everybody, another user's connection and root's were both closed without a
word and noted in the log; root could not start a daemon (status 6).

## The screen (step 4)

To try it without touching anything of yours: `mkdir -p /tmp/f/home; HOME=/tmp/f/home
FERRY_DATA_DIR=/tmp/f/data FERRY_SECRETS=file ferry`, and `ferry daemon stop` with the same
variables afterwards.

- `ferry-tui/tests/pictures.rs` presses keys and compares whole screens at 80×24 and 200×60 with the
  files in `tests/pictures/`. After a wanted change, `FERRY_PICTURES=write` writes them anew: look at
  the difference before it is committed.
- `ferry-cli/tests/screen.rs` opens the built program in a real terminal, made by the system's `script`,
  and compares the forms with what the setup file means.
- A new action is one line in `App::own_actions`; a new setting is one field in `form.rs`.
- The place for taking a setup over from elsewhere (`ferry config import`) is the first page,
  `view.rs`, and the Settings tab. Neither has it yet.

## Unfinished, on purpose

- `keep_wsl_running` is checked and not followed: it waits for V-52.
- A Google Drive connection in the file names its account, and waits until that is signed in.
- A repository needs a name and an address for its commits. Without them its first run stops, and `ferry
  status` says so; your own `~/.gitconfig` is not read.
- **Nothing of it has run in WSL2 yet.** On Linux the screen has run in its tests only.
- Of the screen, these were not tried by hand: SMB, S3, Google Drive, cloning a repository, and a daemon
  of another version.
- `/mnt/c` in WSL2 is known by its kind of drive (`9p`), which is tested from a list of mounts and not
  yet in WSL2. The same goes for network drives: none was mounted in a test.
- The Wi-Fi name cannot be read on a Mac by a program without the permission for it. A sync with
  `only_on_networks` then waits.
- The other end is looked at every 15 minutes by a whole comparison, not by Drive's list of changes.
- In WSL2 without systemd `install` only says how to switch it on.
- `daemon stop` does not wait for a whole file, only for the piece under way: the core has no "stop
  after this file". With a large file most of it is copied again by the next run.
- A command line that is not UTF-8 is not supported, as before.
- Two different development builds with the same version are taken for the same version: a build
  outside `make` has no commit in its version. Restart the daemon after building.

## What surprised

- **A second process did not only disturb the first: it ended its run.** Starting the core closes
  every run that is still open in the database, as left behind by a killed process.
- **Dropping a handle of the core does not cancel its work.** Alone nobody noticed, because the
  process ended. In a daemon a command that is dropped must cancel, and wait: `App::ended`.
- **A queue that waits for room must not be given its last message by the task that empties it.**
  `Outbox::finish` never waits for that reason.
- **macOS answers `ENOTCONN` for the user at the other end** when that end has closed already.
- **Dropping the writing half of a split Unix stream closes that direction.** "Wait until the
  connection ends" ended too early until both halves were kept.
- **A daemon can be found a moment before it is ready to be stopped.** It listens for signals
  before it writes down where it is.
- **`toml_edit` drops a byte order mark and turns CRLF into LF.** The line ends are put back.
  Taking a table out also takes the comment above it, which may belong to something else:
  `keep_comments` moves it on.
- **A folder a command is typed in is known by its real name only**, while `HOME` may be a link (on a
  Mac, every temporary folder is behind one). `App::folder_path` goes back to the name by `HOME`, or
  the file would not say `~/`.
- **`update_sync` refuses a new first folder that is still one of the others.** Swapping two goes:
  take out, change, add.
- **On Linux, looking at a file is told like a change.** `notify` reports every opening, so the daemon
  read the setup file, was told of that, and read it again, with almost two processors busy. No test
  saw it; measuring an idle daemon did. `matters` in `ferry-config/src/watch.rs` leaves those out.
  Since then, in a container: no processor time in 20 seconds, 34 MB. Step 3 watches whole folders and
  will meet the same.
- **`ferry-config` does let go of two things**, which an earlier report denied: `remove_sync_target`
  for a folder no longer listed in a sync, `remove_location` for an unnamed folder nothing uses. No
  file is touched by either; a sync, a connection and a vault are only ever set aside.
- **The first start of a newly built program can take a Mac a minute**, while it checks it and the disk
  is busy. `start_daemon` in the tests waits for that before it starts to count.
- **A missing top folder was a failed run, and settled the change.** So a disk that came back was not
  synced until the next change. Its syncs now rest while it is away, and run once when it is back.
- **A run opens every folder it compares.** With `notify` 8 on Linux that alone can overflow the system's
  queue, which means "look at everything", which is the next run. Hence version 9, asked for changes only.
- **When the clocks go back, every daily sync was owed a second time.** `LocalTime` in
  `ferry-engine/src/schedule.rs` remembers the distance from UTC that was true before.

## Starting at every login (step 5)

To try on a Mac, as yourself and with your real home folder:

```
ferry daemon install            # says what it does, starts it, names folders that macOS keeps from it
ferry daemon status             # "started by this computer", and where secrets are
ferry daemon uninstall          # the setup and all files stay
```

Install a copy that stays where it is first (`make cli-install`): the path of the program goes into the
launch agent. What only a real Mac can show (V-51): a sync with a folder in Documents, before and after
allowing it under Privacy & Security, after a new build, and after logging out and in again.

- **Never `install` with a made-up `HOME`**, not even in a test. The file goes there, but the launchd it is
  given to is the real one. A test did that on 2027-01-02: the agent was taken out again at once. Since then
  `common::Bench` gives every `ferry` a `PATH` without the system's tools, and `tests/install.rs` puts
  scripts there that stand in for them.
- **With a real systemd**, in a container (Debian 13, systemd 257): installed, back at the next login; with
  lingering back after a restart of the container with nobody logged in, its secrets readable; killed, back
  after 30 s; stopped, it stays stopped; restarted over a new program behind the same link; uninstalled,
  nothing left. The container needs no `--privileged`: `--cgroupns=private --security-opt
  writable-cgroups=true --tmpfs /run --tmpfs /tmp`, and the `binfmt` units masked.
- **Places for secrets there**: `systemd` chosen with no keyring and with a locked one, `keyring` with an open
  one (GNOME's 48), moved between all three with the daemon running; locked, it is status 11 and says so.
  KDE's was not tried.
- **For the Windows PC**: `ferry daemon install` in WSL2 with systemd; is the daemon there after all terminals
  are closed, after `wsl --shutdown` and after Windows restarts (V-52)? Ubuntu 24.04 should choose `file`.
- **systemd counts a daemon that is just ending as running**, and a `start` in that moment does nothing. So
  `launch_service` asks again every second until one answers.

## Vaults, repositories and Google Drive (step 6)

| | Where |
|---|---|
| Vaults that are held open | `Vaults` and `Held` in `ferry-cli/src/within.rs`; starting what waited: `opened` in `ferry-daemon/src/by_itself.rs` |
| Times of a repository, due ones | `repo_when`, `set_repo_when`, `start_due_repos` in `ferry-ffi/src/git/{mod,run}.rs`, none of them exported to the apps |
| `[repository.NAME]` made true | `repository` in `ferry-config/src/made.rs` |
| Pasting the address back | `pasted_or_arrived` and `answer_in` in `ferry-cli/src/cmd/drive.rs` |
| A command that leaves the screen for the terminal | `Does::InTerminal` in `ferry-tui` |

Tests: `ferry-cli/tests/{by_itself,repo_by_itself,drive}.rs`. `drive.rs` uses the file `drive-stand-in` in
the data folder, which only a debug build looks at; the whole sign-in runs there, not against Google.

- **The command-line program had no Google Drive in it.** Its own list of features left `drive` out.
  A build of the whole workspace has every feature, so nothing showed it until a test of `ferry-cli`
  alone asked for a sign-in. It is in the list now.
- **A sync that came while `ls --skip-unreadable` had the vault waited until the next change.** Such a command
  has the vault to itself, and to the daemon it had been open all along, so nothing told the sync to go
  on. Found in a container, where the two met by chance. Every unlocking counts now.
- `ferry repo set --auto` is gone: `--when` takes what the file takes, several times included.
- **The question is not asked while the browser is waited for.** A question that nobody answers would hold
  the terminal after the sign-in is done, so Enter says "look whether it came".
- **To try V-54**: `FERRY_GOOGLE_CLIENT_ID=… FERRY_GOOGLE_CLIENT_SECRET=… ferry drive login` over SSH, the
  address opened on the computer one sits at, the address of the page that does not load pasted back.

## What people download (step 7)

`make cli-package`, `make cli-package-check STORES=1`, `make cli-formula-check`; the parts are in `scripts/cli/`, what
they do in ARCHITECTURE §12.5, the page for a person in `docs/guides/command-line.md`. **Nothing is published.**

- **Each package is asked for every kind of storage by name**, and syncs a folder to a real SSH, SMB, WebDAV and S3
  server. Packed without `drive` on purpose, it was refused three times over: by the list, by "built: false" and
  by the sign-in that did not begin.
- **mosh is not in it**: `ferry` opens no terminal on another computer. `terminal` in the setup file is for the apps.
- **For zsh, `ferry completions zsh` was of use only to `eval`.** As a file, which is what Homebrew makes of it,
  zsh never loaded it. It does now, and the first Tab answers.
- A first build of all four takes about 22 minutes with three jobs; 15 to 18 MB each.
- On a Mac the formula was tried once by hand, with a copy of Homebrew in a temporary folder whose check of Apple's
  tools was taken out: installed, ran, signature whole, removed. `brew test` did not run there, for want of an SDK.
- Linux for x86_64 is tried emulated, a Mac's x86_64 under Rosetta. No real computer of either was used.
- Before a release: set the repository's variable `RELEASE_CLI` to `true` (the jobs in `release.yml` are written and
  **have never run**), make the repository `homebrew-ferry`, and take "not available yet" out of `README.md` under
  "Getting Ferry" and out of the page.

## Joined with the release branch (2027-01-02)

| | Where |
|---|---|
| What goes over from `ferry.toml` | `ferry-config/src/carry.rs`; the commands in `ferry-cli/src/cmd/config/backup.rs`; the core's half in `docs/handoff/config-backup.md` |
| Folders that wait to be picked | `waits()` in `ferry-config/src/made.rs`; `ferry location pick` writes them into the file |
| The question about another way to the files | `files` in `ferry-cli/src/cmd/connection.rs`, `other_way` in `ferry-tui/src/app.rs`, the needs `other_way`, `host_key` and `folder` in `ferry-daemon/src/state.rs` |

Tests: `ferry-cli/tests/backup.rs`. The one about another way needs `make stores-up` and `eval "$(scripts/stores/env.sh)"`.

- **A cloned repository was forgotten when the setup file changed**, if it was cloned with `--into`. No file was
  touched. It is not in any release.
- **A run said "unsupported" where a person had to be asked**, so neither the daemon nor the phone's sync screen could
  offer the answer. Mended in the engine (`code_of`), in a commit of its own; it matters to 0.14.0 too.
- A first run of a sync that never ran here, and only copies, goes ahead after the answer. One that ran asks.
- Not tried: a backup from a real iPhone here, or one from here on a real iPhone. The tests use files of the same core.

## What the Windows PC found, and what became of it

`docs/handoff/linux-jobs.md`, Found 2 to 5 and 7, on 2027-01-02:

- **A run that is cut off goes on by itself** (Found 4). The engine counts it as owed to the on-change
  trigger; `run_changed` waits for the time (`left_alone_until`).
- **Files left over are tried again** (Found 2): `left_over_delay` in `ferry-engine/src/schedule.rs`.
- **The status tells of the same file failing twice** (Found 3): `failed_twice` in `state.rs`.
- **A lost server is "unreachable", a failing disk is `disk_error`** (Found 5): `unnamed` in
  `ferry-store/src/error.rs`, `blame` in the device store. Not tried with a real drive whose line is cut:
  `cifs` harmed the computer it was tried on. A link to a network drive that is dead already may be
  taken for a disk, because the link can no longer be followed.
- **Names Windows cannot use are left out on `/mnt/c`** (Found 7): `with_names_of_its_drive`. Tested from a
  list of mounts, **not yet in WSL2**. A Windows share mounted with `cifs`, or by a Mac, is not treated so.
- Seen on the way and not mended: a clock that is set back by less than a minute makes a change that is
  noted just then look older than the last run, and it waits for the next one. From reading.

## Files left under a hidden name, and what came of looking (2027-01-02)

Found by `make test-scenarios`; all in the engine, so they are for the phones
as well. Commits 68b68f29, 25a2a375 and fc0b2125, with nothing of the daemon's
in them. Taken to `master` alone, the first and the third meet in the field
notes of `SPEC.md` and in the lists of exports of `ferry-engine`.

- **A hidden copy stayed for a day.** A file on its way to another disk of the
  same store (the trash of a mounted drive) is copied and then deleted. When
  the store went away in between, the copy could not be removed, and nobody
  remembered its name. Since 41e916f4, so in 0.13.0 and 0.13.1 (the
  message of 68b68f29 says "in no release", which is wrong). Its name is now written
  down before the first byte (`hidden.rs`, in the table `meta`, so without a
  new migration). It was never the only copy: the original goes last.
- **Two devices on one drive** could write under one hidden name, when their
  runs had the same numbers; and the rule of 24 hours went by the date of the
  original, so one could remove what the other was writing. Both are in 0.13.0.
  The name now says when it was made.
- **A conflict copy whose own name a pattern leaves out** went to the first
  folder, against SPEC §6.14, unless the run was cut before. In 0.13.0 too;
  nothing was lost.

Not done: a location that is removed keeps its rows in `meta`, a few bytes.

**The five seeds that still failed**, all older than this branch, are settled and in the fixed list
(`ONCE_FAILED`), which every `cargo test` plays.

| Seed | What it was |
|---|---|
| 1798999935 (P7) | The check was wrong. A target's copy of a `.syncignore` no longer spoke, went to the trash, and the same words came back from another target; the check compared words. It compares files now |
| 1798992744 (P9) | The check was wrong. No deletion was carried over: a rule replaced a file, whose old version is in the trash, and the check counted that. It counts deletions by name now, and still finds a guard that is switched off |
| 1798887087, 1799001240 (P3) | The engine was wrong, since 0.6.0: a folder removed as `Docs` stayed in the kept listing as `docs`. A run could say "done" with it. Only with a change feed on a store that ignores case |
| 1798998720 (P3) | The engine was wrong, since 0.6.0: a folder that goes with its last file stayed in the kept listing. Only with a change feed on a store without empty folders |

**Answers that are lost** (`engine/sure.rs`, `Cut::Lost` in the scenarios). One history is played
with `FERRY_SCENARIO_CUT=lost:<side>:<write|rename|delete|copy|createdir>:<n>:<silence|refusal|damage>:<once|lasting>`.
Every place that undoes something after an error was read:

| Place | What came of it |
|---|---|
| `apply.rs`: `to_trash`, `copy_to_trash`, `carry_file`, `rename` (conflict copies) | Mended: a file in the trash that no list had, 50 copies, conflict copies made twice |
| `prepare.rs`: `resume_move` and what the last run left | Mended: a name that was filled again since is not the original any more |
| `skip.rs`: `put_text` and its `aside` | Mended: it reads back what is there, and puts the old one back |
| `ferry-ops/transfer.rs`: `move_into_place` | It looked already. Mended for a store that answers "not found" to its own second request; a copy that meets itself is kept once |
| `ferry-ops/browse.rs`: a backup beside a file that has its name | Right: what is deleted there is what the user asked to replace |
| `queue/copy.rs`: the end of a move | Right: it looks at the copy before it deletes the original |
| `handoff.rs`, `ferry-vault/staging.rs` | Right: nothing is deleted after an error that is not shown to be elsewhere |

Known, and not mended: on a store with neither whole writes nor a rename, a file that another
program puts under a name in the instant after Ferry freed it can be taken for Ferry's own broken
write. No store Ferry has is like that.

**Tests and the system's own tools.** `ferry_daemon::tools::tool` is the one
door to `launchctl`, `systemctl`, `loginctl`, `systemd-creds` and `security`.
In a debug build `FERRY_TEST_TOOLS` names a folder that stands in for them, and
the Linux keyring is then not asked at all. A test that starts `ferry` without
`common::Bench` has to set it.

## What step 3 measured

On a Mac, 2027-01-01, a development build, one sync of two folders on this computer, 400 files in 800
subfolders. Idle for two minutes: about 0.01 s of processor time; 9 MB resident, 32 MB soon after the
first run. `ferry status --short` took 0.01 s. A new file reached a second disk in 5.2 to 5.5 s, five
of which are the wait for quiet. The disk was taken out by force: one failed run, then waiting; within
a minute of its return one run, and nothing was deleted. To a local WebDAV server the test asks for
under ten seconds. Real sleep, a real network drive and a full Linux watch limit were not tried; tests
use stand-ins for them.

Again on the merge with 0.13.0, the same folders: on the Mac 0.01 s of processor time in two minutes,
19 MB resident. In a Linux container (arm64, a development build without debug information): 0.05 s in
two minutes, 46 MB resident. **A release build there: 27 MB**, 17 of them the program itself, with 10
threads; two arenas for glibc's allocator instead of its usual number save nothing. A
new file was in the other folder after 5.5 s. The first run of 400 files
used to be followed by one more that found nothing to do: more than 400 names told at once were taken
as "anything may have changed". It is 20,000 now. **Into a vault that second run
stays**: the names in its folder are encrypted, so a change there says only that something changed,
and whether the run itself made it is known by comparing. It ends there, since it writes nothing. To build it there with 7 GB of memory, two jobs and
`CARGO_PROFILE_DEV_DEBUG=0` are needed, or the linker is killed.
