# Handoff: a computer over SSH (files, terminal, mosh)

Begun 2027-01-01 by the supervisor on the Mac. The owner: "implement all of them fully", mosh included. What is wanted:
ROADMAP §4.7. This page is the design the parts are built to, so that they can be built at the same time. Where the code and this
page disagree, correct the page in the same commit.

## What was tried first, 2027-01-01

`russh` 0.67.1 and `russh-sftp` 4.0.0 (Apache-2.0), against OpenSSH in a container:

- Both compile for iPhone and for Android (arm64) with the features `aws-lc-rs`, `cipher-aes-ctr`, `cipher-aes-gcm`, `kex-dh`,
  `kex-ecdh`, `kex-mlkem`, `key-ecdsa`, `key-rsa`, `key-encryption`. Every licence they bring is already allowed.
- A wrong password is refused, the right one taken. 128 MB with 32 requests under way: 84 MB/s read, 54 MB/s written, on loopback.
- OpenSSH's `rename` refuses an existing name (status `Failure`, with no reason given); `posix-rename@openssh.com` replaces it.
- OpenSSH offers `statvfs`, `fsync`, `limits` (261,120 bytes for a read or a write), `copy-data`, `hardlink`, `lsetstat`. None may be assumed.

## The parts

| Part | Where | Branch |
|---|---|---|
| Store, connection, keys, terminal channel, the API to the apps, CLI, containers | `ferry-store/src/backend/ssh/`, `ferry-ffi`, `ferry-cli`, `scripts/stores/` | `ssh` |
| mosh: study, then a client | a crate of its own, `ferry-mosh` | `ssh-mosh` |
| Forms, key screens and terminal on iPhone and iPad | `apple/` | `ssh-ios` |
| The same on Android | `android/` | the Windows machine |

## Decisions

1. **One kind of connection, `Ssh`,** called "Computer over SSH" in the apps. It has files (SFTP), a terminal, and mosh.
2. **One connection to the computer** carries every location on it and its terminals, as an all-shares SMB connection does
   (`registry.rs`). It is made on first use, shared, and made again when it is lost.
3. **Where paths begin:** the home folder (the default), or the whole computer (`/`), or a folder that is named. Changing it is refused while a
   sync or a vault uses the connection, for the reason SMB's share has (`connection.ssh.folder.in-use`).
4. **Signing in:** a password, which also answers a server's keyboard-interactive question when it asks for one thing only; or a private key.
   An imported key is read in the forms OpenSSH, PKCS#8 and PEM; its passphrase is asked for once, and the key is then kept without it, in the
   platform's secret store, as a password is (SPEC §25). Ferry makes Ed25519 keys. The public half is not secret, stands in the settings,
   and can be copied at any time. One secret for a connection: the password or the key. Neither is ever returned or logged.
5. **Whose computer it is:** nothing is sent, no user name and no password, before the person has accepted the server's key. The accepted key stands in the
   settings. No key accepted: `store.ssh.host-key.unknown`. Another key than the accepted one: `store.ssh.host-key.changed`, kind `Auth`, never
   retried, and everything stops until the person decides. The apps show both fingerprints, `SHA256:…` as `ssh` shows them.
   A server with keys of several types is asked for the accepted type first, so a new type beside the old one is no change.
6. **Abilities are asked for, never assumed.** Writes go to a temporary name beside the file and are renamed into place: with
   `posix-rename` where offered. Without it a replacement cannot be atomic, and the store says so. A new name is taken with the plain rename, which refuses an
   existing one. Reads and writes keep several requests under way, sized by `limits`.
7. **Links** are reported, not followed (SPEC §6). Times are whole seconds. Free room by `statvfs`. Copying on the server by `copy-data`.
   No lasting number for a file, and no feed of changes.
8. **Names that are not UTF-8** are left out of a listing and counted, never guessed at and never written to.

## What the apps get

Names are fixed here; the Rust documentation in the code is the full text. Everything is additive.

