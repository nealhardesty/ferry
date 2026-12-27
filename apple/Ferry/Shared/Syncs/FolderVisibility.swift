import FerryCore
import SwiftUI

/// Moving a sync's folder between the two places on this device that
/// are Ferry's (SPEC §19.6): **hidden from other apps**
/// (`Application Support/Private/‹name›`) and **in the Files app**
/// (`Documents/‹name›`, shown as On My iPhone › Ferry › ‹name›).
///
/// The folder is renamed across, on one volume, so nothing is copied.
/// The location keeps its number and only its path changes
/// (`update_location_bookmark` with a path), so every sync that uses it
/// keeps what it knows: the next run is not a first run, and with the
/// same files in the same places it copies nothing.
enum FolderVisibility {
    enum Direction: Equatable, Sendable {
        /// Out of the hidden place, into Documents.
        case show
        /// Out of Documents, into the hidden place.
        case hide
    }

    enum Refusal: Error, Equatable {
        case notMovable
    }

    /// Which way a location can be moved, if either. A hidden one can be
    /// shown. A folder at the top of Ferry's Documents that is a location
    /// of its own (which is what a shown one becomes) can be hidden.
    /// Ferry's own folder itself, a picked folder and a sync's folder
    /// inside another place cannot.
    static func direction(for location: LocationRecord, documents: String, support: String) -> Direction? {
        guard location.kind == .device, !location.hasBookmark, !location.hidden else { return nil }
        if let below = PickedFolderName.below(location.path, in: support + "/Private"), !below.isEmpty,
            !below.contains("/")
        {
            return .show
        }
        if let below = PickedFolderName.below(location.path, in: documents), !below.isEmpty, !below.contains("/") {
            return .hide
        }
        return nil
    }

    /// A name nothing in the folder has yet: "Photos", then "Photos 2".
    static func freeName(_ wanted: String, taken: [String]) -> String {
        let used = Set(taken.map { $0.lowercased() })
        var name = wanted
        var number = 2
        while used.contains(name.lowercased()) {
            name = "\(wanted) \(number)"
            number += 1
        }
        return name
    }

    /// The folder's name without the words Ferry adds to a hidden one.
    static func plainName(_ name: String) -> String {
        for suffix in [" (Hidden from Other Apps)", " (Private in Ferry)"] where name.hasSuffix(suffix) {
            return String(name.dropLast(suffix.count))
        }
        return name
    }

    /// Where the folder goes: the path, and the name the location gets.
    static func destination(
        for location: LocationRecord, _ direction: Direction, documents: String, support: String, taken: [String]
    ) -> (path: String, name: String) {
        let folder = freeName(FileNames.name(of: location.path), taken: taken)
        func trimmed(_ path: String) -> String { path.hasSuffix("/") ? String(path.dropLast()) : path }
        switch direction {
        case .show: return (trimmed(documents) + "/" + folder, plainName(location.name))
        case .hide:
            return (
                trimmed(support) + "/Private/" + folder,
                String(localized: "\(plainName(location.name)) (Hidden from Other Apps)")
            )
        }
    }

