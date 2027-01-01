import FerryCore
import Foundation

/// Tailscale by arithmetic (SPEC §8.8). Ferry links no Tailscale library:
/// it reads the addresses of the device's VPN interfaces and compares
/// them, and a host name, with the two ranges and the suffix Tailscale uses.
enum Tailnet {
    /// Whether an address is in `100.64.0.0/10` or `fd7a:115c:a1e0::/48`.
    static func isTailnet(address: String) -> Bool {
        let text = address.split(separator: "%").first.map(String.init) ?? address
        var four = in_addr()
        if inet_pton(AF_INET, text, &four) == 1 {
            let host = UInt32(bigEndian: four.s_addr)
            return host & 0xFFC0_0000 == 0x6440_0000
        }
        var six = in6_addr()
        if inet_pton(AF_INET6, text, &six) == 1 {
            let bytes = withUnsafeBytes(of: six) { Array($0) }
            return Array(bytes.prefix(6)) == [0xfd, 0x7a, 0x11, 0x5c, 0xa1, 0xe0]
        }
        return false
    }

    /// Whether a server is reached over the tailnet: an address in the
    /// ranges, or a name ending `.ts.net`. Takes what a person types: a
    /// bare host, `host:port`, `[v6]:port` or a whole URL.
    static func isTailnet(host: String) -> Bool {
        let name = bareHost(host).lowercased()
        guard !name.isEmpty else { return false }
        if name == "ts.net" || name.hasSuffix(".ts.net") || name.hasSuffix(".ts.net.") { return true }
        return isTailnet(address: name)
    }

    /// The host of an address as typed, without scheme, port, path or brackets.
    static func bareHost(_ text: String) -> String {
        var rest = text.trimmingCharacters(in: .whitespaces)
        if let scheme = rest.range(of: "://") { rest = String(rest[scheme.upperBound...]) }
        if let slash = rest.firstIndex(of: "/") { rest = String(rest[..<slash]) }
        if let at = rest.lastIndex(of: "@") { rest = String(rest[rest.index(after: at)...]) }
        if rest.hasPrefix("["), let close = rest.firstIndex(of: "]") {
            return String(rest[rest.index(after: rest.startIndex)..<close])
        }
        // One colon is a port; more is a bare IPv6 address.
        if rest.count(where: { $0 == ":" }) == 1, let colon = rest.firstIndex(of: ":") {
            rest = String(rest[..<colon])
        }
        return rest
    }

    /// Whether Tailscale is connected, from what was reported to the core:
    /// `nil` when nothing was reported yet (the core then treats it as up,
    /// so nothing is refused on a guess).
    static func isUp(_ environment: DeviceEnvironment?) -> Bool? {
        guard let environment else { return nil }
        return environment.tailscaleAddresses.contains(where: isTailnet(address:))
    }
}

/// One address of one network interface, as `getifaddrs` gives it.
struct InterfaceAddress: Equatable, Sendable {
    var interface: String
    var address: String
    var isUp: Bool
}

/// The addresses of the device's VPN interfaces: what the core is told for
/// Tailscale (SPEC §8.8, §15.4). **Never the mobile interface's**: carriers
/// use `100.64.0.0/10` too, and an address there would read as Tailscale.
enum VPNAddresses {
    /// The interface names a VPN has on iOS: a tunnel made by a Network
    /// Extension is `utun<n>`; the system's own IPsec and PPP are the others.
    static func isVPN(interface name: String) -> Bool {
        ["utun", "ipsec", "ppp", "tun", "tap"].contains { name.hasPrefix($0) }
    }

    /// What is reported, from every address the device has: those of VPN
    /// interfaces that are up, without link-local ones (the system keeps
    /// tunnels of its own that carry only those).
    static func pick(from all: [InterfaceAddress]) -> [String] {
        var seen = Set<String>()
        return all.compactMap { entry -> String? in
            guard entry.isUp, isVPN(interface: entry.interface) else { return nil }
            let address = entry.address.split(separator: "%").first.map(String.init) ?? entry.address
            let lower = address.lowercased()
            if lower.hasPrefix("fe80:") || lower.hasPrefix("169.254.") || lower == "::1" { return nil }
            return seen.insert(lower).inserted ? address : nil
        }
    }

    static func current() -> [String] {
        pick(from: all())
    }

    /// Every address of every interface.
    static func all() -> [InterfaceAddress] {
        var first: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&first) == 0, let first else { return [] }
        defer { freeifaddrs(first) }
        var found: [InterfaceAddress] = []
        for pointer in sequence(first: first, next: { $0.pointee.ifa_next }) {
            let entry = pointer.pointee
            guard let socket = entry.ifa_addr else { continue }
            let family = Int32(socket.pointee.sa_family)
            guard family == AF_INET || family == AF_INET6 else { continue }
            var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            let length = socklen_t(family == AF_INET ? MemoryLayout<sockaddr_in>.size : MemoryLayout<sockaddr_in6>.size)
            guard getnameinfo(socket, length, &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST) == 0 else {
                continue
            }
            let end = host.firstIndex(of: 0) ?? host.endIndex
            let address = String(decoding: host[..<end].map { UInt8(bitPattern: $0) }, as: UTF8.self)
            found.append(
                InterfaceAddress(
                    interface: String(cString: entry.ifa_name), address: address,
                    isUp: entry.ifa_flags & UInt32(IFF_UP) != 0))
        }
        return found
    }
}

/// How a connection uses the tailnet (SPEC §8.8).
enum TailnetUse: Equatable, Sendable {
    /// Not at all, as far as its addresses say.
    case none
    /// Its away address is a tailnet one: home first, Tailscale when away.
    case away
    /// Its only address is a tailnet one: no Tailscale, no server.
    case only

    init(_ settings: ConnectionSettings) {
        switch settings {
        case .smb(let smb):
            if Tailnet.isTailnet(host: smb.host) {
                self = .only
            } else if let away = smb.awayHost, Tailnet.isTailnet(host: away) {
                self = .away
            } else {
                self = .none
            }
        case .ssh(let ssh):
            if Tailnet.isTailnet(host: ssh.host) {
                self = .only
            } else if let away = ssh.awayHost, Tailnet.isTailnet(host: away) {
                self = .away
            } else {
                self = .none
            }
        case .webDav(let dav):
            self = Tailnet.isTailnet(host: dav.url) ? .only : .none
        case .s3(let s3):
            self = s3.endpoint.map(Tailnet.isTailnet(host:)) == true ? .only : .none
        default:
            self = .none
        }
    }

    /// The mark beside a connection's name in Browse. `up`: whether
    /// Tailscale is connected; `nil` when nobody has looked yet.
    func mark(up: Bool?) -> String? {
        switch self {
        case .none: nil
        case .away: String(localized: "Tailscale when away")
        case .only: up == false ? String(localized: "Tailscale is off") : String(localized: "Over Tailscale")
        }
    }
}
