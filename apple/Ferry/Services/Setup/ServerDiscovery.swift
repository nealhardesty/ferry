import FerryCore
import Foundation
import Network
import Observation
import Synchronization

/// A file server found on the local network (SPEC §8.3, "Finding servers").
struct DiscoveredServer: Identifiable, Sendable, Hashable {
    /// The name the server announces, such as "Attic NAS".
    let name: String
    /// The address to put in the form. Bonjour names end in `.local`.
    let host: String
    /// What it offers. A computer that offers both is found twice, and each
    /// row says which it is.
    var kind: ConnectionKind = .smb

    var id: String { kind == .smb ? name : "\(name).ssh" }
}

/// Browses for SMB servers and computers with SSH with the platform's own Bonjour API.
///
/// Browsing is what makes iOS ask for the Local Network permission, so it
/// starts only when the user asks for it, after one sentence that says what
/// it is for (SPEC §22.3).
protocol ServerDiscovering: Sendable {
    /// The servers found so far, again each time the list changes. Ends when
    /// the reader stops. An empty stream that never yields is a network with
    /// nothing on it, or a permission that was refused.
    func servers() -> AsyncStream<[DiscoveredServer]>
}

struct BonjourDiscovery: ServerDiscovering {
    func servers() -> AsyncStream<[DiscoveredServer]> {
        AsyncStream { continuation in
            let found = Mutex<[String: [DiscoveredServer]]>([:])
            let browsers = Self.services.map { service, kind in
                let parameters = NWParameters()
                parameters.includePeerToPeer = false
                let browser = NWBrowser(for: .bonjour(type: service, domain: nil), using: parameters)
                browser.browseResultsChangedHandler = { results, _ in
                    let names = results.compactMap { result -> String? in
                        if case .service(let name, _, _, _) = result.endpoint { name } else { nil }
                    }
                    let all = found.withLock { found in
                        found[service] = names.map {
                            DiscoveredServer(name: $0, host: Self.host(for: $0), kind: kind)
                        }
                        return Self.merged(Array(found.values))
                    }
                    continuation.yield(all)
                }
                return browser
            }
            // One kind that cannot be looked for does not end the others.
            continuation.onTermination = { _ in browsers.forEach { $0.cancel() } }
            browsers.forEach { $0.start(queue: .global(qos: .userInitiated)) }
        }
    }

    /// What is looked for. Every type is also in Info.plist, without which
    /// iOS finds nothing of it. A Mac with Remote Login on announces both
    /// of the last two.
    static let services: [(String, ConnectionKind)] = [
        ("_smb._tcp", .smb), ("_ssh._tcp", .ssh), ("_sftp-ssh._tcp", .ssh),
    ]

    /// One list of what every search found: by name, and each computer once
    /// for each thing it offers.
    static func merged(_ lists: [[DiscoveredServer]]) -> [DiscoveredServer] {
        var seen = Set<String>()
        return lists.flatMap { $0 }.filter { seen.insert($0.id).inserted }.sorted {
            let order = $0.name.localizedStandardCompare($1.name)
            return order == .orderedSame ? $0.kind == .smb && $1.kind != .smb : order == .orderedAscending
        }
    }

    /// The `.local` name a server of this announced name answers on: the
    /// name with spaces as hyphens and anything else a host name cannot hold
    /// removed, which is how macOS, Synology, QNAP and Samba's avahi form it.
    static func host(for name: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-"))
        let dashed = name.replacingOccurrences(of: " ", with: "-")
        let cleaned = String(String.UnicodeScalarView(dashed.unicodeScalars.filter { allowed.contains($0) }))
        return (cleaned.isEmpty ? name : cleaned) + ".local"
    }
}

#if DEBUG
    /// A stand-in for previews and tests.
    struct PreviewDiscovery: ServerDiscovering {
        var found: [DiscoveredServer] =
            [
                DiscoveredServer(name: "Attic NAS", host: "Attic-NAS.local"),
                DiscoveredServer(name: "Mac mini", host: "Mac-mini.local"),
            ]
            + (PreviewSetup.launchScenario == .ssh
                ? [DiscoveredServer(name: "Mac mini", host: "Mac-mini.local", kind: .ssh)] : [])

        func servers() -> AsyncStream<[DiscoveredServer]> {
            AsyncStream { continuation in
                continuation.yield(found)
            }
        }
    }
#endif
