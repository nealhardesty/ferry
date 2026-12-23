import FerryCore

/// The files Ferry itself leaves in a folder it syncs (SPEC §6.20, item 12):
/// the identity marker, the trash, a probe's scratch folder. They are
/// Ferry's bookkeeping and not the user's files, so Browse and Search leave
/// them out whatever "Show Hidden Files" says: opened or deleted by hand,
/// `.ferry-id` makes the next run refuse the folder (SPEC §6.19).
///
/// `.ferryignore` is not one of them: it is the user's to write (SPEC §6.14).
/// The trash is reached from the sync's own Trash screen.
///
/// This is by name, on the app's side. The core is to say it on each row;
/// when it does, `isOwn` reads that instead and the names leave this file.
enum OwnFiles {
    /// Names that are Ferry's wherever they are.
    static let names: Set<String> = [".ferry-id", ".ferry-trash", ".ferry-settings"]
    /// Scratch names Ferry makes and removes: a store probe's folder.
    static let prefixes = [".ferry-probe-"]

    static func isOwn(name: String) -> Bool {
        names.contains(name) || prefixes.contains { name.hasPrefix($0) }
    }

    /// Whether a path is one of Ferry's own files or lies inside one.
    static func isOwn(path: String) -> Bool {
        path.split(separator: "/").contains { isOwn(name: String($0)) }
    }

    /// The rows a person is shown, and how many were left out.
    static func visible(_ items: [BrowseItem]) -> (items: [BrowseItem], left: Int) {
        let kept = items.filter { !isOwn(name: $0.name) }
        return (kept, items.count - kept.count)
    }
}
