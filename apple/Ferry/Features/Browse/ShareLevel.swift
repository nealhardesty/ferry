import FerryCore
import Foundation

/// The top of an SMB connection to **all** of a server's shares (SPEC
/// §8.11). It holds shares and nothing else: a share is opened like a
/// folder, and nothing is made, renamed, moved, deleted or put beside it.
enum ShareLevel {
    /// What the core answers when something is tried there.
    static let code = "store.unsupported.share_level"
    /// What the core answers when the server will not say which shares it has.
    static let notListedCode = "store.permission.shares_not_listed"

    /// The refusal, for what the app can see is impossible before asking.
    static let refusal = FerryError.Unsupported(
        detail: ErrorDetail(code: code, retryable: false, path: nil, message: "only shares are here"))

    /// The locations whose top is a server's list of shares: those on a
    /// connection to all shares that begin at its very top.
    static func tops(among locations: [LocationRecord], connections: [ConnectionRecord]) -> Set<Int64> {
        let servers = Set(connections.filter(\.isToAllShares).map(\.id))
        return Set(
            locations.filter { location in
                location.connectionId.map(servers.contains) == true
                    && location.path.allSatisfy { $0 == "/" }
            }.map(\.id))
    }

    /// The same, asked of the core.
    static func tops(core: any CoreClient, among locations: [LocationRecord]) async -> Set<Int64> {
        // Most people have no such server: nothing is asked without one.
        guard locations.contains(where: { $0.kind == .remote }),
            let connections = try? await core.connections()
        else { return [] }
        return tops(among: locations, connections: connections)
    }
}

extension ConnectionRecord {
    /// An SMB connection to every share of its server, not to one.
    var isToAllShares: Bool {
        if case .smb(let smb) = settings { return smbMode(settings: smb) == .allShares }
        return false
    }
}

extension FerryError {
    /// The server does not list its shares for this account: naming one
    /// share in the connection is the way in.
    var wantsOneShare: Bool { detail().code == ShareLevel.notListedCode }
}
