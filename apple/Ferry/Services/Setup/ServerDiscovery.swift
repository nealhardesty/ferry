import Foundation
import Network
import Observation

/// A file server found on the local network (SPEC §8.3, "Finding servers").
struct DiscoveredServer: Identifiable, Sendable, Equatable {
    /// The name the server announces, such as "Attic NAS".
    let name: String
    /// The address to put in the form. Bonjour names end in `.local`.
    let host: String

    var id: String { name }
}

/// Browses for SMB servers with the platform's own Bonjour API.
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
            let parameters = NWParameters()
            parameters.includePeerToPeer = false
            let browser = NWBrowser(for: .bonjour(type: "_smb._tcp", domain: nil), using: parameters)
            browser.browseResultsChangedHandler = { results, _ in
                var found: [DiscoveredServer] = []
                for result in results {
                    if case .service(let name, _, _, _) = result.endpoint {
                        found.append(DiscoveredServer(name: name, host: Self.host(for: name)))
                    }
                }
                continuation.yield(found.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending })
            }
            browser.stateUpdateHandler = { state in
                if case .failed = state { continuation.finish() }
            }
            continuation.onTermination = { _ in browser.cancel() }
            browser.start(queue: .global(qos: .userInitiated))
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
        var found: [DiscoveredServer] = [
            DiscoveredServer(name: "Attic NAS", host: "Attic-NAS.local"),
            DiscoveredServer(name: "Mac mini", host: "Mac-mini.local"),
        ]

        func servers() -> AsyncStream<[DiscoveredServer]> {
            AsyncStream { continuation in
                continuation.yield(found)
            }
        }
    }
#endif
