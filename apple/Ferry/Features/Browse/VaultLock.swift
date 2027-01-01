import FerryCore
import SwiftUI

// What becomes of an open file when its vault locks, and what keeps the
// vault from locking while someone is at work in the file (SPEC §10.5).

/// A file, or a zip opened as a folder, that was closed since its vault
/// locked: its folder says so.
struct ClosedByLock: Equatable {
    let locationId: Int64
    let reason: LockReason

    var words: LocalizedStringResource {
        switch reason {
        case .idle: "The vault locked because it was not used for a while. The file that was open here was closed."
        default: "The file that was open here was closed when the vault locked."
        }
    }
}

extension VaultStatus {
    /// What is known of it once it is locked.
    var locked: VaultStatus {
        VaultStatus(
            vault: vault, unlocked: false, cipher: nil, vaultUuid: nil, abilities: nil, idleSecs: nil,
            lockAfterSecs: lockAfterSecs, unaudited: unaudited, skippingUnreadable: false)
    }
}

extension ViewerRequest {
    /// Where its files are; for the entries of a zip, where the zip is.
    var locationId: Int64? { archive?.locationId ?? items.first?.locationId }
}

extension BrowsePane {
    /// Closes what is shown out of these places, without a question: what a
    /// locked vault held is not to be seen. Text that was not saved is kept
    /// in memory for when the file is opened again. Whether there was some
    /// that no folder underneath can tell of.
    func closeWhatIsIn(_ places: Set<Int64>, because reason: LockReason) -> Bool {
        var closed: Int64?
        var keepsText = false
        if let viewer, let place = viewer.locationId, places.contains(place) {
            keepsText = chrome.keepText != nil
            chrome.keepText?()
            chrome.keepText = nil
            chrome.holdsClose = false
            chrome.closeRequested = false
            chrome.afterClose = nil
            // What the viewer put over itself. Another sheet stays: the
            // vault may have been locked in it.
            if let id = sheet?.id, ViewerScreen.sheets.contains(id) { sheet = nil }
            askingToLeave = nil
            // At once: in the background the views may go much later, and
            // what is read aloud would go on behind the lock screen.
            for reader in chrome.readers.values { reader.forgetWords() }
            self.viewer = nil
            closed = place
        }
        let zip = path.firstIndex { route in
            if case .archive(let ref) = route { places.contains(ref.archive.locationId) } else { false }
        }
        if let zip, case .archive(let ref) = path[zip] {
            path.removeSubrange(zip...)
            closed = ref.archive.locationId
        }
        guard let closed else { return false }
        closedByLock = ClosedByLock(locationId: closed, reason: reason)
        return keepsText && !(current.map { places.contains($0.locationId) } ?? false)
    }
}

/// Tells the core that a vault is in use while a file of it is open: the
/// core counts what is asked of the vault, and a file that has been fetched
/// asks for nothing more (SPEC §10.5).
@MainActor
final class VaultUse {
    private let ask: (ItemPlace) -> Void
    private let now: () -> ContinuousClock.Instant
    private var told: [Int64: ContinuousClock.Instant] = [:]

    init(
        now: @escaping () -> ContinuousClock.Instant = { ContinuousClock().now }, ask: @escaping (ItemPlace) -> Void
    ) {
        self.now = now
        self.ask = ask
    }

    /// Asks for the file's details, which the vault itself answers.
    convenience init(core: any BrowseCore) {
        self.init { file in Task { _ = try? await core.stat(locationId: file.locationId, path: file.path) } }
    }

    /// Once a minute is enough for a vault that locks after ten; one that
    /// locks sooner is told of more often, by a tenth of its time.
    static func pause(lockAfter: UInt32) -> Duration { .seconds(min(60, max(1, Double(lockAfter) / 10))) }

    /// The person did something in this file.
    func used(_ file: ItemPlace, in vault: VaultStatus) {
        guard vault.unlocked, vault.lockAfterSecs > 0 else { return }
        let time = now()
        if let last = told[vault.vault.id], last.duration(to: time) < Self.pause(lockAfter: vault.lockAfterSecs) {
            return
        }
        told[vault.vault.id] = time
        ask(file)
    }

    /// Unlocked again, it begins anew.
    func forget(_ vault: Int64) { told[vault] = nil }
}

extension BrowseServices {
    /// A touch, a page turned, a key, a film that plays: a file being used.
    /// Of a file that is in no vault nothing is asked.
    func used(_ request: ViewerRequest) {
        guard [deck.main, deck.second].contains(where: { $0.viewer?.id == request.id }) else { return }
        let first = request.items.first.map { ItemPlace(locationId: $0.locationId, path: $0.path) }
        guard let place = request.archive ?? first, let id = insides[place.locationId],
            let vault = vaults.first(where: { $0.vault.id == id })
        else { return }
        vaultUse.used(place, in: vault)
    }

    /// Closes, in every pane, what is open out of a vault that has locked.
    func closeWhatIsIn(vault: Int64, because reason: LockReason) {
        let places = Set(insides.filter { $0.value == vault }.keys)
        for pane in [deck.main, deck.second] where pane.closeWhatIsIn(places, because: reason) {
            notice = String(localized: "The vault locked. Your unsaved changes are kept until Ferry is closed.")
        }
    }

    /// Whether text that was not saved waits for this place's vault to be
    /// unlocked. Its folder says so, and not of which file.
    func keepsText(in locationId: Int64) -> Bool {
        guard let vault = insides[locationId] else { return false }
        return EditorDrafts.memory.all().contains { insides[$0.locationId] == vault }
    }

    /// Ferry itself locked, and its vaults with it. At once, before the
    /// core's word of each: nothing may be there when the curtain lifts.
    func closeAllVaults() {
        for vault in Set(insides.values) { closeWhatIsIn(vault: vault, because: .appLock) }
    }
}
