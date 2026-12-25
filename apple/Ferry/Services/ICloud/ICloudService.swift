import CryptoKit
import FerryCore
import Foundation
import Synchronization

/// iCloud as this launch of the app has it: the account, the service the
/// core is handed for the files, and the watcher that tells the core what
/// iCloud changed by itself.
///
/// The system's, always, in a release build. A debug build launched with
/// `-FerryICloud pretend` uses a folder in the app's own storage that plays
/// the part, so that every screen can be walked, and the real core driven
/// through the same calls, on a simulator that is signed in to nothing.
/// `-FerryICloud absent` is a device with no account.
enum ICloud {
    private static let chosenAccount = Mutex<(any ICloudAccount)?>(nil)
    private static let chosenService = Mutex<CloudService?>(nil)

    static var account: any ICloudAccount {
        chosenAccount.withLock { held in
            if let held { return held }
            let made = makeAccount()
            held = made
            return made
        }
    }

    /// The one service of this process.
    static var service: CloudService {
        chosenService.withLock { held in
            if let held { return held }
            let made = makeService()
            held = made
            return made
        }
    }

    private static func makeAccount() -> any ICloudAccount {
        #if DEBUG
            switch LaunchArguments.string("FerryICloud") {
            case "pretend": return PretendICloudAccount(signedIn: true, folder: pretendFolder())
            case "absent": return PretendICloudAccount(signedIn: false)
            default: break
            }
        #endif
        return SystemICloudAccount()
    }

    private static func makeService() -> CloudService {
        #if DEBUG
            if LaunchArguments.string("FerryICloud") == "pretend" {
                let drive = PretendCloudDrive()
                if LaunchArguments.bool("FerryICloudSeed") { drive.seed(pretendFolder()) }
                return CloudService(pretend: drive)
            }
        #endif
        return CloudService(system: SystemCloudDrive())
    }

    #if DEBUG
        /// A folder whose path looks like the real container's, so that
        /// everything that goes by the path behaves as it will on a device.
        static func pretendFolder() -> URL {
            let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            let folder = support.appending(
                path: "Pretend/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents", directoryHint: .isDirectory)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            return folder
        }
    #endif
}

/// The service and its watcher, joined to a core (ARCHITECTURE §9.3).
final class CloudService: Sendable {
    let drive: any CloudDrive
    private let system: SystemCloudDrive?
    /// One for each core this service was handed to: one, in the app.
    private let told = Mutex<[@Sendable ([String]) -> Void]>([])
    private let watcher = Mutex<CloudWatcherBox?>(nil)

    init(system: SystemCloudDrive) {
        drive = system
        self.system = system
    }

    #if DEBUG
        init(pretend: PretendCloudDrive) {
            drive = pretend
            system = nil
            pretend.changed = { [weak self] paths in self?.tell(paths) }
        }
    #endif

    /// Hands the service to a core that has just started, **before** it
    /// lists a folder or runs a sync: until then a file that is not
    /// downloaded would look deleted (SPEC §8.2). Then begins watching.
    func attach(to core: Core) async {
        core.setCloudDrive(service: drive)
        told.withLock { $0.append({ paths in _ = core.cloudChanged(paths: paths) }) }
        guard let system else { return }
        let tell: @Sendable ([String]) -> Void = { [weak self] paths in self?.tell(paths) }
        let made = await MainActor.run { () -> CloudWatcherBox in
            let watcher = CloudWatcher(drive: system, changed: tell)
            watcher.start()
            return CloudWatcherBox(watcher: watcher)
        }
        watcher.withLock { $0 = made }
        if let locations = try? await core.locations() { await watch(locations) }
    }

    /// The locations there are now: the picked folders in iCloud Drive
    /// among them are watched, and every other watch is let go.
    func watch(_ locations: [LocationRecord]) async {
        guard let box = watcher.withLock({ $0 }) else { return }
        let folders = locations.filter { $0.kind == .device }.map(\.path)
        await MainActor.run { box.watcher.watch(folders: folders) }
    }

    private func tell(_ paths: [String]) {
        for tell in told.withLock({ $0 }) { tell(paths) }
    }
}

/// Carries the main actor's watcher through a lock.
private struct CloudWatcherBox: @unchecked Sendable {
    // Only ever used on the main actor.
    let watcher: CloudWatcher
}

