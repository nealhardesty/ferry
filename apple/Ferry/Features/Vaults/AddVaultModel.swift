import FerryCore
import Observation
import SwiftUI

/// Adding a vault that already exists: one made by Cryptomator, or by Ferry
/// on another device (SPEC §10.3).
///
/// The folder is looked at before anything is asked: a folder with no vault,
/// an old vault and a vault of the newer format each get their own words.
@MainActor
@Observable
final class AddVaultModel {
    enum Finding: Equatable, Sendable {
        case notLooked
        case looking
        /// A vault Ferry can add.
        case found
        /// Something else, in words.
        case refused(Problem)
    }

    private let session: SetupSession

    var locationId: Int64? {
        didSet { if locationId != oldValue { finding = .notLooked } }
    }
    var name = ""
    private(set) var finding: Finding = .notLooked
    private(set) var problem: Problem?
    private(set) var isAdding = false
    /// The vault, once added. It is added locked.
    private(set) var added: VaultStatus?

    init(session: SetupSession, locationId: Int64? = nil) {
        self.session = session
        self.locationId = locationId
    }

    /// Locations a vault could be in: not the inside of a vault, and not one
    /// whose vault is already in Ferry.
    var locations: [LocationRecord] {
        session.storageLocations.filter { session.vault(storedIn: $0.id) == nil }
    }

    var location: LocationRecord? { locationId.flatMap { session.location($0) } }

    var canAdd: Bool {
        finding == .found && !name.trimmingCharacters(in: .whitespaces).isEmpty && !isAdding
    }

    /// Looks at the chosen folder.
    func look() async {
        guard let location else {
            finding = .notLooked
            return
        }
        finding = .looking
        problem = nil
        do {
            let detection = try await session.core.detectVault(locationId: location.id)
            guard location.id == locationId else { return }
            if let refusal = detection.problem {
                finding = .refused(refusal)
            } else {
                finding = .found
                if name.isEmpty { name = Self.suggestedName(for: location) }
            }
        } catch {
            guard location.id == locationId else { return }
            finding = .refused(VaultWords.problem(for: FerryError.from(error), storage: location.name))
        }
    }

    func add() async {
        guard canAdd, let locationId else { return }
        isAdding = true
        defer { isAdding = false }
        do {
            added = try await session.core.addVault(
                locationId: locationId, name: name.trimmingCharacters(in: .whitespaces))
            await session.refresh()
        } catch {
            problem = VaultWords.problem(for: FerryError.from(error), storage: location?.name)
        }
    }

    /// The folder's own name when the location is rooted in one, since that
    /// is what Cryptomator named the vault; otherwise the location's name.
    static func suggestedName(for location: LocationRecord) -> String {
        let last = location.path.split(separator: "/").last.map(String.init) ?? ""
        return last.isEmpty || location.kind == .device && last == "Documents" ? location.name : last
    }
}
