import FerryCore
import Foundation

/// Errors in words (SPEC §22.4): what happened and what to do next. The
/// library's own text never stands alone; it is offered under Details with
/// the code.
extension FerryError {
    /// An error that did not come from the core: a bug on the app's side.
    static func unexpected(_ error: any Error) -> FerryError {
        .Internal(
            detail: ErrorDetail(
                code: "app.unexpected", retryable: false, path: nil,
                message: String(describing: error)))
    }

    /// One sentence saying what happened.
    var headline: LocalizedStringResource {
        // A few refusals have a reason of their own, by their code.
        if let words = gitWords ?? backupWords { return words.headline }
        switch detail().code {
        case "files.ferry-own": return "That file is Ferry's own."
        case LedElsewhere.code: return "Its connection or folder was changed."
        case "location.hidden": return "That folder belongs to a sync or a vault."
        case "store.corrupt.damaged": return "That file is damaged."
        case "sync.locked.skipping_unreadable": return "The vault is unlocked skipping damaged files."
        case CloudCode.notUploaded: return "iCloud does not have this file yet."
        case CloudCode.unavailable: return "iCloud Drive is not available."
        case "cloud.quota": return "iCloud is full."
        case "files.exists", "store.conflict.already_exists", "taken":
            return "Something with that name is already there."
        case "files.changed", "store.conflict.something_new":
            return "The file changed while Ferry was working on it."
        case "store.conflict.folder_not_empty": return "That folder is not empty."
        case "store.conflict.not_a_folder", "location.path.not-a-folder": return "That is a file, not a folder."
        case "files.copy.into-itself": return "A folder cannot be copied or moved into itself."
        case "location.in-use", "connection.in-use", "account.in-use", "vault.in-use":
            return "A sync or a vault still uses this."
        case "location.is-vault": return "That folder is a vault's inside."
        // All of an SMB server's shares in one connection (SPEC §8.11).
        case "store.unsupported.share_level": return "Only shares are here."
        case "store.permission.shares_not_listed": return "The server does not list its shares for this account."
        case "sync.side.all-shares": return "A sync needs a folder inside a share."
        case "connection.smb.share.in-use":
            return "Syncs use this connection, and changing its shares would change where they point."
        case "vault.exists": return "There is already a vault in that folder."
        case "vault.already-added": return "That vault is already in Ferry."
        case "sync.overlap": return "Those two folders overlap."
        case "sync.sync_disabled": return "This sync is turned off."
        case "sync.not_stopped": return "This sync is still running."
        case "sync.trash.in-the-way": return "Something is already where this was."
        case "sync.trash.gone": return "That is no longer in the trash."
        case "sync.skip.read-only": return "No file can be written there."
        case "sync.skip.unreadable": return "The folder has a .syncignore file that cannot be read."
        case "sync.skip.top": return "That is the whole of a sync's folder."
        case "sync.skip.not-a-folder": return "That is not a folder."
        case "sync.skip.not-skipped": return "That folder is synced."
        case "save.ended": return "The file was closed before it was saved."
        case "transfers.system.busy": return "The system is already running as many transfers as it allows."
        case "store.unreachable.tailscale_off": return "Tailscale is off."
        case "store.tls.untrusted", "store.permission.untrusted_certificate", "store.unreachable.untrusted_certificate":
            return "The server's certificate is not trusted."
        case "store.unsupported.too_large": return "The file is too large for this location."
        case "drive.readonly", "drive.readonly.scope": return "Ferry may only read this Google Drive."
        case "vault.password.wrong": return "That password does not open this vault."
        case "vault.unattended.needs-password": return "This vault needs its password."
        // A computer over SSH (SPEC §8.12).
        case SshCode.hostKeyUnknown: return "Ferry has not been told which computer this is."
        case SshCode.hostKeyChanged: return "This computer shows another fingerprint than before."
        case SshCode.encryption: return "The computer only offers encryption that is too old."
        case SshCode.signInMethod: return "The computer does not take this way of signing in."
        case SshCode.signInMore: return "The computer asks for more than one thing to sign in."
        case SshCode.noShell: return "This computer allows files only, and no terminal."
        case SshCode.noFiles: return "This computer gives no way to its files."
        case SshCode.filesAnotherWay: return "This computer no longer gives its files as before."
        case SshCode.filesFailed: return "This computer's SFTP did not start."
        case SshCode.keyPassphrase: return "This key has a passphrase."
        case SshCode.keyWrongPassphrase: return "That passphrase does not open the key."
        case SshCode.keyUnreadable: return "That is not a key Ferry can use."
        case SshCode.folderInUse: return "A sync or a vault uses this connection, and where it begins cannot change."
        case SshCode.noTerminal: return "There is no terminal on this connection."
        case SshCode.ended: return "The terminal has ended."
        default: break
        }
        if detail().code.hasPrefix("db.") { return "Ferry could not read its own records." }
        return switch kind() {
        case .auth: "The sign-in was not accepted."
        case .unreachable: "The server is not answering."
        case .notFound: "That file or folder is no longer there."
        case .permission: "Ferry is not allowed to do that here."
        case .conflict: "Something there is in the way, or changed."
        case .unsupported: "This location cannot do that."
        case .corrupt: "The file is damaged."
        case .quota: "There is no room left, or the service asked Ferry to slow down."
        case .locked: "This is locked."
        case .cancelled: "Canceled."
        case .internal: "Something went wrong inside Ferry."
        }
    }

