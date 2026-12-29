import FerryCore
import Observation
import SwiftUI

/// First launch (SPEC §22.3): three steps to a first location, each of which
/// can be skipped, and none of which asks for anything Ferry does not need.
@MainActor
@Observable
final class WelcomeModel {
    enum Step: Int, CaseIterable, Sendable {
        case hello
        case name
        case location
        case done
    }

    private let session: SetupSession
    private(set) var step: Step = .hello
    var deviceName: String
    /// The first location, once there is one.
    private(set) var location: LocationRecord?
    private(set) var isWorking = false
    var problem: Problem?

    init(session: SetupSession, suggestedName: String = UIDevice.current.name) {
        self.session = session
        self.deviceName = session.settings.value(.deviceName) ?? suggestedName
    }

    var ownFolderName: String { SetupSession.ownFolderName }

    func next() {
        step = Step(rawValue: step.rawValue + 1) ?? .done
    }

    func back() {
        step = Step(rawValue: step.rawValue - 1) ?? .hello
    }

    /// Keeps the device name and moves on. An empty name is left unset: the
    /// core then uses the device's own.
    func saveName() async {
        let trimmed = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)
        await session.settings.set(.deviceName, to: trimmed.isEmpty ? nil : trimmed)
        next()
    }

    /// The ready-made first location: Ferry's own folder, the one the Files
    /// app shows under "On My iPhone".
    func useOwnFolder() async {
        isWorking = true
        defer { isWorking = false }
        do {
            location = try await session.addOwnFolder()
            step = .done
        } catch {
            problem = Problem(
                "Ferry could not set up its folder on this device.",
                advice: "Try again, or skip this and add a location later.",
                error: FerryError.from(error))
        }
    }

    /// Whether iCloud Drive can be offered: the device is signed in.
    var offersICloud: Bool { session.iCloudAvailable }

    /// Ferry's own folder in iCloud Drive as the first location.
    func useICloud() async {
        isWorking = true
        defer { isWorking = false }
        do {
            location = try await session.addICloudFolder()
            step = .done
        } catch {
            problem = Problem(
                "Ferry could not reach iCloud Drive.",
                advice: "Check that iCloud Drive is on in Settings, or skip this and add it later.",
                error: FerryError.from(error))
        }
    }

    func usePicked(_ url: URL) async {
        isWorking = true
        defer { isWorking = false }
        do {
            location = try await session.addPickedFolder(url)
            step = .done
        } catch {
            problem = Problem(
                "Ferry could not open that folder.", advice: "Choose it again, or choose another.",
                error: FerryError.from(error))
        }
    }

    /// A connection was added from the sheet, with its first location.
    func added(_ location: LocationRecord) {
        self.location = location
        step = .done
    }

    func skipLocation() {
        step = .done
    }

    /// Closes Welcome for good, and opens the first location if there is one.
    func finish() {
        if let location { session.openRequest = location.id }
        session.finishWelcome()
    }
}
