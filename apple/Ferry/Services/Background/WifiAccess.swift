import CoreLocation
import NetworkExtension
import Observation

/// Whether Ferry may read the name of the Wi-Fi network (SPEC §19.3).
///
/// iOS gives the name only to an app that holds the Access Wi-Fi
/// Information entitlement **and** has the user's permission for precise
/// location. Ferry asks for location for this alone, and only when the user
/// adds a named-network condition; refused, the condition still exists and
/// every network reads as "not one of them" (`wrong_wifi`), which the
/// screens say plainly.
enum WifiNameAccess: Equatable, Sendable {
    /// Never asked: the system's question has not been put.
    case notAsked
    /// Allowed, with precise location: the name can be read.
    case allowed
    /// Allowed, but only approximately: iOS then withholds the name.
    case imprecise
    /// Refused, in the system's question or in Settings.
    case denied
    /// Not the user's to grant on this device (a profile forbids it).
    case restricted

    var canRead: Bool { self == .allowed }
}

@MainActor
@Observable
final class WifiAccess: NSObject, CLLocationManagerDelegate {
    static let shared = WifiAccess()

    private(set) var state: WifiNameAccess = .notAsked
    /// Made on first use: an app that never names a network never touches
    /// Core Location.
    @ObservationIgnored private var manager: CLLocationManager?
    @ObservationIgnored private var waiters: [CheckedContinuation<Void, Never>] = []
    /// Called when the answer changes, so that the core hears the name.
    @ObservationIgnored var onChange: (@MainActor () -> Void)?

    override private init() {
        super.init()
        #if DEBUG
            if let pretend { state = pretend == "refuse" ? .denied : pretend == "ask" ? .notAsked : .allowed }
        #endif
    }

    #if DEBUG
        /// `-FerryWifi <name>`: the simulator has no Wi-Fi to name, so the
        /// tests and screenshots give one. `-FerryWifi refuse`: the
        /// permission was refused. `-FerryWifi ask`: not asked yet, and
        /// asking is answered with a name.
        private var pretend: String? { LaunchArguments.string("FerryWifi") }
    #endif

    /// Whether the answers here are a test's and not the system's.
    var isPretending: Bool {
        #if DEBUG
            pretend != nil
        #else
            false
        #endif
    }

    /// What the system says now, without asking anything.
    @discardableResult
    func check() -> WifiNameAccess {
        #if DEBUG
            if pretend != nil { return state }
        #endif
        // Before anything was ever asked there is no manager, and making
        // one costs nothing but is not needed to know the answer is "no".
        let manager = manager ?? CLLocationManager()
        if self.manager == nil {
            manager.delegate = self
            self.manager = manager
        }
        state = Self.state(manager.authorizationStatus, manager.accuracyAuthorization)
        return state
    }

    nonisolated static func state(_ status: CLAuthorizationStatus, _ accuracy: CLAccuracyAuthorization)
        -> WifiNameAccess
    {
        switch status {
        case .notDetermined: .notAsked
        case .denied: .denied
        case .restricted: .restricted
        case .authorizedAlways, .authorizedWhenInUse: accuracy == .fullAccuracy ? .allowed : .imprecise
        @unknown default: .denied
        }
    }

    /// Puts the system's question, once. Afterwards only Settings changes
    /// the answer, and this returns what it is.
    func request() async -> WifiNameAccess {
        #if DEBUG
            if let pretend {
                state = pretend == "refuse" ? .denied : .allowed
                onChange?()
                return state
            }
        #endif
        guard check() == .notAsked, let manager else { return state }
        manager.requestWhenInUseAuthorization()
        await withCheckedContinuation { waiters.append($0) }
        return state
    }

    /// The network's name, when it may be read and there is one.
    func currentName() async -> String? {
        #if DEBUG
            if let pretend { return state.canRead ? (pretend == "ask" ? "Harbour" : pretend) : nil }
        #endif
        guard check().canRead else { return nil }
        return await withCheckedContinuation { continuation in
            NEHotspotNetwork.fetchCurrent { network in
                let name = network?.ssid
                continuation.resume(returning: name?.isEmpty == false ? name : nil)
            }
        }
    }

    nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        let state = Self.state(manager.authorizationStatus, manager.accuracyAuthorization)
        Task { @MainActor in
            self.state = state
            guard state != .notAsked else { return }
            let waiting = self.waiters
            self.waiters = []
            for waiter in waiting { waiter.resume() }
            self.onChange?()
        }
    }
}
