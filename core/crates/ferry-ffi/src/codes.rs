//! The stable table of codes, and words for each (ARCHITECTURE §5.1.1).
//!
//! A failure crosses the boundary as a kind and a code. The kind is what
//! the app acts on. The code is what it shows under Details, and what an
//! item of a run or a transfer keeps as the reason it failed: a short
//! string in a database row, not a sentence.
//!
//! **A code alone is not something to show a person**, and the apps were
//! left to invent words for each. The decision here: the codes are a
//! closed, documented table, and the core supplies plain English for every
//! one of them through [`error_words`]. The words are a fallback and a
//! reference, not the interface: an app that has its own, translated
//! string for a code uses it, and asks the core only for a code it has no
//! string for, so that no row ever shows a bare code. Records that carry
//! an item's failure carry the words too (`RunItemRecord::error_message`).
//!
//! Why not store a message with every failed item: the message a library
//! gives is for the log (SPEC §22.4), is not translated, and can name
//! things a row should not; and one run can fail ten thousand items the
//! same way. A code is a few bytes and reads the same in every language.
//!
//! Adding a code means adding it to this table: the tests fail otherwise,
//! for every kind and reason a store can raise.

/// Where a code is met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    /// An error kind (ARCHITECTURE §5.1). The first part of every store
    /// code, and the whole `error_code` of a sync item that failed.
    Kind,
    /// A finer reason after a kind: `conflict.already_exists`.
    Reason,
    /// Why a sync item failed or was skipped, or why a file cannot be
    /// synced (SPEC §6.5): `RunItemRecord::error_code`, `SyncIssue::code`.
    Item,
    /// A code that stands whole, whatever raised it.
    Whole,
}

/// One row of the table.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Code {
    pub(crate) code: &'static str,
    pub(crate) family: Family,
    pub(crate) words: &'static str,
}

const fn row(code: &'static str, family: Family, words: &'static str) -> Code {
    Code {
        code,
        family,
        words,
    }
}

/// The code of a server certificate this device does not trust, whatever
/// kind of store met it and through whichever crate it came. The app
/// answers it by showing the certificate and offering to trust it
/// (SPEC §8.7): `fetch_certificate`, then the connection's
/// `pinned_certificate`.
pub const TLS_UNTRUSTED: &str = "store.tls.untrusted";

/// A host reached only over Tailscale, with Tailscale reported off
/// (SPEC §8.8). The app shows "Tailscale is off" and a button that opens
/// Tailscale.
pub(crate) const TAILSCALE_OFF: &str = "store.unreachable.tailscale_off";

/// A device folder from a backup that was not picked on this device yet
/// (SPEC §13). The app answers it with the button that picks it:
/// `Core::pick_location_folder`.
pub(crate) const FOLDER_NOT_PICKED: &str = "store.unreachable.folder_not_picked";

