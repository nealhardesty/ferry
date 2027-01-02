import FerryCore
import Observation
import SwiftUI

/// Settings › Backup (SPEC §13): where the copies go, what is in them, and
/// how the last one went.
@MainActor
@Observable
final class BackupModel {
    private let session: SetupSession
    private var core: any CoreClient { session.core }
    private var maker: BackupMaker { session.backups }

    private(set) var place: BackupPlace?
    private(set) var status: BackupStatus?
    private(set) var hasPassphrase = false
    private(set) var loaded = false
    /// What the last copy does not hold.
    private(set) var lacks: [BackupLacks] = []
    private(set) var isWorking = false
    var problem: Problem?
    /// The copy the share sheet has. Removed when it closes.
    var shared: SharedCopy?

    /// The passphrase being typed, and again. Emptied as soon as it is kept.
    var passphrase = ""
    var again = ""
    /// Change the Passphrase was tapped.
    var changesPassphrase = false

    struct SharedCopy: Identifiable {
        let id = UUID()
        var file: URL
    }

    init(session: SetupSession) { self.session = session }

    // MARK: The two switches

    var passwords: Bool { session.settings.value(.backupPasswords) }
    var protect: Bool { session.settings.value(.backupProtect) }

    func set(passwords: Bool) async { await session.settings.set(.backupPasswords, to: passwords) }

    func set(protect: Bool) async {
        await session.settings.set(.backupProtect, to: protect)
        if !protect { forgetTyped() }
    }

    /// Passwords in a file anyone can open: said once, in one line, and
    /// never in the way (the owner's decision, SPEC §13).
    var saysPasswordsAreOpen: Bool { passwords && !protect }

    // MARK: The passphrase

    enum Typed: Equatable {
        case nothing
        case half
        case different
        case same
    }

    var typed: Typed {
        if passphrase.isEmpty && again.isEmpty { return .nothing }
        if passphrase == again { return .same }
        // Said once the second is as long as the first, not at each letter.
        return again.count >= passphrase.count ? .different : .half
    }

    var asksForPassphrase: Bool { protect && (!hasPassphrase || changesPassphrase) }

    /// Whether a copy can be made as things stand, with what was typed.
    var canMake: Bool { !isWorking && (!protect || (asksForPassphrase ? typed == .same : hasPassphrase)) }

    func forgetTyped() {
        passphrase = ""
        again = ""
        changesPassphrase = false
    }

    /// Keeps what was typed, when it is asked for and typed twice.
    @discardableResult
    func keepTyped() async -> Bool {
        guard asksForPassphrase else { return true }
        guard typed == .same else { return false }
        do {
            try await core.keepBackupPassphrase(passphrase)
            hasPassphrase = true
            forgetTyped()
            return true
        } catch {
            problem = Problem(FerryError.from(error))
            return false
        }
    }

    // MARK: Where

    func load() async {
        place = session.services.defaults.backupPlace
        lacks = session.services.defaults.backupAsked
        status = try? await core.backupStatus()
        hasPassphrase = (try? await core.hasBackupPassphrase()) ?? false
        loaded = true
    }

    /// The first copy is made at once when nothing more is needed for it.
    func use(_ place: BackupPlace) async {
        session.services.defaults.backupPlace = place
        self.place = place
        problem = nil
        if canMake { await makeNow() }
    }

    func pickFolder() async {
        guard let url = await session.services.asking.pick(startingAt: nil) else { return }
        do {
            let adopted = try session.services.access.adopt(url)
            await use(.picked(bookmark: adopted.bookmark, name: adopted.name))
        } catch {
            problem = Problem(
                "Ferry could not open that folder.", advice: "Choose it again, or choose another.",
                error: FerryError.from(error))
        }
    }

    /// No more copies. Those that were made stay where they are.
    func stop() {
        session.services.defaults.backupPlace = nil
        place = nil
        problem = nil
    }

    var offersICloud: Bool { session.iCloudAvailable }

    /// The place in words: what a person would look for in Files.
    var placeName: String? {
        switch place {
        case nil: nil
        case .iCloud: String(localized: "iCloud Drive › Ferry › Backups")
        case .picked(_, let name): name
        case .location(let id, let path):
            ([session.location(id)?.name ?? String(localized: "A location that was removed")]
                + path.split(separator: "/").map(String.init)).joined(separator: " › ")
        }
    }

    /// A folder that goes when Ferry is deleted is no place to rely on.
    var goesWithFerry: Bool {
        if case .location(let id, _) = place { return id == session.ownFolderId }
        return false
    }

    /// Copies are made by themselves only while Ferry is on the screen.
    var onlyWhileOpen: Bool { place.map { !$0.isOpenInBackground(session.locations) } ?? false }

    // MARK: Making one

    func makeNow() async {
        guard place != nil, !isWorking, await keepTyped() else { return }
        isWorking = true
        problem = nil
        do {
            try await maker.make()
        } catch {
            problem = Problem(FerryError.from(error))
        }
        await load()
        isWorking = false
    }

    /// Writes a copy for the share sheet: it goes where the person says,
    /// and the schedule does not count it.
    func share() async {
        guard !isWorking, await keepTyped() else { return }
        isWorking = true
        defer { isWorking = false }
        problem = nil
        do {
            let copy = try await maker.writeTemporary()
            lacks = copy.written.askedFor.map(BackupLacks.init)
            shared = SharedCopy(file: copy.file)
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    func doneSharing(_ copy: SharedCopy) {
        BackupMaker.discard(copy.file)
        shared = nil
    }

    /// Why the last copy Ferry made by itself failed, when nothing newer
    /// worked. Not shown beside the same thing said by Back Up Now.
    var lastFailure: FerryError? {
        guard problem == nil, let code = status?.failedCode else { return nil }
        let detail = ErrorDetail(code: code, retryable: true, path: nil, message: code)
        return code.contains("unreachable") || code == BackupMaker.away
            ? .Unreachable(detail: detail)
            : code.hasPrefix("vault.") || code.contains("locked")
                ? .Locked(detail: detail) : .Internal(detail: detail)
    }
}
