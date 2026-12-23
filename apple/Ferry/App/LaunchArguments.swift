import Foundation

/// The launch arguments the screenshots and the interface tests use
/// (`-FerryOpen settings`, `-FerryPreviewCore YES`, …). A person never sets
/// them, and **a release build does not read them**: every screen asks for
/// them here, and outside a debug build the answer is always "not given".
enum LaunchArguments {
    static func string(_ key: String) -> String? {
        #if DEBUG
            UserDefaults.standard.string(forKey: key)
        #else
            nil
        #endif
    }

    static func bool(_ key: String) -> Bool {
        #if DEBUG
            UserDefaults.standard.bool(forKey: key)
        #else
            false
        #endif
    }
}

#if DEBUG
    /// `-FerryFreshStart YES`: the app as it is the first time it is opened.
    ///
    /// An interface test over the real core shares the simulator's one app
    /// container with every test before it. This empties the container
    /// before the core starts: the database, the caches, Ferry's own folder
    /// in Documents, and the note that Welcome was seen. Debug builds only.
    enum FreshStart {
        static func applyIfAsked(fileManager: FileManager = .default) {
            guard UserDefaults.standard.bool(forKey: "FerryFreshStart") else { return }
            let folders: [FileManager.SearchPathDirectory] = [
                .applicationSupportDirectory, .cachesDirectory, .documentDirectory,
            ]
            for folder in folders {
                guard let url = fileManager.urls(for: folder, in: .userDomainMask).first,
                    let children = try? fileManager.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)
                else { continue }
                for child in children { try? fileManager.removeItem(at: child) }
            }
            UserDefaults.standard.removeObject(forKey: "FerryWelcomeDone")
        }
    }
#endif