    /// One sentence saying what to do next.
    var advice: LocalizedStringResource {
        if let words = gitWords ?? backupWords { return words.advice }
        switch detail().code {
        case "files.ferry-own":
            return "A sync keeps its record there, so it cannot be changed here. Deleted files are in the sync's Trash."
        case LedElsewhere.code: return "It may lead to another folder now. Choose where this goes."
        case "location.hidden": return "Remove the sync or the vault that uses it, and it goes with it."
        case "store.corrupt.damaged":
            return
                "Its content was cut short where it is stored, so it cannot be opened or copied. It can be renamed or deleted. Restore it from another copy if you have one."
        case "sync.locked.skipping_unreadable":
            return
                "A file that cannot be read looks deleted, so nothing is deleted permanently while the vault is open this way. Lock the vault, unlock it without skipping, then try again."
        case CloudCode.notUploaded:
            return "Removing the download now would remove the only copy. Try again when it has finished uploading."
        case CloudCode.unavailable:
            return "Sign in to iCloud and turn on iCloud Drive in the Settings app, then try again."
        case "cloud.quota": return "Free some space in iCloud, or the file stays on this device only."
        case "files.exists", "store.conflict.already_exists", "taken":
            return "Choose another name. Nothing was replaced."
        case "files.changed", "store.conflict.something_new":
            return "Nothing was replaced. Refresh the folder and try again."
        case "store.conflict.folder_not_empty": return "Empty it first, or delete it from the folder that holds it."
        case "store.conflict.not_a_folder", "location.path.not-a-folder": return "Choose a folder."
        case "files.copy.into-itself": return "Choose a folder that is not inside it."
        case "location.in-use", "connection.in-use", "account.in-use", "vault.in-use":
            return
                "Remove it from its own screen: Ferry lists what uses it and removes those with it, after asking once."
        case "location.is-vault": return "Open the vault instead, or choose another folder."
        case "store.unsupported.share_level": return "Open a share first."
        case "store.permission.shares_not_listed": return "Name one share in the connection."
        case "sync.side.all-shares": return "Open a share and choose a folder there."
        case "connection.smb.share.in-use":
            return "Add a new connection for the other shares, or remove the syncs first."
        case "vault.exists": return "Add it as an existing vault, or choose another folder for the new one."
        case "vault.already-added": return "It is in Browse and in Settings, under Vaults."
        case "sync.overlap":
            return
                "One is inside the other, or inside a folder another sync uses. Choose a folder that is apart from them."
        case "sync.sync_disabled": return "Turn it on, then sync."
        case "sync.not_stopped": return "Stop it, or wait until it has finished, then try again."
        case "sync.trash.in-the-way": return "Rename or move the file that is there now, then put this one back."
        case "sync.trash.gone": return "It was put back or deleted already."
        case "sync.skip.read-only":
            return "A folder is skipped by a .syncignore file in it, and this location only lets Ferry read."
        case "sync.skip.unreadable":
            return "The folder is left alone while that is so. Look at the file, or delete it, then try again."
        case "sync.skip.top": return "Turn the sync off, or remove it, to stop syncing all of it."
        case "sync.skip.not-a-folder": return "Look at the folder again: it may have been replaced."
        case "sync.skip.not-skipped": return "Its copies were not removed. Choose Don't Sync This first."
        case "save.ended": return "Nothing was changed. Open it and save again."
        case "transfers.system.busy": return "Try again when one of them has finished."
        case "store.unreachable.tailscale_off": return "Turn Tailscale on, then try again."
        case "store.tls.untrusted", "store.permission.untrusted_certificate", "store.unreachable.untrusted_certificate":
            return "Look at the certificate in the connection's settings, and trust it there if it is the server's own."
        case "store.unsupported.too_large": return "Choose another location for this file."
        case "drive.readonly", "drive.readonly.scope":
            return "Sign in to Google again and allow Ferry to change files."
        case "vault.password.wrong": return "Check the keyboard and try again."
        case "vault.unattended.needs-password": return "Unlock it once with its password."
        case SshCode.hostKeyUnknown: return "Look at its fingerprint once, then Ferry connects."
        case SshCode.hostKeyChanged:
            return "Nothing was sent to it. Compare both fingerprints before you connect."
        case SshCode.encryption: return "Update the SSH server on the computer, then try again."
        case SshCode.signInMethod: return "Use a key instead of a password, or a password instead of a key."
        case SshCode.signInMore: return "Ferry cannot do that yet. An account that needs one thing only works."
        case SshCode.noShell: return "Its files can be used as before."
        case SshCode.noFiles: return "SFTP, or a shell with the usual commands, is needed."
        case SshCode.filesAnotherWay:
            return
                "Another way may show other folders. Syncs on it then begin anew: they delete nothing, and show what they would do before they change anything."
        case SshCode.filesFailed:
            return
                "Ferry keeps trying. If it lasts, there may be another way, which may show other folders. Syncs on it then begin anew: they delete nothing, and show what they would do before they change anything."
        case SshCode.keyPassphrase: return "Type the passphrase to open it."
        case SshCode.keyWrongPassphrase: return "Check the keyboard and try again."
        case SshCode.keyUnreadable:
            return "Choose the private key, often called id_ed25519 or id_rsa, in the folder .ssh."
        case SshCode.folderInUse: return "To begin elsewhere, add another connection."
        case SshCode.noTerminal: return "Only a computer over SSH has one."
        case SshCode.ended: return "Connect again to go on."
        default: break
        }
        if detail().code.hasPrefix("db.") {
            return "Close Ferry and open it again. If it keeps happening, share the report from Settings, Diagnostics."
        }
        return switch kind() {
        case .auth: "Sign in again."
        case .unreachable: "Ferry will try again when it can be reached."
        case .notFound: "Refresh the folder and try again."
        case .permission: "Check the permissions on the folder, or choose another."
        case .conflict: "Nothing was replaced. Refresh and try again."
        case .unsupported: "Choose a different location for this."
        case .corrupt: "Try again. If it keeps happening, check the file where it came from."
        case .quota: "Free some space, or wait a while and try again."
        case .locked: "Unlock it, then try again."
        case .cancelled: "Nothing was changed."
        case .internal: "Try again. If it keeps happening, share the report from Settings, Diagnostics."
        }
    }

    /// The code, the path and the library's text, for the Details disclosure.
    var detailLines: [String] {
        let detail = detail()
        return [detail.code, detail.path, detail.message].compactMap { $0 }
    }
}
