import FerryCore
import Foundation
import Network
import UIKit

/// Tells the core the device's circumstances whenever they change, and
/// whenever a wake asks (ARCHITECTURE §9.3, "Environment"; SPEC §15.4): the
/// network, the Wi-Fi network's name where Ferry may read it (SPEC §19.3),
/// power, Low Power Mode, the addresses of the VPN interfaces (SPEC §8.8)
/// and free space. Sync conditions are decided from these and nothing else
/// (SPEC §5.4).
@MainActor
final class EnvironmentMonitor {
    private let report: @Sendable (DeviceEnvironment) -> Void
    private let path = NWPathMonitor()
    private var network: NetworkKind = .unknown
    private var heardPath = false
    private var pathWaiters: [CheckedContinuation<Void, Never>] = []
    private var observers: [any NSObjectProtocol] = []
    private(set) var last: DeviceEnvironment?

    static func start(reporting report: @escaping @Sendable (DeviceEnvironment) -> Void) -> EnvironmentMonitor {
        let monitor = EnvironmentMonitor(report: report)
        monitor.begin()
        return monitor
    }

    private init(report: @escaping @Sendable (DeviceEnvironment) -> Void) {
        self.report = report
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
                    Task { @MainActor in await self?.reportNow() }
                })
        }
        path.pathUpdateHandler = { [weak self] path in
            let kind = Self.kind(of: path)
            Task { @MainActor in
                guard let self else { return }
                self.network = kind
                self.heardPath = true
                let waiting = self.pathWaiters
                self.pathWaiters = []
                for waiter in waiting { waiter.resume() }
                // A VPN coming up or going down changes the path too.
                await self.reportNow()
            }
        }
        path.start(queue: .global(qos: .utility))
        WifiAccess.shared.onChange = { [weak self] in
            Task { @MainActor in await self?.reportNow() }
        }
    }

    /// Reads everything now and tells the core. A wake calls this first:
    /// the system may have started Ferry a moment ago, before the network
    /// monitor has said anything, so the first answer is waited for,
    /// briefly.
    @discardableResult
    func reportNow() async -> DeviceEnvironment {
        if !heardPath { await firstPath(within: .seconds(1)) }
        let battery = UIDevice.current.batteryState
        let access = WifiAccess.shared
        let wifiName = network == .wifi || access.isPretending ? await access.currentName() : nil
        let environment = DeviceEnvironment(
            network: network,
            wifiName: wifiName,
            onPower: battery == .charging || battery == .full,
            lowPowerMode: ProcessInfo.processInfo.isLowPowerModeEnabled,
            tailscaleAddresses: Self.vpnAddresses(),
            freeSpaceBytes: Self.freeSpace()
        )
        last = environment
        report(environment)
        return environment
    }

    private func firstPath(within limit: Duration) async {
        let timeout = Task { @MainActor [weak self] in
            try? await Task.sleep(for: limit)
            guard let self, !self.heardPath else { return }
            let waiting = self.pathWaiters
            self.pathWaiters = []
            for waiter in waiting { waiter.resume() }
        }
        await withCheckedContinuation { pathWaiters.append($0) }
        timeout.cancel()
    }

    /// The addresses of the VPN interfaces, and only those (SPEC §8.8).
    private static func vpnAddresses() -> [String] {
        #if DEBUG
            // `-FerryTailscale on|off`: the simulator has no VPN.
            switch LaunchArguments.string("FerryTailscale") {
            case "on": return ["100.101.102.103"]
            case "off": return []
            default: break
            }
        #endif
        return VPNAddresses.current()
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
