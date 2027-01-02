import Foundation

#if DEBUG
    import notify
#endif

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

    /// What one launch leaves for the next.
    enum Carried {
        /// The place and folder the app was in (`-FerryRestore YES`).
        case place
        /// Unsaved text in the editor (`-FerryDrafts YES`).
        case drafts
    }

    /// Whether what one launch leaves for the next (the place the app was
    /// in, unsaved text) is carried over. Always, in a release build. In a
    /// debug build not when the app was launched with any of the tests'
    /// and screenshots' arguments, which say where to start themselves and
    /// must not meet what an earlier test left; its own argument turns it back
    /// on for the test of the thing itself. Nor in the host of the unit
    /// tests.
    static func keepsAcrossLaunches(_ what: Carried) -> Bool {
        #if DEBUG
            // Named here and not in the case, so that a release build
            // holds neither argument's name.
            let key =
                switch what {
                case .place: "FerryRestore"
                case .drafts: "FerryDrafts"
                }
            if UserDefaults.standard.bool(forKey: key) { return true }
            let given = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
            if given.keys.contains(where: { $0.hasPrefix("Ferry") }) { return false }
            if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil { return false }
        #endif
        return true
    }

    #if DEBUG
        /// Leaves word of how many of the tests' arguments this process was
        /// given, for the tests to compare with how many they sent
        /// (`FlowTestCase.launch`). As the state of a system notification,
        /// which the two processes share: nothing is on the screen for it.
        static func leaveReceipt() {
            let given = ProcessInfo.processInfo.arguments.dropFirst().filter { $0.hasPrefix("-Ferry") }.count
            say(UInt64(given), as: "com.roadwaffle.ferry.tests.launch-receipt")
        }

        /// Leaves word that the folders a test asked for are made, or could
        /// not be. Until then the lists show what an earlier test left.
        static func leaveSeedReceipt(made: Bool) {
            say(made ? 1 : 2, as: "com.roadwaffle.ferry.tests.launch-receipt.seed")
        }

        private static func say(_ state: UInt64, as name: String) {
            var token: Int32 = 0
            guard notify_register_check(name, &token) == NOTIFY_STATUS_OK else { return }
            notify_set_state(token, state)
        }
    #endif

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
    /// Over either core, the panes and folders the app was left in are
    /// forgotten: a test that was cut off leaves two panes behind.
    enum FreshStart {
        static func forgetPlacesIfAsked() {
            if Restoration.startsFresh { Restoration.forget() }
        }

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
            for key in ["FerryWelcomeDone", "FerryBackupPlace", "FerryBackupLacks", "FerryRestoreLeft"] {
                UserDefaults.standard.removeObject(forKey: key)
            }
        }
    }
#endif
