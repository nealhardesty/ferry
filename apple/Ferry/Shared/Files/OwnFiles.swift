import FerryCore

/// The files Ferry itself leaves in a folder it syncs (SPEC §17.5): the
/// identity marker and the trash. They are Ferry's bookkeeping and not the
/// user's files, so Browse leaves them out whatever "Show Hidden Files"
/// says: opened or deleted by hand, `.ferry-id` makes the next run refuse
/// the folder (SPEC §6.19).
///
/// The core says which rows they are (`BrowseItem.isFerryInternal`), and
/// only while a sync uses the folder; afterwards they are hidden files
/// like any others. `.ferryignore` is never one: it is the user's to write
/// (SPEC §6.14). The trash is reached from the sync's own Trash screen.
enum OwnFiles {
    /// The rows a person is shown, and how many were left out.
    static func visible(_ items: [BrowseItem]) -> (items: [BrowseItem], left: Int) {
        let kept = items.filter { !$0.isFerryInternal }
        return (kept, items.count - kept.count)
    }
}
