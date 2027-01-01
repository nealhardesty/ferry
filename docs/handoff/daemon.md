# Handoff: the daemon (steps 1 and 2 of ROADMAP §4.4, "One owner" and "The setup file")

What it does is SPEC §28.2 to §28.4, how it is built ARCHITECTURE §15.1 to §15.4. This is what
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
- With `FERRY_DATA_DIR` the setup file is in that folder, so no test reaches a real one.
- To try a command against a data folder of your own: `FERRY_DATA_DIR=/tmp/x FERRY_SECRETS=file`.

A second user cannot be had in a test. By hand, in a Linux container on 2027-01-01: with the folder
and the socket opened to everybody, another user's connection and root's were both closed without a
word and noted in the log; root could not start a daemon (status 6).

## For the screen (step 4)

`ferry_wire::connect(socket, version)`, then `Connection::watch()` and `Watching::next()`: each
answer is the whole `State`. `SyncState` has the standing, the last and next run, the progress of a
run, and `needs`: what needs a person, in words, with the command for it. Connections, vaults,
repositories and history are not in it yet, and `browse` is not built: both belong to step 4.

## Unfinished, on purpose

- `[repository.…]` and `keep_wsl_running` are checked and not followed (steps 6 and 5).
- `ferry config export` and `import`, `ferry secrets move`, and the keyrings of Linux are not built.
- `ferry status` is step 3; until then `ferry daemon status` and `ferry config check` say what is
  wrong with the file and what waits.
- A Google Drive connection in the file names its account, and waits until that is signed in.
- The daemon starts nothing by itself. Schedules and watching are step 3.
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
