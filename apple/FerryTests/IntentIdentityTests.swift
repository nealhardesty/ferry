import AppIntents
import Foundation
import Testing

@testable import Ferry

// What a saved shortcut or automation holds on to (SPEC §21.1).
//
// The Shortcuts app stores an action by its intent's persistent identifier,
// which is the Swift type's name unless the type says otherwise
// (`PersistentlyIdentifiable.persistentIdentifier`), and each of its values
// by the parameter's property name. An entity's properties and an enum's
// cases are stored by their names too. The titles a person reads ("Sync Now",
// "Sync Everything Due") are free to change; these names are not: renaming
// one silently breaks every automation made with it.
//
// The names are checked twice: as the framework reports them at run time,
// and as the build wrote them into the app, which is what the system reads.

@Suite("The Shortcuts actions keep their identifiers")
struct IntentIdentityTests {
    /// Every action, by identifier, with its parameters in order.
    static let actions: [String: [String]] = [
        "RunSyncIntent": ["sync"],
        "RunDueSyncsIntent": [],
        "GetSyncStatusIntent": ["sync"],
        "LockVaultIntent": ["vault"],
        "LockAllVaultsIntent": [],
        "UnlockVaultIntent": ["vault"],
        "OpenFolderIntent": ["folder"],
        "SaveToFerryIntent": ["files", "folder"],
        "StopSyncIntent": ["syncId"],
    ]

    /// Every value a shortcut can read from a result, by entity.
    static let entities: [String: [String]] = [
        "SyncEntity": [],
        "VaultEntity": [],
        "FavouriteEntity": [],
        "SyncRunResult": ["outcome", "name", "reason", "files", "conflicts", "hadIssues", "summary"],
        "DueRunResult": ["ran", "waiting", "failed", "needApproval", "summary"],
        "SyncStatusResult": [
            "name", "state", "stateWords", "lastRun", "lastResult", "nextRun", "conflicts", "issues", "summary",
        ],
    ]

    static let outcomes = ["ran", "nothingToDo", "waiting", "needsApproval", "failed"]

    @Test("each intent's persistent identifier is its type's name, as when it shipped")
    func persistentIdentifiers() {
        #expect(RunSyncIntent.persistentIdentifier == "RunSyncIntent")
        #expect(RunDueSyncsIntent.persistentIdentifier == "RunDueSyncsIntent")
        #expect(GetSyncStatusIntent.persistentIdentifier == "GetSyncStatusIntent")
        #expect(LockVaultIntent.persistentIdentifier == "LockVaultIntent")
        #expect(LockAllVaultsIntent.persistentIdentifier == "LockAllVaultsIntent")
        #expect(UnlockVaultIntent.persistentIdentifier == "UnlockVaultIntent")
        #expect(OpenFolderIntent.persistentIdentifier == "OpenFolderIntent")
        #expect(SaveToFerryIntent.persistentIdentifier == "SaveToFerryIntent")
        #expect(StopSyncIntent.persistentIdentifier == "StopSyncIntent")
        #expect(SyncEntity.persistentIdentifier == "SyncEntity")
        #expect(VaultEntity.persistentIdentifier == "VaultEntity")
        #expect(FavouriteEntity.persistentIdentifier == "FavouriteEntity")
        #expect(SyncOutcomeValue.persistentIdentifier == "SyncOutcomeValue")
    }

    @Test("the outcome a shortcut branches on keeps its raw values")
    func outcomeCases() {
        #expect(SyncOutcomeValue.allCases.map(\.rawValue) == Self.outcomes)
    }

    @Test("the titles are the glossary's, and the identifiers did not follow them")
    func titlesChangedIdentifiersDidNot() {
        #expect(String(localized: RunSyncIntent.title) == "Sync Now")
        #expect(String(localized: RunDueSyncsIntent.title) == "Sync Everything Due")
        #expect(String(localized: StopSyncIntent.title) == "Stop Sync")
    }

    /// The metadata the build extracted into the app: what the system and
    /// the Shortcuts app actually read.
    private func metadata() throws -> [String: Any] {
        let url = try #require(
            Bundle.main.url(forResource: "extract", withExtension: "actionsdata", subdirectory: "Metadata.appintents"),
            "the app holds no extracted App Intents metadata")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require(object as? [String: Any])
    }

    @Test("the app's extracted metadata lists exactly these actions and parameters")
    func extractedActions() throws {
        let actions = try #require(try metadata()["actions"] as? [String: [String: Any]])
        var found: [String: [String]] = [:]
        for (key, action) in actions {
            #expect(action["identifier"] as? String == key)
            let parameters = action["parameters"] as? [[String: Any]] ?? []
            found[key] = parameters.compactMap { $0["name"] as? String }
        }
        // The Live Activity's Stop button lives in the widget extension as
        // well; the app's own metadata lists it because the type is shared.
        #expect(found == Self.actions)
    }

    @Test("the app's extracted metadata lists exactly these entities, properties and cases")
    func extractedEntities() throws {
        let data = try metadata()
        let entities = try #require(data["entities"] as? [String: [String: Any]])
        var found: [String: [String]] = [:]
        for (key, entity) in entities {
            let properties = entity["properties"] as? [[String: Any]] ?? []
            found[key] = properties.compactMap { $0["identifier"] as? String }
        }
        #expect(found == Self.entities)

        let enums = try #require(data["enums"] as? [[String: Any]])
        let outcome = try #require(enums.first { $0["identifier"] as? String == "SyncOutcomeValue" })
        let cases = outcome["cases"] as? [[String: Any]] ?? []
        #expect(cases.compactMap { $0["identifier"] as? String } == Self.outcomes)
    }

    @Test("every App Shortcut still points at the action it did")
    func shortcuts() throws {
        let shortcuts = try #require(try metadata()["autoShortcuts"] as? [[String: Any]])
        #expect(
            shortcuts.compactMap { $0["actionIdentifier"] as? String } == [
                "RunDueSyncsIntent", "RunSyncIntent", "GetSyncStatusIntent", "LockAllVaultsIntent",
            ])
    }
}
