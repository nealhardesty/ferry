import FerryCore
import Foundation
import Network
import UIKit

/// Tells the core the device's circumstances whenever they change
/// (ARCHITECTURE §9.3, "Environment"): the network, power, Low Power Mode
/// and free space. Sync conditions are decided from these (SPEC §5.4).
///
/// Not yet reported: the Wi-Fi name, which needs an entitlement and the
/// user's permission (SPEC §19.3), and Tailscale addresses (SPEC §8.8).
/// Both arrive with the conditions that need them.
@MainActor
final class EnvironmentMonitor {
    private let core: Core
    private let path = NWPathMonitor()
    private var network: NetworkKind = .unknown
    private var observers: [any NSObjectProtocol] = []

    static func start(reportingTo core: Core) -> EnvironmentMonitor {
        let monitor = EnvironmentMonitor(core: core)
        monitor.begin()
        return monitor
    }

    private init(core: Core) {
        self.core = core
    }

    private func begin() {
        UIDevice.current.isBatteryMonitoringEnabled = true
        let center = NotificationCenter.default
        for name in [
            UIDevice.batteryStateDidChangeNotification,
            Notification.Name.NSProcessInfoPowerStateDidChange,
        ] {
            observers.append(
                center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.report() }
                })
        }
        path.pathUpdateHandler = { [weak self] path in
            let kind = Self.kind(of: path)
            Task { @MainActor in
                self?.network = kind
                self?.report()
            }
        }
        path.start(queue: .global(qos: .utility))
        report()
    }

    private func report() {
        let battery = UIDevice.current.batteryState
        core.reportEnvironment(
            environment: DeviceEnvironment(
                network: network,
                wifiName: nil,
                onPower: battery == .charging || battery == .full,
                lowPowerMode: ProcessInfo.processInfo.isLowPowerModeEnabled,
                tailscaleAddresses: [],
                freeSpaceBytes: Self.freeSpace()
            ))
    }

    private nonisolated static func kind(of path: NWPath) -> NetworkKind {
        guard path.status == .satisfied else { return .offline }
        if path.usesInterfaceType(.wifi) { return .wifi }
        if path.usesInterfaceType(.cellular) { return .cellular }
        if path.usesInterfaceType(.wiredEthernet) { return .wired }
        return .other
    }

    /// Space the system would make available for something the user asked
    /// for, which is what a sync is.
    private static func freeSpace() -> UInt64? {
        let home = URL(filePath: NSHomeDirectory())
        let values = try? home.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return values?.volumeAvailableCapacityForImportantUsage.flatMap { UInt64(exactly: $0) }
    }

    deinit {
        path.cancel()
    }
}