/// Every code an item, a transfer or a store error can carry.
pub(crate) const CODES: &[Code] = &[
    // The kinds.
    row(
        "auth",
        Family::Kind,
        "The sign-in was refused or has expired.",
    ),
    row(
        "unreachable",
        Family::Kind,
        "The server could not be reached.",
    ),
    row("not_found", Family::Kind, "It is no longer there."),
    row("permission", Family::Kind, "Access was refused."),
    row(
        "conflict",
        Family::Kind,
        "It changed while Ferry was working on it.",
    ),
    row("unsupported", Family::Kind, "This storage cannot do that."),
    row("corrupt", Family::Kind, "The data did not pass its check."),
    row(
        "quota",
        Family::Kind,
        "The storage is full or is limiting requests.",
    ),
    row("locked", Family::Kind, "It is locked."),
    row("cancelled", Family::Kind, "It was canceled."),
    row("internal", Family::Kind, "Ferry made a mistake."),
    // The reasons.
    row(
        "not_a_folder",
        Family::Reason,
        "Something that is not a folder has that name.",
    ),
    row("is_a_folder", Family::Reason, "A folder has that name."),
    row(
        "folder_not_empty",
        Family::Reason,
        "The folder is not empty.",
    ),
    row(
        "already_exists",
        Family::Reason,
        "Something with that name is already there.",
    ),
    row(
        "version_mismatch",
        Family::Reason,
        "It changed since it was last read.",
    ),
    row(
        "size_mismatch",
        Family::Reason,
        "The transfer ended with the wrong number of bytes.",
    ),
    row("invalid_path", Family::Reason, "That is not a usable path."),
    row(
        "missing_ability",
        Family::Reason,
        "This storage cannot do that.",
    ),
    row(
        "is_a_link",
        Family::Reason,
        "Links are not followed or copied.",
    ),
    row(
        "another_disk",
        Family::Reason,
        "That is on another disk. Move it instead.",
    ),
    row("timeout", Family::Reason, "The server stopped answering."),
    row(
        "disk_error",
        Family::Reason,
        "The disk could not read or write it.",
    ),
    row(
        "not_restartable",
        Family::Reason,
        "The transfer failed and could not be repeated.",
    ),
    row(
        "injected",
        Family::Reason,
        "A failure made on purpose by a test.",
    ),
    row(
        "untrusted_certificate",
        Family::Reason,
        "The server's certificate is not trusted.",
    ),
    row("tailscale_off", Family::Reason, "Tailscale is off."),
    row(
        "folder_not_picked",
        Family::Reason,
        "This folder came from a backup. Pick it on this device first.",
    ),
    row(
        "share_level",
        Family::Reason,
        "Only shares are here. Open a share first.",
    ),
    row(
        "shares_not_listed",
        Family::Reason,
        "The server does not list its shares for this account. Name one share in the connection.",
    ),
    row(
        "host_key_unknown",
        Family::Reason,
        "Nobody has accepted this computer's key yet.",
    ),
    row(
        "host_key_changed",
        Family::Reason,
        "This computer shows another key than the one you accepted.",
    ),
    row(
        "sign_in_method",
        Family::Reason,
        "This computer does not take that way of signing in.",
    ),
    row(
        "sign_in_more",
        Family::Reason,
        "This computer asks for more than one thing to sign in.",
    ),
    row(
        "no_shell",
        Family::Reason,
        "This computer allows files only, and no terminal.",
    ),
    row(
        "no_files",
        Family::Reason,
        "This computer gives no way to its files.",
    ),
    row(
        "files_another_way",
        Family::Reason,
        "This computer no longer gives its files as before. Another way may show other folders.",
    ),
    row(
        "files_failed",
        Family::Reason,
        "This computer's SFTP did not start.",
    ),
    row(
        "no_common_encryption",
        Family::Reason,
        "Ferry and this computer have no way of encrypting in common.",
    ),
    row("too_large", Family::Reason, "It is too large for this."),
    row(
        "names_not_kept",
        Family::Reason,
        "The app closed before this could finish, and names inside a vault are not written down.",
    ),
    row(
        "led_elsewhere",
        Family::Whole,
        "The connection or folder it was for was changed, so it was stopped.",
    ),
    row(
        "name_forbidden_character",
        Family::Reason,
        "The name has a character this storage cannot hold.",
    ),
    row(
        "name_control_character",
        Family::Reason,
        "The name has a control character.",
    ),
    row(
        "name_trailing_dot",
        Family::Reason,
        "The name ends with a dot, which this storage cannot hold.",
    ),
    row(
        "name_trailing_space",
        Family::Reason,
        "The name ends with a space, which this storage cannot hold.",
    ),
    row(
        "name_reserved",
        Family::Reason,
        "The name is reserved on this storage.",
    ),
    row(
        "name_too_long",
        Family::Reason,
        "The name is too long for this storage.",
    ),
    row(
        "path_too_long",
        Family::Reason,
        "The path is too long for this storage.",
    ),
    // Sync items and issues.
    row(
        "changed",
        Family::Item,
        "It changed while the sync was running. The next run takes it.",
    ),
    row(
        "skipping_unreadable",
        Family::Reason,
        "The vault is unlocked skipping damaged files, and a sync would take a skipped file for a deleted one. Lock it and unlock it without skipping, and the sync runs.",
    ),
    row(
        "trash_failed",
        Family::Item,
        "The old version could not be moved to the trash, so nothing was removed.",
    ),
    row(
        "not_empty",
        Family::Item,
        "The folder still has files in it, so it was left.",
    ),
    row(
        "unsynced_changes",
        Family::Item,
        "It has changes that are not synced yet, so it was left.",
    ),
    row("link", Family::Item, "Links are not synced."),
    row("read_only", Family::Item, "The file is read-only here."),
    row(
        "duplicate_name",
        Family::Item,
        "Two names here differ only by case or accents, which the other folder cannot tell apart.",
    ),
    row(
        "damaged",
        Family::Item,
        "The file is damaged and cannot be read, so it was left as it is. Delete it, or put a good copy in its place.",
    ),
    row("skipped", Family::Item, "It was skipped."),
    row(
        "ignore_unreadable",
        Family::Item,
        "This .syncignore file cannot be read, so its folder was left alone. Correct the file or delete it.",
    ),
    // Whole codes.
    row(
        TLS_UNTRUSTED,
        Family::Whole,
        "The server's certificate is not trusted. Look at it, and trust it if it is yours.",
    ),
    row(
        crate::folders::FERRY_OWN,
        Family::Whole,
        "This is one of Ferry's own files for a sync of this folder.",
    ),
    row(
        crate::folders::LOCATION_HIDDEN,
        Family::Whole,
        "This folder belongs to a sync. Change or remove the sync instead.",
    ),
    row(
        "cloud.not-uploaded",
        Family::Whole,
        "iCloud does not have this version yet, so the copy on this device is the only one.",
    ),
    // Skipping a folder with a file in it (SPEC §6.15).
    row(
        "sync.skip.read-only",
        Family::Whole,
        "The folder cannot be written to, so no .syncignore file can be put in it or taken away.",
    ),
    row(
        "sync.skip.unreadable",
        Family::Whole,
        "The folder has a .syncignore file that cannot be read. Correct the file or delete it.",
    ),
    row(
        "sync.skip.top",
        Family::Whole,
        "The top folder of a sync cannot be skipped. Switch the sync off instead.",
    ),
    row(
        "sync.skip.not-a-folder",
        Family::Whole,
        "Only a folder can be skipped with a .syncignore file.",
    ),
    row(
        "sync.skip.not-skipped",
        Family::Whole,
        "The folder is synced, so its copies were not removed.",
    ),
    // What a sync waits for (SPEC §16.3, §5.7).
    row("offline", Family::Whole, "Waiting for a network."),
    row("not_on_wifi", Family::Whole, "Waiting for Wi-Fi."),
    row(
        "wrong_wifi",
        Family::Whole,
        "Waiting for one of its Wi-Fi networks.",
    ),
    row("not_charging", Family::Whole, "Waiting for power."),
    row("no_tailscale", Family::Whole, "Waiting for Tailscale."),
    row(
        "low_power",
        Family::Whole,
        "Waiting for Low Power Mode to end.",
    ),
    row(
        "out_of_time",
        Family::Whole,
        "Paused when the system's time ran out. It continues the next time it runs.",
    ),
    row(
        "needs_approval",
        Family::Whole,
        "It needs approval: a safety check stopped it before anything changed. Review the changes.",
    ),
    // Why a run stopped to ask (SPEC §6.9): the codes of `SyncGuard`,
    // which a stopped run's detail and an unattended run's reason carry.
    row(
        "first_run_conflicts",
        Family::Whole,
        "Its first run found files that are different in the two folders. Review the changes.",
    ),
    row(
        "unrelated_folders",
        Family::Whole,
        "Its two folders have no file in common, and its first run would merge them. Review the changes.",
    ),
    row(
        "first_run",
        Family::Whole,
        "This sync reviews its first run. Review the changes.",
    ),
    row(
        "needs_preview",
        Family::Whole,
        "The sync changed since it last ran. Review the changes.",
    ),
    row(
        "too_many_deletes",
        Family::Whole,
        "It would remove or replace more files than this sync allows without asking.",
    ),
    row(
        "empty_side",
        Family::Whole,
        "A folder that held files is now empty. It may not be the folder it was.",
    ),
    row(
        "identity",
        Family::Whole,
        "A folder is not the one this sync last saw.",
    ),
    row(
        "no_space",
        Family::Whole,
        "There is not enough free space for what it would copy.",
    ),
    row(
        "foreground_only",
        Family::Whole,
        "This sync runs only while Ferry is open.",
    ),
    row(
        "handed_over",
        Family::Whole,
        "The system is transferring its files.",
    ),
    row(
        "transfers.system.busy",
        Family::Whole,
        "The system is still transferring this sync's files and could not be stopped. Try again shortly.",
    ),
    row(
        "retry_later",
        Family::Whole,
        "It will be tried again shortly.",
    ),
    // Repositories and GitHub (SPEC §11).
    row(
        "git.auth",
        Family::Whole,
        "The server did not accept the sign-in. Sign in again, or check the token.",
    ),
    row(
        "git.busy",
        Family::Whole,
        "Another program is using this repository. Try again shortly.",
    ),
    row(
        "git.names.same",
        Family::Whole,
        "Two names in this repository differ only in upper and lower case, and this device can keep only one of them. Change it on a computer.",
    ),
    row(
        "git.remote.other",
        Family::Whole,
        "This branch belongs to another server than the one Ferry syncs with. Switch to another branch.",
    ),
    row(
        "git.remote.missing",
        Family::Whole,
        "This repository has no server to sync with.",
    ),
    row(
        "git.remote.ssh",
        Family::Whole,
        "The server's address is for SSH. Ferry works with addresses that begin with https://.",
    ),
    row(
        "git.remote.invalid",
        Family::Whole,
        "That is not an address Ferry can use. It must begin with https://.",
    ),
    row(
        "git.remote.not-found",
        Family::Whole,
        "There is no such repository, or this sign-in may not see it.",
    ),
    row(
        "git.remote.refused",
        Family::Whole,
        "The server refused the request.",
    ),
    row(
        "git.remote.rewritten",
        Family::Whole,
        "The history on the server was replaced. Your commits are safe here and were not pushed.",
    ),
    row(
        "git.remote.odd-answer",
        Family::Whole,
        "The server's answer was not what a git server sends.",
    ),
    row(
        "git.redirect",
        Family::Whole,
        "The server sent Ferry to a different server. Use that server's address instead.",
    ),
    row(
        "git.clone.exists",
        Family::Whole,
        "Something with that name is already there.",
    ),
    row(
        "git.repo.exists",
        Family::Whole,
        "Ferry already has this repository.",
    ),
    row(
        "git.repo.missing",
        Family::Whole,
        "The repository's folder is not there.",
    ),
    row(
        "git.open.not-a-repository",
        Family::Whole,
        "This folder is not a git repository.",
    ),
    row(
        "git.open.unsupported",
        Family::Whole,
        "This repository uses a feature of git that Ferry does not support.",
    ),
    row(
        "git.state.merge",
        Family::Whole,
        "A merge was left unfinished by another app. Finish it there first.",
    ),
    row(
        "git.state.rebase",
        Family::Whole,
        "A rebase was left unfinished by another app. Finish it there first.",
    ),
    row(
        "git.state.other",
        Family::Whole,
        "Another app left something unfinished in this repository. Finish it there first.",
    ),
    row(
        "git.state.detached",
        Family::Whole,
        "The repository is on a commit and not on a branch. Switch to a branch first.",
    ),
    row(
        "git.state.conflicts",
        Family::Whole,
        "Files in this repository are still in conflict. Settle them first.",
    ),
    row(
        "git.conflict",
        Family::Whole,
        "You and someone else changed the same files. Nothing was pushed, and your commits are safe.",
    ),
    row(
        "git.conflict.merges",
        Family::Whole,
        "Your commits hold a merge, which cannot be moved on top of the server's. Nothing was pushed.",
    ),
    row(
        "git.switch.changes",
        Family::Whole,
        "A changed file is in the way. Commit or discard it first.",
    ),
    row(
        "git.pull.changes",
        Family::Whole,
        "A changed file is in the way. Commit or discard it first.",
    ),
    row(
        "git.pull.diverged",
        Family::Whole,
        "Both you and the server have new commits.",
    ),
    row(
        "git.push.behind",
        Family::Whole,
        "The server has commits you do not have yet. Sync first.",
    ),
    row(
        "git.push.rejected",
        Family::Whole,
        "The server did not accept the push. The branch may be protected.",
    ),
    row(
        "git.push.workflow",
        Family::Whole,
        "GitHub does not let this sign-in change workflow files. Use a token that allows it.",
    ),
    row(
        "git.upstream.gone",
        Family::Whole,
        "This branch is no longer on the server. Push it to put it back, or switch to another.",
    ),
    row(
        "git.remote.emptied",
        Family::Whole,
        "The server no longer has any branch of this repository. Nothing was sent back, in case the history was removed on purpose.",
    ),
    row(
        "git.branch.exists",
        Family::Whole,
        "There is already a branch with that name.",
    ),
    row(
        "git.branch.invalid",
        Family::Whole,
        "That name cannot be used for a branch.",
    ),
    row(
        "git.branch.missing",
        Family::Whole,
        "There is no such branch or commit.",
    ),
    row(
        "git.clone.name",
        Family::Whole,
        "That name cannot be used for a folder.",
    ),
    row(
        "git.place",
        Family::Whole,
        "A repository has to be in a folder on this device.",
    ),
    row(
        "git.commit.too-large",
        Family::Whole,
        "A file is over 100 MB, and GitHub accepts nothing larger. Ignore it or move it out of the repository, then sync again.",
    ),
    row(
        "git.commit.nothing",
        Family::Whole,
        "There is nothing to commit.",
    ),
    row(
        "git.commit.message",
        Family::Whole,
        "A commit needs a message.",
    ),
    row(
        "git.commit.lfs",
        Family::Whole,
        "A changed file is kept in large-file storage, which Ferry does not support.",
    ),
    row(
        "git.commit.unreadable",
        Family::Whole,
        "A changed file could not be read, so nothing was committed.",
    ),
    row(
        "git.identity.missing",
        Family::Whole,
        "Git needs a name and an email address for your commits. Add them in Settings.",
    ),
    row(
        "git.discard.nothing",
        Family::Whole,
        "Choose the files to discard.",
    ),
    row(
        "git.discard.missing",
        Family::Whole,
        "That discarded version is no longer kept.",
    ),
    row(
        "git.auto-sync.invalid",
        Family::Whole,
        "That schedule cannot be used.",
    ),
    row("git.corrupt", Family::Whole, "The repository is damaged."),
    row("git.internal", Family::Whole, "Git could not do that."),
    row(
        "github.client.missing",
        Family::Whole,
        "This build of Ferry cannot sign in with a code. Use a token.",
    ),
    row(
        "github.sign-in.unavailable",
        Family::Whole,
        "GitHub did not offer a sign-in code. Use a token instead.",
    ),
    row(
        "github.sign-in.denied",
        Family::Whole,
        "GitHub was told not to allow the sign-in.",
    ),
    row(
        "github.sign-in.expired",
        Family::Whole,
        "The code is too old. Start again to get a new one.",
    ),
    row(
        "github.token.refused",
        Family::Whole,
        "GitHub did not accept the sign-in. Sign in again.",
    ),
    row(
        "github.account.missing",
        Family::Whole,
        "Sign in to GitHub first.",
    ),
    row(
        "github.not-github",
        Family::Whole,
        "This repository is not on GitHub.",
    ),
    row(
        "github.not-found",
        Family::Whole,
        "GitHub has no such thing, or this sign-in may not see it.",
    ),
    row(
        "github.permission",
        Family::Whole,
        "This sign-in does not allow that on GitHub.",
    ),
    row(
        "github.rate-limited",
        Family::Whole,
        "GitHub is limiting requests. Try again later.",
    ),
    row(
        "github.pull-request.refused",
        Family::Whole,
        "GitHub did not accept the pull request.",
    ),
    row(
        "github.pull-request.exists",
        Family::Whole,
        "There is already a pull request for this branch.",
    ),
    row(
        "github.pull-request.nothing",
        Family::Whole,
        "The branch has nothing new to put in a pull request.",
    ),
    row(
        "github.unavailable",
        Family::Whole,
        "GitHub is not answering properly. Try again later.",
    ),
    row(
        "cloud.not-a-cloud-folder",
        Family::Whole,
        "This folder is not in iCloud Drive.",
    ),
    // A computer over SSH (SPEC §8.12).
    row(
        "store.ssh.host-key.unknown",
        Family::Whole,
        "Nobody has accepted this computer's key yet. Look at its fingerprint, and accept it if the computer is yours.",
    ),
    row(
        "store.ssh.host-key.changed",
        Family::Whole,
        "This computer shows another key than the one you accepted. Nothing was sent. It may have been set up again, or it may be another computer.",
    ),
    row(
        "store.ssh.sign-in.method",
        Family::Whole,
        "This computer does not take that way of signing in. Use a key instead of a password, or a password instead of a key.",
    ),
    row(
        "store.ssh.sign-in.more",
        Family::Whole,
        "This computer asks for more than one thing to sign in, which Ferry cannot do yet.",
    ),
    row(
        "store.ssh.no-shell",
        Family::Whole,
        "This computer allows files only, and no terminal.",
    ),
    row(
        "store.ssh.no-files",
        Family::Whole,
        "This computer gives no way to its files.",
    ),
    row(
        "store.ssh.files-another-way",
        Family::Whole,
        "This computer no longer gives its files as before. Another way may show other folders.",
    ),
    row(
        "store.ssh.files-failed",
        Family::Whole,
        "This computer's SFTP did not start.",
    ),
    row(
        "store.ssh.encryption",
        Family::Whole,
        "Ferry and this computer have no way of encrypting in common. Its SSH may be too old.",
    ),
    row(
        "connection.ssh.host.empty",
        Family::Whole,
        "Enter the computer's address.",
    ),
    row(
        "connection.ssh.user.empty",
        Family::Whole,
        "Enter the user name to sign in with.",
    ),
    row(
        "connection.ssh.folder.in-use",
        Family::Whole,
        "Syncs use this connection, and changing where its paths begin would change where they point. Add a new connection for the other folder, or remove the syncs first.",
    ),
    row(
        "connection.ssh.host-key.unreadable",
        Family::Whole,
        "The computer's key in the settings cannot be read. Get it from the computer again.",
    ),
    row(
        "connection.ssh.key.passphrase",
        Family::Whole,
        "This key has a passphrase. Enter it to use the key.",
    ),
    row(
        "connection.ssh.key.wrong-passphrase",
        Family::Whole,
        "That is not the key's passphrase.",
    ),
    row(
        "connection.ssh.key.unreadable",
        Family::Whole,
        "Ferry cannot read that as a private key. An old one becomes readable with ssh-keygen -p -f and its name, on a computer.",
    ),
    row(
        "connection.terminal.unsupported",
        Family::Whole,
        "Only a computer over SSH has a terminal.",
    ),
    row("terminal.ended", Family::Whole, "The terminal has ended."),
    row(
        "terminal.mosh.missing",
        Family::Whole,
        "This computer has no mosh.",
    ),
    row(
        "terminal.mosh.no-utf8",
        Family::Whole,
        "mosh needs a UTF-8 locale, which this computer does not have.",
    ),
    row(
        "terminal.mosh.no-answer",
        Family::Whole,
        "mosh does not get through to this computer. Its UDP ports 60000 to 61000 may be closed.",
    ),
    row(
        "terminal.mosh.failed",
        Family::Whole,
        "mosh did not start on this computer.",
    ),
    row(
        "terminal.tmux.missing",
        Family::Whole,
        "This computer has no tmux, so what runs here ends with the connection.",
    ),
    row(
        "terminal.tmux.no-utf8",
        Family::Whole,
        "tmux needs a UTF-8 locale, which this computer does not have, so what runs here ends with the connection.",
    ),
    row(
        "terminal.tmux.other-version",
        Family::Whole,
        "tmux on this computer was updated while its sessions run, and does not let Ferry in. The command tmux attach may still reach them.",
    ),
    row(
        "terminal.tmux.failed",
        Family::Whole,
        "tmux does not work on this computer, so what runs here ends with the connection.",
    ),
    row(
        "terminal.tmux.was-gone",
        Family::Whole,
        "The session that was here has ended. This is a new one.",
    ),
    row(
        "terminal.tmux.folder-gone",
        Family::Whole,
        "The folder is not there any more, so this session began in the home folder.",
    ),
    row(
        "terminal.typed-lost",
        Family::Whole,
        "What you typed while the connection was down was not sent.",
    ),
    row(
        "terminal.tmux.gone",
        Family::Whole,
        "This tmux session has ended.",
    ),
    row(
        "terminal.tmux.not-used",
        Family::Whole,
        "This terminal does not use tmux.",
    ),
];