#if DEBUG
    /// iCloud Drive played by a plain folder: what `-FerryICloud pretend`
    /// hands the core, and what the unit tests drive.
    ///
    /// It does what the documentation says iCloud does. A file that is not
    /// downloaded is a `.name.icloud` stand-in holding the file's name,
    /// size and date; its content is kept outside the folder until it is
    /// asked for; a download takes a moment and says how far it has got; a
    /// file can be marked as not uploaded yet, and a version as held back.
    /// Access goes through the real file coordinator, which works on any
    /// folder. **It proves the app and the core against the documentation,
    /// not against iCloud** (⚠ V-24).
    final class PretendCloudDrive: CloudDrive {
        struct Version: Sendable {
            var id: String
            var device: String
            var modified: Date
            var content: Data
        }

        private struct State {
            var downloading: [String: UInt8] = [:]
            var notUploaded: Set<String> = []
            var uploading: Set<String> = []
            var errors: [String: String] = [:]
            var versions: [String: [Version]] = [:]
            var downloads: [String] = []
            var evictions: [String] = []
            var held = false
            var pace: Duration = .milliseconds(900)
        }

        private let state = Mutex(State())
        private let tell = Mutex<(@Sendable ([String]) -> Void)?>(nil)
        let accesses = CoordinatedAccesses()

        /// Where changes are told: the core's `cloud_changed`.
        var changed: (@Sendable ([String]) -> Void)? {
            get { tell.withLock { $0 } }
            set { tell.withLock { $0 = newValue } }
        }

        // MARK: Arranging things

        /// How long a download takes. Zero in unit tests.
        var pace: Duration {
            get { state.withLock { $0.pace } }
            set { state.withLock { $0.pace = newValue } }
        }

        /// The names of what was asked for, in order.
        var downloads: [String] { state.withLock { $0.downloads } }
        var evictions: [String] { state.withLock { $0.evictions } }

        /// A download begun stays "downloading" until `finishDownloads`.
        func holdDownloads() { state.withLock { $0.held = true } }

        func finishDownloads() {
            let waiting = state.withLock { state -> [String] in
                state.held = false
                return Array(state.downloading.keys)
            }
            for path in waiting { arrive(path) }
        }

        func setProgress(_ percent: UInt8, of path: String) {
            state.withLock { $0.downloading[path] = percent }
            changed?([path])
        }

        /// A file that is here and that iCloud does not have yet.
        func setNotUploaded(_ path: String, uploading: Bool = false, error: String? = nil) {
            state.withLock { state in
                state.notUploaded.insert(path)
                if uploading { state.uploading.insert(path) }
                state.errors[path] = error
            }
            changed?([path])
        }

        func setUploaded(_ path: String) {
            state.withLock { state in
                state.notUploaded.remove(path)
                state.uploading.remove(path)
                state.errors[path] = nil
            }
            changed?([path])
        }

        /// A version iCloud holds back: another device's, written at the
        /// same time as this one's.
        func holdBack(_ version: Version, of path: String) {
            state.withLock { $0.versions[path, default: []].append(version) }
            changed?([path])
        }

        /// Puts a file in iCloud only: a stand-in in the folder, the
        /// content kept aside.
        func putInCloud(_ path: String, content: Data, modified: Date) throws {
            let url = URL(fileURLWithPath: path)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? FileManager.default.removeItem(at: url)
            try content.write(to: Self.kept(for: path))
            try Self.stub(name: url.lastPathComponent, size: UInt64(content.count), modified: modified)
                .write(to: ICloudNames.stubURL(for: url))
        }

        /// The folder as a new account's would be seen from a second
        /// device: one file here, one in iCloud only, one not uploaded
        /// yet, one with a version held back (`-FerryICloudSeed YES`).
        func seed(_ folder: URL) {
            let files = FileManager.default
            for old in (try? files.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? [] {
                try? files.removeItem(at: old)
            }
            let day = Date(timeIntervalSince1970: 1_781_000_000)
            func path(_ name: String) -> String { folder.appending(path: name).path(percentEncoded: false) }
            func write(_ name: String, _ text: String) {
                try? Data(text.utf8).write(to: folder.appending(path: name))
                try? files.setAttributes([.modificationDate: day], ofItemAtPath: path(name))
            }
            write("Notes.txt", "Here and in iCloud.\n")
            try? putInCloud(
                path("Minutes.txt"), content: Data("Kept in iCloud until asked for.\n".utf8), modified: day)
            write("Draft.txt", "Written a moment ago; iCloud does not have it yet.\n")
            write("Plan.txt", "This device's plan.\n")
            state.withLock { state in
                state.notUploaded = [path("Draft.txt")]
                state.versions[path("Plan.txt")] = [
                    Version(
                        id: "laptop-1", device: "Laptop", modified: day.addingTimeInterval(-3600),
                        content: Data("The laptop's plan.\n".utf8))
                ]
            }
        }

        // MARK: CloudDrive

        func covers(path: String) -> Bool { ICloudNames.isICloud(path: path) }

        func items(folder: String) async throws -> [CloudItem] {
            let url = URL(fileURLWithPath: folder, isDirectory: true)
            let listed: [URL]
            do {
                listed = try FileManager.default.contentsOfDirectory(
                    at: url, includingPropertiesForKeys: [.isDirectoryKey, .fileSizeKey, .contentModificationDateKey])
            } catch {
                throw CloudFailure.error(error, path: folder)
            }
            let names = Set(listed.map(\.lastPathComponent))
            return listed.compactMap { entry in
                if let real = ICloudNames.realName(forStub: entry.lastPathComponent), names.contains(real) {
                    return nil
                }
                return facts(entry)?.item
            }
        }

        func item(path: String) async throws -> CloudItem? {
            let url = URL(fileURLWithPath: path)
            if FileManager.default.fileExists(atPath: path) { return facts(url)?.item }
            let stub = ICloudNames.stubURL(for: url)
            if FileManager.default.fileExists(atPath: stub.path(percentEncoded: false)) { return facts(stub)?.item }
            return nil
        }

        func beginAccess(access: CloudAccess, path: String, otherPath: String?) async throws -> UInt64 {
            // A coordinated read of a file that is not here brings it
            // down first, and is granted when it has arrived.
            if access == .read, isInCloudOnly(path) {
                try await startDownload(path: path)
                while isInCloudOnly(path) {
                    try Task.checkCancellation()
                    try await Task.sleep(for: .milliseconds(20))
                }
            }
            return try await accesses.begin(access, path: path, otherPath: otherPath)
        }

        func endAccess(token: UInt64) { accesses.end(token) }

        func startDownload(path: String) async throws {
            guard isInCloudOnly(path) else {
                if FileManager.default.fileExists(atPath: path) { return }
                throw FerryError.NotFound(
                    detail: ErrorDetail(code: "store.not_found", retryable: false, path: path, message: nil))
            }
            let (begin, held, pace) = state.withLock { state -> (Bool, Bool, Duration) in
                let begin = state.downloading[path] == nil
                if begin {
                    state.downloading[path] = 0
                    state.downloads.append(FileNames.name(of: path))
                }
                return (begin, state.held, state.pace)
            }
            guard begin else { return }
            changed?([path])
            if held { return }
            if pace == .zero {
                arrive(path)
                return
            }
            Task.detached { [self] in
                for step in 1...3 {
                    try? await Task.sleep(for: pace / 4)
                    setProgress(UInt8(step * 25), of: path)
                }
                try? await Task.sleep(for: pace / 4)
                arrive(path)
            }
        }

        func evict(path: String) async throws {
            let url = URL(fileURLWithPath: path)
            guard FileManager.default.fileExists(atPath: path) else {
                if isInCloudOnly(path) { return }
                throw FerryError.NotFound(
                    detail: ErrorDetail(code: "store.not_found", retryable: false, path: path, message: nil))
            }
            if state.withLock({ $0.notUploaded.contains(path) }) {
                throw SystemCloudDrive.notUploaded(path, nil)
            }
            let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
            let kept = Self.kept(for: path)
            try? FileManager.default.removeItem(at: kept)
            do {
                try FileManager.default.moveItem(at: url, to: kept)
                try Self.stub(
                    name: url.lastPathComponent, size: UInt64(values?.fileSize ?? 0),
                    modified: values?.contentModificationDate ?? .now
                ).write(to: ICloudNames.stubURL(for: url))
            } catch {
                throw CloudFailure.error(error, path: path)
            }
            state.withLock { $0.evictions.append(url.lastPathComponent) }
            changed?([path])
        }

        func keepVersion(path: String, versionId: String, saveAs: String) async throws {
            guard let version = state.withLock({ $0.versions[path]?.first { $0.id == versionId } }) else {
                throw FerryError.NotFound(
                    detail: ErrorDetail(code: "cloud.version.gone", retryable: false, path: path, message: nil))
            }
            do {
                try version.content.write(to: URL(fileURLWithPath: saveAs), options: .withoutOverwriting)
                try FileManager.default.setAttributes([.modificationDate: version.modified], ofItemAtPath: saveAs)
            } catch {
                throw CloudFailure.error(error, path: saveAs)
            }
            state.withLock { $0.versions[path]?.removeAll { $0.id == versionId } }
        }

        // MARK: The pretence

        private func isInCloudOnly(_ path: String) -> Bool {
            let url = URL(fileURLWithPath: path)
            return !FileManager.default.fileExists(atPath: path)
                && FileManager.default.fileExists(atPath: ICloudNames.stubURL(for: url).path(percentEncoded: false))
        }

        private func facts(_ entry: URL) -> CloudFacts? {
            let standsFor = ICloudNames.realName(forStub: entry.lastPathComponent)
            let real = ICloudNames.realURL(for: entry)
            let path = real.path(percentEncoded: false)
            var facts = CloudFacts(name: standsFor ?? entry.lastPathComponent)
            if standsFor != nil {
                guard let stub = try? Data(contentsOf: entry) else { return nil }
                facts.isStandIn = true
                facts.size = ICloudNames.size(inStub: stub)
                facts.modified = ICloudNames.modified(inStub: stub)
            } else {
                guard
                    let values = try? entry.resourceValues(forKeys: [
                        .isDirectoryKey, .fileSizeKey, .contentModificationDateKey,
                    ])
                else { return nil }
                facts.isFolder = values.isDirectory ?? false
                facts.size = (values.fileSize).map { UInt64(max(0, $0)) }
                facts.modified = values.contentModificationDate
            }
            state.withLock { state in
                if let percent = state.downloading[path] {
                    facts.isDownloading = true
                    facts.percentDownloaded = Double(percent)
                }
                facts.isUploaded = !state.notUploaded.contains(path)
                facts.isUploading = state.uploading.contains(path)
                if facts.isStandIn {
                    facts.downloadError = state.errors[path]
                } else {
                    facts.uploadError = state.errors[path]
                }
                facts.conflicts = (state.versions[path] ?? []).map {
                    CloudVersion(
                        id: $0.id, modifiedMs: Int64(($0.modified.timeIntervalSince1970 * 1000).rounded()),
                        device: $0.device)
                }
            }
            return facts
        }

        /// The content takes the stand-in's place.
        private func arrive(_ path: String) {
            let url = URL(fileURLWithPath: path)
            let stub = ICloudNames.stubURL(for: url)
            let kept = Self.kept(for: path)
            let modified = (try? Data(contentsOf: stub)).flatMap(ICloudNames.modified(inStub:))
            if FileManager.default.fileExists(atPath: stub.path(percentEncoded: false)),
                !FileManager.default.fileExists(atPath: path)
            {
                if FileManager.default.fileExists(atPath: kept.path(percentEncoded: false)) {
                    try? FileManager.default.moveItem(at: kept, to: url)
                } else {
                    try? Data("from iCloud".utf8).write(to: url)
                }
                if let modified {
                    try? FileManager.default.setAttributes([.modificationDate: modified], ofItemAtPath: path)
                }
            }
            try? FileManager.default.removeItem(at: stub)
            state.withLock { $0.downloading[path] = nil }
            changed?([path])
        }

        /// A stand-in as the pretend drive writes it: the name, the size
        /// and the date of the file it stands for.
        static func stub(name: String, size: UInt64, modified: Date) throws -> Data {
            let plist: [String: Any] = [
                "NSURLNameKey": name, "NSURLFileSizeKey": size, "NSURLContentModificationDateKey": modified,
            ]
            return try PropertyListSerialization.data(fromPropertyList: plist, format: .binary, options: 0)
        }

        /// Where the content of a file that is "in iCloud" is kept:
        /// outside every folder, so that no listing shows it.
        private static func kept(for path: String) -> URL {
            // A name of its own for each path, and short: a path flattened
            // into a name is longer than a name may be.
            let digest = SHA256.hash(data: Data(path.utf8))
            let name = digest.prefix(12).map { String(format: "%02x", $0) }.joined()
            let folder = FileManager.default.temporaryDirectory.appending(path: "pretend-icloud")
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            return folder.appending(path: name)
        }
    }
#endif
