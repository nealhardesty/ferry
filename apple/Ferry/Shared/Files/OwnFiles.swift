import FerryCore

/// What a sync keeps in a folder it syncs (SPEC §17.5): its trash,
/// `.sync-trash`. That is the sync's bookkeeping and not the user's files,
/// so Browse leaves it out whatever "Show Hidden Files" says.
///
/// The core says which rows they are (`BrowseItem.isFerryInternal`), and
/// only while a sync uses the folder; afterwards they are hidden files
/// like any others. `.syncignore` is never one: it is the user's to write
/// (SPEC §6.14). The trash is reached from the sync's own Trash screen.
enum OwnFiles {
    /// The rows a person is shown, and how many were left out.
    static func visible(_ items: [BrowseItem]) -> (items: [BrowseItem], left: Int) {
        let kept = items.filter { !$0.isFerryInternal }
        return (kept, items.count - kept.count)
    }
}