fn find(code: &str) -> Option<&'static Code> {
    CODES.iter().find(|known| known.code == code)
}

/// The stable form of a code from below the boundary. Almost always the
/// code itself; the exceptions are the failures the app must recognise
/// whatever kind the backend filed them under, and those of one kind of
/// connection only.
pub(crate) fn stable(code: String) -> String {
    let own = match code.rsplit('.').next() {
        Some("untrusted_certificate") => TLS_UNTRUSTED,
        Some("host_key_unknown") => "store.ssh.host-key.unknown",
        Some("host_key_changed") => "store.ssh.host-key.changed",
        Some("sign_in_method") => "store.ssh.sign-in.method",
        Some("sign_in_more") => "store.ssh.sign-in.more",
        Some("no_shell") => "store.ssh.no-shell",
        Some("no_files") => "store.ssh.no-files",
        Some("files_another_way") => "store.ssh.files-another-way",
        Some("files_failed") => "store.ssh.files-failed",
        Some("no_common_encryption") => "store.ssh.encryption",
        _ => return code,
    };
    own.to_owned()
}

/// Plain English for a code, or `None` for a code this build does not
/// know. Takes any form a record carries: `permission`,
/// `conflict.already_exists`, `store.conflict.already_exists`,
/// `trash_failed`, `store.tls.untrusted`, and the detail of a waiting run
/// with its side, `locked.skipping_unreadable:target`. The finest part that is known
/// decides, so a code with a reason this build has not met still gets the
/// words of its kind.
///
/// One short sentence, for a row under a failed item. An app with its own
/// string for a code uses that; this is for the codes it has none for.
#[uniffi::export]
#[must_use]
pub fn error_words(code: String) -> Option<String> {
    words_for(&code).map(str::to_owned)
}

