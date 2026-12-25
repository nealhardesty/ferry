import FerryCore
import Foundation
import Synchronization

/// The iCloud account, as much of it as the app asks by itself (SPEC §8.2):
/// whether it is there, and where Ferry's own folder in iCloud Drive is.
///
/// Everything about the *files* in an iCloud folder goes through the core,
/// which is handed `CloudDrive` for it (SystemCloudDrive.swift).
protocol ICloudAccount: Sendable {
    /// Whether this device is signed in to iCloud with iCloud Drive on.
    func isSignedIn() -> Bool
    /// Ferry's own folder in iCloud Drive, made if it was not there. `nil`
    /// when iCloud is not available. Slow the first time: never on the main
    /// thread.
    func ownFolder() async -> URL?
}

/// The real one.
struct SystemICloudAccount: ICloudAccount {
    /// The container's identifier, as the entitlements name it.
    static let container = "iCloud.com.roadwaffle.ferry"

    func isSignedIn() -> Bool {
        FileManager.default.ubiquityIdentityToken != nil
    }

    func ownFolder() async -> URL? {
        guard isSignedIn() else { return nil }
        // The first call sets the container up and may take seconds: Apple
        // asks for it off the main thread.
        return await Task.detached(priority: .userInitiated) { () -> URL? in
            guard let top = FileManager.default.url(forUbiquityContainerIdentifier: Self.container) else {
                return nil
            }
            // Only `Documents` shows in the Files app and in iCloud Drive.
            let documents = top.appending(path: "Documents", directoryHint: .isDirectory)
            do {
                try FileManager.default.createDirectory(at: documents, withIntermediateDirectories: true)
                return documents
            } catch {
                return nil
            }
        }.value
    }
}

#if DEBUG
    /// An account for previews and tests: signed in or not, with a folder
    /// on disk that plays the part of Ferry's container.
    struct PretendICloudAccount: ICloudAccount {
        var signedIn = true
        var folder: URL?

        func isSignedIn() -> Bool { signedIn }
        func ownFolder() async -> URL? { signedIn ? folder : nil }
    }
#endif