```
ConnectionKind::Ssh
ConnectionSettings::Ssh { ssh: SshSettings }
SshSettings { host, away_host?, port = 22, user, sign_in: SshSignIn, public_key?, host_key?, folder?, mosh: bool = false }
SshSignIn { Password, Key }
SshHostKey { key, kind, fingerprint }          // key goes into SshSettings.host_key
SshKey { private_key, public_key, fingerprint, kind }   // private_key goes into ConnectionDraft.secret and nowhere else

ssh_host_key(host, port) -> SshHostKey          // contacts the server, signs in to nothing
ssh_make_key(comment) -> SshKey
ssh_read_key(text, passphrase?) -> SshKey        // connection.ssh.key.passphrase, .key.wrong-passphrase, .key.unreadable

Core::terminal_support(connection_id) -> TerminalSupport { shell, mosh }
Core::open_terminal(connection_id, folder?, TerminalSize { columns, rows }) -> TerminalSession
TerminalSession: next_output() -> bytes? (waits; none when it has ended), send(bytes), resize(size), end(),
                 state() -> TerminalState { Connecting, Open, Waiting { since_ms }, Ended { exit_status?, error? } }, over_mosh(),
                 next_state(known) -> TerminalState,  // waits until it is another than `known`
                 not_over_mosh() -> code?,            // why SSH carries it although mosh was wanted
                 next_clipboard() -> text?,           // waits; what a program there wants on the clipboard, mosh only
                 network_changed()                    // the app came back to the front
ssh_fingerprint(public_key) -> text?                  // of an accepted key, to show beside a changed one
```

- `folder` is a path of the connection, as Browse has it. The shell starts there; a name can hold anything, so it is quoted in one place, with tests.
- **What is typed or shown is never logged, kept, or put in an error.**
- `end()`, not `close()`: UniFFI gives every object in Kotlin a `close()` of its own, which lets go of the object. Letting go of a session ends it too.
- `open_terminal` comes back at once in `Connecting`. A connection that cannot be made ends the session, and `Ended` carries the error.
- `TerminalSupport.mosh` says that the computer has `mosh-server`, **whatever the switch `SshSettings.mosh` is**, so that the app can offer mosh while it
  is off. Whether UDP gets through shows only when a session is opened.
- `not_over_mosh()` is `terminal.mosh.missing`, `.no-utf8`, `.no-answer` or `.failed`, each with words from `error_words`. It is known once the state is
  `Open`. Say it once and quietly: the terminal works, over SSH, and it is no error.
- **The clipboard.** Over mosh a program's wish never is among the bytes; it comes from `next_clipboard()`. Over SSH it is among them (`OSC 52`), and the
  app's terminal view must not act on it by itself.
- Call `network_changed()` on each open session when the app comes to the front. `Core::report_environment` with another kind of network does it by itself;
  from one Wi-Fi to another is not another kind, so call it then too.
- `Waiting` is mosh's: no word from the computer lately, and the session goes on. Plain SSH ends instead.
- Output has a limit: an app that does not read makes the server wait, and memory does not grow.

## mosh: written by us, and how

**Nobody who works on it, agents included, reads the source of mosh or of a client made from it,** nor writes down what they may
remember of it. Allowed: the published paper, the manual pages, the RFCs, and what an unchanged `mosh-server` sends to a session of our own, whose
key we have. Everything learned is written in `docs/handoff/ssh-mosh.md` with how it was learned.

`ferry-mosh` knows nothing of SSH or of files: it is given an address, a port, a key and a socket, and gives bytes for a terminal. `ferry-ffi` starts
`mosh-server` over the SSH connection and hands it over. When there is no `mosh-server`, or its UDP port does not answer, Ferry uses SSH and says so once.

## What exists, 2027-01-01

The core, on the branch `ssh`: the store, the keys, signing in, the connection test, terminals over SSH and over mosh, and the command line. What it does is
SPEC §8.12, how it is built ARCHITECTURE §7.10. No app is in this part.

**Running it.** `make stores-up`, then `make test-ssh`: the store, a sync, and the API with its terminals. `make ssh-test` needs no server: it has a computer of
its own that dies at every request in turn. `make test-mosh` is the mosh client alone (six minutes). By hand:
`ferry connection add --kind ssh --host … --user …` shows the computer's fingerprint and saves nothing; the same with `--host-key SHA256:…` saves it.

**Measured** on an M4 Pro against OpenSSH in a container, loopback, debug build: 128 MiB written in 0.9 s, read in 1.3 s, copied by the computer in
0.4 s; 10,000 files listed in 46 ms, the first after 2 ms; a first sync of 506 files (20 MB) in 1.0 to 3.2 s over several runs, and a run with nothing to do in
30 to 54 ms. A sync whose connection is cut gives up after about 38 s of trying again. A real network was not measured.

**Surprises** are in SPEC §27. One more: `mosh-server` starts its program before the client has come, and the probe of widths reads the terminal. Text typed while
connecting would be taken for the terminal's answer, so it is held back for 0.7 s after mosh's first answer.

**Not done, or not tried:**

- A phone, a mobile network, an app in the background, IPv6, and any server but OpenSSH 10 on Alpine: no NAS, no Dropbear, no Windows, no Mac.
- Certificates, a jump host, an SSH agent, forwarding, and a sign-in that asks for two things.
- Moving something to another disk of the same computer is refused with a plain reason. The queue does not copy and delete instead.
- Mosh's status of the shell at its end is not known, and a session does not go on after the app was ended.