pub(crate) fn words_for(code: &str) -> Option<&'static str> {
    if let Some(whole) = find(code).filter(|known| known.family == Family::Whole) {
        return Some(whole.words);
    }
    // A run that several guards stopped names them all, with commas
    // between (SPEC §6.9). The first one's words stand for the list; the
    // guards themselves, each with its numbers, are in the run's record.
    if let Some((first, _rest)) = code.split_once(',')
        && let Some(whole) = find(first).filter(|known| known.family == Family::Whole)
    {
        return Some(whole.words);
    }
    // What a waiting run or pair carries names the side after the code:
    // `locked:target`, `locked.skipping_unreadable:hub`.
    let code = code.split_once(':').map_or(code, |(code, _side)| code);
    let bare = code.strip_prefix("store.").unwrap_or(code);
    // From the finest part outwards: the reason, then the kind.
    let mut parts: Vec<&str> = bare.split('.').collect();
    while let Some(last) = parts.pop() {
        if let Some(known) = find(last).filter(|known| known.family != Family::Whole) {
            return Some(known.words);
        }
    }
    None
}

/// One code and its words, for a reference screen or a test.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ErrorCode {
    /// The code, as records carry it.
    pub code: String,
    /// `kind`, `reason`, `item` or `whole`: where it is met.
    pub family: String,
    /// Plain English for it.
    pub words: String,
}

