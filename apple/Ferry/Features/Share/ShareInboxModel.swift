import FerryCore
import Foundation
import Observation

/// The app's side of Save to Ferry (SPEC §19.1, §21.6): takes what the
/// share extension left in the inbox and files it through the transfer
/// queue, asking where when the extension was not told.
@MainActor
@Observable
final class ShareInboxModel {
    let core: any CoreClient
    let container: URL?

    /// Parcels that need a place chosen, oldest first.
    private(set) var asking: [ShareInbox.Parcel] = []
    /// Why a parcel that had a place is being asked about after all.
    private(set) var problem: [UUID: FerryError] = [:]
    /// One line about what was just filed, for a banner.
    var notice: String?
    /// The user said "Later": nothing is asked again until the app is
    /// next brought to the front.
    private(set) var putOff = false

    private var collecting = false

    init(core: any CoreClient, container: URL? = ShareInboxModel.launchContainer()) {
        self.core = core
        self.container = container
    }

    /// The parcel to ask about now.
    var current: ShareInbox.Parcel? { putOff ? nil : asking.first }

    /// Reads the inbox and files every parcel that says where it goes.
    /// Called each time the app comes to the front, unlocked.
    func collect(locations: [LocationRecord]) async {
        guard let container, !collecting else { return }
        collecting = true
        defer { collecting = false }
        putOff = false
        // Reading a directory and its manifests: off the main actor.
        let parcels = await Task.detached { ShareInbox.parcels(in: container) }.value
        var waiting: [ShareInbox.Parcel] = []
        var filed = 0
        var places: Set<String> = []
        for parcel in parcels {
            // The file Google offers for a client ID, or the ID as text,
            // shared to Ferry: it goes to the Google Drive wizard (SPEC
            // §8.5). With no place chosen for it, that is all it was
            // shared for, and it is not asked about or kept.
            if let found = await Task.detached(operation: { Self.clientID(in: parcel) }).value {
                onClientID(found)
                if parcel.manifest.destination == nil {
                    ShareInbox.remove(parcel)
                    continue
                }
            }
            guard let destination = parcel.manifest.destination,
                let location = locations.first(where: { $0.id == destination.locationId }),
                problem[parcel.id] == nil
            else {
                waiting.append(parcel)
                continue
            }
            guard destination.isStill(in: location) else {
                problem[parcel.id] = .Conflict(
                    detail: ErrorDetail(
                        code: LedElsewhere.code, retryable: false, path: destination.path, message: nil))
                waiting.append(parcel)
                continue
            }
            // Counted first: once filed, the parcel's files are gone.
            let count = parcel.files.count
            do {
                try await file(parcel, to: ItemPlace(locationId: destination.locationId, path: destination.path))
                filed += count
                places.insert(destination.label)
            } catch {
                // A locked vault, a place that is gone: ask instead.
                problem[parcel.id] = FerryError.from(error)
                waiting.append(parcel)
            }
        }
        asking = waiting
        if filed > 0 {
            let place = places.count == 1 ? places.first ?? "" : String(localized: "the folders you chose")
            notice = SyncFormat.inflected("Saving ^[\(filed) shared item](inflect: true) to \(place).")
        }
    }

    /// What is done with a client ID found in the inbox. The app's sends
    /// it to the wizard; a test's remembers it.
    var onClientID: @MainActor (GoogleClientID) -> Void = { AppRouter.shared.go(.driveSetup($0)) }

    /// The Google client ID a parcel is, when it is one thing and that
    /// thing is the file Google offers or a short text holding an ID. A
    /// parcel of several things, or of anything large, is never read.
    nonisolated static func clientID(in parcel: ShareInbox.Parcel) -> GoogleClientID? {
        guard parcel.files.count == 1, let file = parcel.files.first,
            ["plist", "txt", "json"].contains(file.pathExtension.lowercased()),
            let size = try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= 64 * 1024,
            let data = try? Data(contentsOf: file)
        else { return nil }
        return GoogleClientID(file: data)
    }

    /// Files a parcel the user has now chosen a place for.
    func choose(_ place: ItemPlace, for parcel: ShareInbox.Parcel, named label: String) async {
        do {
            let count = parcel.files.count
            try await file(parcel, to: place)
            problem[parcel.id] = nil
            asking.removeAll { $0.id == parcel.id }
            notice = SyncFormat.inflected("Saving ^[\(count) shared item](inflect: true) to \(label).")
        } catch {
            problem[parcel.id] = FerryError.from(error)
        }
    }

