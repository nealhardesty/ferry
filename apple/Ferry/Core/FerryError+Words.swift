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
        switch detail().code {
        case "files.ferry-own": return "That file is Ferry's own."
        case "location.hidden": return "That folder belongs to a sync or a vault."
        case "store.corrupt.damaged": return "That file is damaged."
        case "sync.locked.skipping_unreadable": return "The vault is open skipping unreadable entries."
        case CloudCode.notUploaded: return "iCloud does not have this file yet."
        case CloudCode.unavailable: return "iCloud Drive is not available."
        case "cloud.quota": return "iCloud is full."
        default: break
        }
        return switch kind() {
        case .auth: "The sign-in was not accepted."
        case .unreachable: "The server is not answering."
        case .notFound: "That file or folder is no longer there."
        case .permission: "Ferry is not allowed to do that here."
        case .conflict: "The file changed while Ferry was working on it."
        case .unsupported: "This location cannot do that."
        case .corrupt: "The data did not arrive intact."
        case .quota: "There is no room left, or the service asked Ferry to slow down."
        case .locked: "This is locked."
        case .cancelled: "Cancelled."
        case .internal: "Something went wrong inside Ferry."
        }
    }

    /// One sentence saying what to do next.
    var advice: LocalizedStringResource {
        switch detail().code {
        case "files.ferry-own":
            return "A sync keeps its record there, so it cannot be changed here. Deleted files are in the sync's Trash."
        case "location.hidden": return "Remove the sync or the vault that uses it, and it goes with it."
        case "store.corrupt.damaged":
            return
                "Its content was cut short where it is stored, so it cannot be opened or copied. It can be renamed or deleted. Restore it from another copy if you have one."
        case "sync.locked.skipping_unreadable":
            return
                "A file that cannot be read looks deleted, so nothing is removed for good while the vault is open this way. Lock the vault, unlock it without skipping, then try again."
        case CloudCode.notUploaded:
            return "Removing the download now would remove the only copy. Try again when it has finished uploading."
        case CloudCode.unavailable:
            return "Sign in to iCloud and turn on iCloud Drive in the Settings app, then try again."
        case "cloud.quota": return "Free some space in iCloud, or the file stays on this device only."
        default: break
        }
        return switch kind() {
        case .auth: "Sign in again."
        case .unreachable: "Ferry will try again when it can be reached."
        case .notFound: "Refresh the folder and try again."
        case .permission: "Check the permissions on the folder, or choose another."
        case .conflict: "Try again."
        case .unsupported: "Choose a different location for this."
        case .corrupt: "Try again. If it keeps happening, check the file at its source."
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