/// The whole table: every code an item, a transfer or a store error can
/// carry, with its words (ARCHITECTURE §5.1.1).
#[uniffi::export]
#[must_use]
pub fn error_codes() -> Vec<ErrorCode> {
    CODES
        .iter()
        .map(|known| ErrorCode {
            code: known.code.to_owned(),
            family: match known.family {
                Family::Kind => "kind",
                Family::Reason => "reason",
                Family::Item => "item",
                Family::Whole => "whole",
            }
            .to_owned(),
            words: known.words.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use ferry_store::{ErrorKind, NameViolation, Reason};

    /// Every reason a store can raise. `Reason` is not exhaustive outside
    /// its crate, so the match below cannot be made to fail the build;
    /// the list is checked against the store's own test of its codes by
    /// their number.
    const REASONS: [Reason; 36] = [
        Reason::HostKeyUnknown,
        Reason::HostKeyChanged,
        Reason::SignInMethod,
        Reason::SignInMore,
        Reason::NoShell,
        Reason::NoFiles,
        Reason::FilesAnotherWay,
        Reason::FilesFailed,
        Reason::NoCommonEncryption,
        Reason::TailscaleOff,
        Reason::DiskError,
        Reason::FolderNotPicked,
        Reason::ShareLevel,
        Reason::SharesNotListed,
        Reason::NotAFolder,
        Reason::IsAFolder,
        Reason::FolderNotEmpty,
        Reason::AlreadyExists,
        Reason::VersionMismatch,
        Reason::SizeMismatch,
        Reason::InvalidPath,
        Reason::MissingAbility,
        Reason::IsALink,
        Reason::AnotherDisk,
        Reason::Timeout,
        Reason::NotRestartable,
        Reason::Injected,
        Reason::UntrustedCertificate,
        Reason::Damaged,
        Reason::Name(NameViolation::ForbiddenCharacter),
        Reason::Name(NameViolation::ControlCharacter),
        Reason::Name(NameViolation::TrailingDot),
        Reason::Name(NameViolation::TrailingSpace),
        Reason::Name(NameViolation::ReservedName),
        Reason::Name(NameViolation::NameTooLong),
        Reason::Name(NameViolation::PathTooLong),
    ];

    #[test]
    fn every_kind_and_reason_a_store_raises_has_words() {
        for kind in ErrorKind::ALL {
            let known = find(kind.code()).unwrap_or_else(|| panic!("{kind} is not in the table"));
            assert_eq!(known.family, Family::Kind);
            assert_eq!(
                words_for(&format!("store.{}", kind.code())),
                Some(known.words)
            );
        }
        for reason in REASONS {
            let known = find(reason.code())
                .unwrap_or_else(|| panic!("{} is not in the table", reason.code()));
            // `damaged` is one code wherever it is met: what a sync says
            // of a file it left alone, and why a file operation refused
            // one (`store.corrupt.damaged`). It is listed once, as an
            // item's.
            let family = if reason == Reason::Damaged {
                Family::Item
            } else {
                Family::Reason
            };
            assert_eq!(known.family, family, "{}", reason.code());
        }
        assert_eq!(
            words_for("store.corrupt.damaged"),
            Some(find("damaged").unwrap().words)
        );
    }

    #[test]
    fn every_failure_of_ssh_has_a_code_of_its_own_and_words() {
        for (reason, code) in [
            (Reason::HostKeyUnknown, "store.ssh.host-key.unknown"),
            (Reason::HostKeyChanged, "store.ssh.host-key.changed"),
            (Reason::SignInMethod, "store.ssh.sign-in.method"),
            (Reason::SignInMore, "store.ssh.sign-in.more"),
            (Reason::NoShell, "store.ssh.no-shell"),
            (Reason::NoFiles, "store.ssh.no-files"),
            (Reason::FilesAnotherWay, "store.ssh.files-another-way"),
            (Reason::FilesFailed, "store.ssh.files-failed"),
            (Reason::NoCommonEncryption, "store.ssh.encryption"),
        ] {
            assert_eq!(stable(format!("store.auth.{}", reason.code())), code);
            assert_eq!(find(code).unwrap().family, Family::Whole);
        }
    }

    #[test]
    fn the_table_has_no_code_twice_and_no_empty_words() {
        let mut seen = HashSet::new();
        for known in CODES {
            assert!(seen.insert(known.code), "{} is listed twice", known.code);
            assert!(known.words.ends_with('.'), "{}", known.code);
            assert!(known.words.len() > 10, "{}", known.code);
        }
        assert_eq!(error_codes().len(), CODES.len());
    }

    #[test]
    fn the_finest_part_that_is_known_decides() {
        let taken = find("already_exists").unwrap().words;
        assert_eq!(words_for("conflict.already_exists"), Some(taken));
        assert_eq!(words_for("store.conflict.already_exists"), Some(taken));
        // A reason from a newer build: the kind still speaks.
        assert_eq!(
            words_for("store.conflict.something_new"),
            Some(find("conflict").unwrap().words)
        );
        assert_eq!(
            words_for("permission"),
            Some(find("permission").unwrap().words)
        );
        assert_eq!(
            words_for("trash_failed"),
            Some(find("trash_failed").unwrap().words)
        );
        assert_eq!(
            error_words("store.unsupported.names_not_kept".into()),
            Some(find("names_not_kept").unwrap().words.to_owned())
        );
        // Why a run is waiting, as its record carries it: the side that
        // follows the code is not part of it.
        assert_eq!(
            words_for("locked:target"),
            Some(find("locked").unwrap().words)
        );
        for side in ["hub", "target"] {
            assert_eq!(
                error_words(format!("{}:{side}", ferry_engine::SKIPPING_UNREADABLE)),
                Some(find("skipping_unreadable").unwrap().words.to_owned())
            );
        }
        assert!(ferry_engine::SKIPPING_UNREADABLE.starts_with("locked."));
        // What nobody knows has no words, and says so, not something vague.
        assert_eq!(words_for("flux.capacitor"), None);
        assert_eq!(error_words(String::new()), None);
    }

    /// SPEC §6.9: every reason a run stops to ask has words, alone and at
    /// the head of a list.
    #[test]
    fn every_guard_has_words() {
        use ferry_db::Side;
        use ferry_engine::plan::Guard;
        let side = Side::Target;
        let guards = [
            Guard::FirstRun,
            Guard::FirstRunConflicts { conflicts: 2 },
            Guard::UnrelatedFolders {
                to_hub: 1,
                to_target: 2,
            },
            Guard::NeedsPreview,
            Guard::TooManyDeletes {
                side,
                removes: 11,
                files: 20,
                percent: 25,
            },
            Guard::EmptySide { side },
            Guard::Identity { side },
            Guard::NoSpace {
                side,
                needed: 2,
                available: 1,
            },
        ];
        let mut seen = HashSet::new();
        for guard in &guards {
            let code = guard.code();
            let known = find(code).unwrap_or_else(|| panic!("{code} has no words"));
            assert_eq!(known.family, Family::Whole, "{code}");
            assert!(seen.insert(known.words), "{code} says what another says");
            assert_eq!(words_for(&format!("{code},no_space")), Some(known.words));
        }
        assert_eq!(
            error_words("first_run_conflicts".into()).as_deref(),
            Some(find("first_run_conflicts").unwrap().words)
        );
        assert_eq!(words_for("flux,first_run"), None);
    }

    #[test]
    fn an_untrusted_certificate_has_one_code_whatever_raised_it() {
        for raw in [
            "store.permission.untrusted_certificate",
            "store.unreachable.untrusted_certificate",
            "permission.untrusted_certificate",
        ] {
            assert_eq!(stable(raw.to_owned()), TLS_UNTRUSTED);
        }
        assert_eq!(stable("store.permission".into()), "store.permission");
        assert_eq!(
            words_for(TLS_UNTRUSTED),
            Some(find(TLS_UNTRUSTED).unwrap().words)
        );
    }
}