    func discard(_ parcel: ShareInbox.Parcel) {
        ShareInbox.remove(parcel)
        problem[parcel.id] = nil
        asking.removeAll { $0.id == parcel.id }
    }

    func later() {
        putOff = true
    }

    /// Hands the files to the transfer queue. `importFiles` copies them
    /// into Ferry's own staging before it returns, so the parcel can go as
    /// soon as it has: from there the queue owns them, and a failure shows
    /// in Transfers like any other.
    private func file(_ parcel: ShareInbox.Parcel, to place: ItemPlace) async throws {
        let files = parcel.files
        guard !files.isEmpty else {
            ShareInbox.remove(parcel)
            return
        }
        _ = try await core.importFiles(files, to: place)
        ShareInbox.remove(parcel)
    }

    // MARK: What the extension may offer

    /// Writes the list of places the extension offers. With the app lock
    /// on, the list is removed instead: the names of a person's places are
    /// not left where the lock does not cover them (SPEC §14.3), and the
    /// extension then only offers "Decide in Ferry". Vaults are never
    /// listed: one is only writable while unlocked.
    ///
    /// `shareTops`: servers whose top holds only shares. Nothing can be put
    /// there, so they are not offered; a favourite inside one is.
    func publish(
        places: [LocationRecord], favourites: [FavouritePlace], names: (Int64) -> String, appLock: Bool,
        shareTops: Set<Int64> = []
    ) {
        guard let container else { return }
        guard !appLock else {
            Task.detached { ShareInbox.writeDestinations(nil, in: container) }
            return
        }
        let open = places.filter { $0.kind != .vault }
        var offered: [ShareInbox.Place] = favourites.filter { favourite in
            favourite.isFolder && open.contains { $0.id == favourite.locationId }
                && !(favourite.path.isEmpty && shareTops.contains(favourite.locationId))
        }.map { favourite in
            ShareInbox.Place(
                locationId: favourite.locationId, path: favourite.path, name: favourite.name,
                detail: names(favourite.locationId), symbol: "star", isFavourite: true,
                place: open.first { $0.id == favourite.locationId }?.placeNumber)
        }
        offered += open.filter { !shareTops.contains($0.id) }.map { location in
            ShareInbox.Place(
                locationId: location.id, path: "", name: names(location.id), detail: nil,
                symbol: PlaceSymbol.name(for: location, vault: nil), isFavourite: false,
                place: location.placeNumber)
        }
        Task.detached {
            let last = ShareInbox.readDestinations(in: container)?.last
            ShareInbox.writeDestinations(
                ShareInbox.Destinations(written: Date(), places: offered, last: last), in: container)
        }
    }

    // MARK: Launch

    /// The app group container; or, for `-FerryShareInbox sample` in a
    /// debug build, a folder of its own holding one shared note with no
    /// place chosen. For the interface tests; a person never sets it.
    nonisolated static func launchContainer() -> URL? {
        #if DEBUG
            if LaunchArguments.string("FerryShareInbox") == "sample" {
                let folder = FileManager.default.temporaryDirectory.appendingPathComponent(
                    "share-inbox-\(UUID().uuidString)", isDirectory: true)
                if var draft = try? ShareInbox.begin(in: folder) {
                    try? draft.add(data: Data("Tide tables for Thursday.\n".utf8), named: "Shared note.txt")
                    _ = try? ShareInbox.seal(draft, destination: nil, in: folder)
                }
                return folder
            }
        #endif
        return ShareInbox.container()
    }
}

extension ShareInbox.Destination {
    /// Whether the folder that was chosen is the one this location still
    /// leads to (SPEC §6.19).
    func isStill(in location: LocationRecord) -> Bool {
        location.id == locationId && location.placeNumber == place ?? 0
    }
}

/// The connection or the folder of a location was changed, and what was
/// meant for it waits for a person (SPEC §6.19).
enum LedElsewhere {
    /// The core's code for it (`ferry_db::LED_ELSEWHERE`).
    static let code = "led_elsewhere"
}
