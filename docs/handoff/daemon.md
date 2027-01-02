# Handoff: the daemon (steps 1 to 3 of ROADMAP §4.4)

What it does is SPEC §28.2 to §28.4, §28.6 and §28.8, how it is built ARCHITECTURE §15.1 to §15.5 and
§15.8. This is what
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
| Starting what is due, sleep, the clock | `ferry-daemon/src/by_itself.rs` |
| Watching folders, looking at those that cannot be watched, disks that come and go | `ferry-daemon/src/folders.rs` |
| What differs by system: the watcher, power, Wi-Fi, Tailscale | `ferry-daemon/src/system.rs` |
| Reported paths, pauses, `why`, in the core | `ferry-ffi/src/by_itself.rs`, `ferry-engine/src/engine/one_path.rs` |
| `ferry status`, `why`, `pause`, `resume` | `ferry-cli/src/cmd/{status,why,pause,resume}.rs` |

## Running and testing it

```
ferry daemon start | status | log --follow | stop
make daemon-test       # the four crates: units, every command both ways, the daemon as processes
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

## For the screen (step 4)

`ferry_wire::connect(socket, version)`, then `Connection::watch()` and `Watching::next()`: each
answer is the whole `State`. `SyncState` has the standing, the last and next run, the progress of a
run, and `needs`: what needs a person, in words, with the command for it. It also has `paused`, and
`folders`: what to say about a folder that is not watched. Connections, vaults,
repositories and history are not in it yet, and `browse` is not built: both belong to step 4.

## Unfinished, on purpose

- `[repository.…]` and `keep_wsl_running` are checked and not followed (steps 6 and 5).
- `ferry config export` and `import`, `ferry secrets move`, and the keyrings of Linux are not built.
- A Google Drive connection in the file names its account, and waits until that is signed in.
- No repository syncs by itself (step 6).
- A vault opens for a run by itself only after `ferry vault unlock <vault> --keep --unattended`. The setup
  file's `unlock = "stored"` keeps the password and does not set the second, and a vault opened by hand
  locks when the last command ends and no sync runs (both step 6). Otherwise a sync with a vault waits,
  and `ferry status` says which command to give.
- **Step 3 has not run on Linux yet**: neither its tests nor the cost of an idle daemon there.
- `/mnt/c` in WSL2 is known by its kind of drive (`9p`), which is tested from a list of mounts and not
  yet in WSL2. The same goes for network drives: none was mounted in a test.
- The Wi-Fi name cannot be read on a Mac by a program without the permission for it. A sync with
  `only_on_networks` then waits.
- The other end is looked at every 15 minutes by a whole comparison, not by Drive's list of changes.
- `install` and `uninstall` fail with status 8 and name step 5.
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

## What step 3 measured

On a Mac, 2027-01-01, a development build, one sync of two folders on this computer, 400 files in 800
subfolders. Idle for two minutes: about 0.01 s of processor time; 9 MB resident, 32 MB soon after the
first run. `ferry status --short` took 0.01 s. A new file reached a second disk in 5.2 to 5.5 s, five
of which are the wait for quiet. The disk was taken out by force: one failed run, then waiting; within
a minute of its return one run, and nothing was deleted. To a local WebDAV server the test asks for
under ten seconds. Real sleep, a real network drive and a full Linux watch limit were not tried; tests
use stand-ins for them.
