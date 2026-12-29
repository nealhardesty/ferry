import FerryCore
import Observation
import SwiftUI

/// The conflict inbox (SPEC §6.7): what waits for a decision, and what was
/// settled lately. One sync's, or everyone's.
@MainActor
@Observable
final class ConflictsModel {
    let core: any CoreClient
    let syncId: Int64?

    private(set) var open: [ConflictRecord] = []
    private(set) var settled: [ConflictRecord] = []
    private(set) var loaded = false
    private(set) var failure: FerryError?
    /// The conflict a choice is being carried out for.
    private(set) var resolving: Int64?
    var problem: Problem?
    /// Whether a sync keeps no trash: set by the screen, which knows the syncs.
    var withoutTrash: (Int64) -> Bool = { _ in false }
    /// The question asked before a version is deleted permanently.
    struct Asking: Identifiable, Equatable {
        let id: Int64
        var name: String
    }
    var asking: Asking? {
        didSet { if asking == nil { answer(false) } }
    }
    @ObservationIgnored private var asked: CheckedContinuation<Bool, Never>?

    func answer(_ agreed: Bool) {
        guard let waiting = asked else { return }
        asked = nil
        asking = nil
        waiting.resume(returning: agreed)
    }

    init(core: any CoreClient, syncId: Int64?) {
        self.core = core
        self.syncId = syncId
    }

    func load() async {
        do {
            var all: [ConflictRecord] = []
            var after: Int64?
            repeat {
                let page = try await core.conflicts(syncId: syncId, openOnly: false, after: after, limit: 100)
                all += page.conflicts
                after = page.next
            } while after != nil && all.count < 1000
            open = all.filter(\.open)
            settled = all.filter { !$0.open }
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }

    /// Whether a choice can be made for a conflict. Where a folder is
    /// involved, only keeping both is possible.
    static func allows(_ choice: ConflictChoice, for conflict: ConflictRecord) -> Bool {
        if conflict.isFolder { return choice == .keepBoth }
        switch choice {
        case .keepHub: return conflict.hub.size != nil
        case .keepTarget: return conflict.target.size != nil
        case .keepBoth: return true
        }
    }

    /// Carries out a choice. The files are looked at afresh by the core; the
    /// copy that is not kept goes to trash.
    func resolve(_ conflict: ConflictRecord, _ choice: ConflictChoice) async {
        guard resolving == nil else { return }
        // With the sync's trash off, the version not kept is deleted, not
        // kept for a while: that is asked once, plainly.
        if choice != .keepBoth, withoutTrash(conflict.syncId) {
            let agreed = await withCheckedContinuation { (waiting: CheckedContinuation<Bool, Never>) in
                asked = waiting
                asking = Asking(id: conflict.id, name: FileNames.name(of: conflict.path))
            }
            guard agreed else { return }
        }
        resolving = conflict.id
        defer { resolving = nil }
        do {
            let settled = try await core.resolveConflict(id: conflict.id, choice: choice)
            if !settled {
                problem = Problem(
                    "The files changed while you were deciding.",
                    advice: "Nothing was done. The next run looks at them again, and asks again if it still has to.")
            }
        } catch {
            let error = FerryError.from(error)
            problem =
                error.code == SyncCode.conflictNeedsKeepBoth
                ? Problem(
                    "A folder is involved, so both have to be kept.",
                    advice: "Choose Keep Both. Then tidy the two by hand in Browse.", error: error) : Problem(error)
        }
        await load()
    }
}

/// The one question before a conflict is resolved by deleting a version:
/// asked only when the sync keeps no trash (SPEC §6.7).
private struct DeletingAVersion: ViewModifier {
    @Bindable var model: ConflictsModel
    let syncs: SyncsSession

    func body(content: Content) -> some View {
        content
            .confirmationDialog(
                Text("Delete the other version of “\(model.asking?.name ?? "")”?"),
                isPresented: Binding(get: { model.asking != nil }, set: { if !$0 { model.asking = nil } }),
                titleVisibility: .visible
            ) {
                Button("Keep This One and Delete the Other", role: .destructive) { model.answer(true) }
                    .accessibilityIdentifier("conflict.delete.confirm")
                Button("Cancel", role: .cancel) { model.answer(false) }
            } message: {
                Text(
                    "This sync keeps no trash, so the version you do not keep is deleted permanently. Keep Both deletes nothing."
                )
            }
            .onAppear {
                let syncs = syncs
                model.withoutTrash = { id in syncs.sync(id)?.sync.settings.useTrash == false }
            }
    }
}

extension View {
    func deletingAVersion(_ model: ConflictsModel, _ syncs: SyncsSession) -> some View {
        modifier(DeletingAVersion(model: model, syncs: syncs))
    }
}