    /// Moves the folder and tells the core where it is now. Refused while
    /// a sync that uses the location runs. If the core will not take the
    /// new path, the folder is put back where it was.
    @MainActor
    static func move(_ location: LocationRecord, core: any CoreClient, files: FileManager = .default) async throws
        -> LocationRecord
    {
        let folders = try await core.folders()
        guard
            let direction = direction(
                for: location, documents: folders.documentsDir, support: folders.supportDir)
        else { throw Refusal.notMovable }
        let syncs = try await core.syncs()
        let running = Set(await core.runningSyncs().filter { !$0.isFinished() }.map { $0.syncId() })
        // A run under way is stopped first, and started again afterwards
        // from where the folder then is: never a refusal.
        let users = syncs.filter { sync in
            ([sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)).contains(location.id)
        }
        var stopped: [Int64] = []
        for sync in users where sync.running || running.contains(sync.sync.id) {
            if let handle = await core.runningSyncs().first(where: { $0.syncId() == sync.sync.id && !$0.isFinished() })
            {
                handle.cancel()
                _ = try? await handle.wait()
            }
            stopped.append(sync.sync.id)
        }
        defer {
            let again = stopped
            Task { for id in again { _ = try? await core.startSync(id: id, trigger: .manual) } }
        }
        let parent =
            direction == .show
            ? folders.documentsDir : folders.supportDir + (folders.supportDir.hasSuffix("/") ? "" : "/") + "Private"
        try files.createDirectory(atPath: parent, withIntermediateDirectories: true)
        let taken = (try? files.contentsOfDirectory(atPath: parent)) ?? []
        let target = destination(
            for: location, direction, documents: folders.documentsDir, support: folders.supportDir, taken: taken)
        try files.moveItem(atPath: location.path, toPath: target.path)
        do {
            var moved = try await core.updateLocationBookmark(id: location.id, bookmark: nil, path: target.path)
            if moved.name != target.name,
                let renamed = try? await core.renameLocation(id: location.id, name: target.name)
            {
                moved = renamed
            }
            return moved
        } catch {
            try? files.moveItem(atPath: target.path, toPath: location.path)
            throw error
        }
    }
}

/// "Show in Files (Move to On My iPhone)" on a hidden folder, and "Hide
/// from Other Apps" on one that was shown: a button, the question it
/// asks, and what it says when it is done.
struct FolderVisibilityButton: View {
    @Environment(AppModel.self) private var app
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    let location: LocationRecord?
    var trigger: Binding<Bool> = .constant(false)

    @State private var direction: FolderVisibility.Direction?
    @State private var asks = false
    @State private var outcome: String?
    @State private var problem: Problem?

    var body: some View {
        Group {
            if let location, let direction {
                Button {
                    asks = true
                } label: {
                    Label(
                        direction == .show
                            ? "Show in Files (Move to \(SetupSession.ownFolderName))" : "Hide from Other Apps",
                        systemImage: direction == .show ? "eye" : "eye.slash")
                }
                .accessibilityIdentifier(direction == .show ? "visibility.show" : "visibility.hide")
                .confirmationDialog(
                    direction == .show ? "Move this folder into the Files app?" : "Hide this folder from other apps?",
                    isPresented: $asks, titleVisibility: .visible
                ) {
                    Button(direction == .show ? "Move to \(SetupSession.ownFolderName)" : "Hide It") {
                        Task { await move(location) }
                    }
                    .accessibilityIdentifier("visibility.confirm")
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text(
                        direction == .show
                            ? "The folder moves to \(SetupSession.ownFolderName) › Ferry, where the Files app and other apps can open it. Its syncs carry on as they were; one that is running now is stopped first and started again afterwards."
                            : "The folder moves to where only Ferry can see it. It leaves the Files app, and other apps can no longer open it. Its syncs carry on as they were; one that is running now is stopped first and started again afterwards."
                    )
                }
            }
        }
        .task(id: location?.path) { await look() }
        .onChange(of: trigger.wrappedValue) { _, asked in
            guard asked else { return }
            trigger.wrappedValue = false
            asks = direction != nil
        }
        .alert(
            "Done", isPresented: Binding(get: { outcome != nil }, set: { if !$0 { outcome = nil } }),
            presenting: outcome
        ) { _ in
            Button("OK", role: .cancel) {}
        } message: { text in
            Text(verbatim: text)
        }
        .problemAlert($problem)
    }

    private func look() async {
        guard let location, let folders = try? await app.core.folders() else {
            direction = nil
            return
        }
        direction = FolderVisibility.direction(
            for: location, documents: folders.documentsDir, support: folders.supportDir)
    }

    private func move(_ location: LocationRecord) async {
        do {
            let moved = try await FolderVisibility.move(location, core: app.core)
            await setup?.refresh()
            await syncs?.reloadPlaces()
            await syncs?.refresh()
            outcome = PlaceWhere.of(moved).sentence
        } catch FolderVisibility.Refusal.notMovable {
            problem = Problem("This folder cannot be moved from here.")
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}
