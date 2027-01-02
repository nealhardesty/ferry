import FerryCore
import Foundation

/// What a backup's errors say (SPEC §13, §22.4).
extension FerryError {
    /// `nil` for anything that is not about a backup or its folders.
    var backupWords: (headline: LocalizedStringResource, advice: LocalizedStringResource)? {
        switch detail().code {
        case BackupCode.notPicked:
            (
                "This folder was not chosen on this device yet.",
                "It came from a backup. Choose the folder, and what uses it can go on."
            )
        case BackupMaker.away:
            (
                "The folder for the backups could not be reached.",
                "Ferry tries again by itself. If the folder is gone, choose another."
            )
        case "location.folder.picked":
            ("This folder was chosen already.", "Nothing was changed.")
        case BackupCode.needed:
            ("This backup is protected with a passphrase.", "Type the passphrase it was made with.")
        case BackupCode.wrong:
            (
                "That passphrase does not open this backup.",
                "Check it and try again. It is the one that was set when the backup was made."
            )
        case "backup.passphrase.empty":
            ("The passphrase is empty.", "Type one, or turn off Protect with a Passphrase.")
        case BackupCode.noneKept:
            ("There is no passphrase on this device yet.", "Set one, or turn off Protect with a Passphrase.")
        case "backup.passphrase.too-costly":
            (
                "This device cannot open a file protected this way.",
                "Opening it needs more memory than Ferry may use. Ferry does not make such files."
            )
        case "backup.not-a-backup":
            ("That is not a backup of Ferry.", "Choose a file whose name begins with ferry-backup.")
        case "backup.too-new":
            ("This backup was made by a newer Ferry.", "Update Ferry on this device, then open it again.")
        case "backup.too-large":
            ("That file is too large to be a backup of Ferry.", "Choose a file whose name begins with ferry-backup.")
        case "backup.damaged":
            ("This backup is damaged.", "Choose an older copy from the same folder. Nothing was changed.")
        case "backup.write", "backup.path":
            ("The backup could not be written.", "Check that there is room, then try again. Older copies are kept.")
        case "backup.read":
            ("The backup could not be read.", "Check that the file is still there and downloaded, then try again.")
        case "backup.item.unknown", "backup.item.unusable":
            ("Something you chose cannot be brought back.", "Open the backup again and choose without it.")
        case "backup.item.unknown-kind":
            ("This Ferry does not know it.", "Update Ferry, then open the backup again.")
        case "backup.item.incomplete":
            ("The file says too little about it.", "Set it up by hand.")
        case "backup.item.needs-unusable":
            ("It needs something that cannot be used.", "Set it up by hand.")
        case "backup.repository.unknown":
            ("That repository is no longer on the list.", "It was cloned or removed already.")
        default: nil
        }
    }
}
