import FerryCore
import Foundation
import Security

/// A server's own certificate as the pinning sheet shows it (SPEC §8.7):
/// what the core fetched, and the host it came from.
///
/// The core does the fetching (`fetch_certificate`): it connects far enough
/// to see the certificate and stops, so no request, password or path is
/// sent to a server not yet trusted.
struct PresentedCertificate: Sendable, Equatable, Identifiable {
    /// The host it was presented by.
    let host: String
    /// SHA-256 of the certificate as 64 hex digits: what the core pins
    /// (`WebDavSettings.pinnedCertificate`).
    let fingerprint: String
    /// The same, as people compare it: `5F:2A:9C:…`.
    let fingerprintShown: String
    /// Who the certificate says it is for.
    let subject: String

    var id: String { fingerprint }

    init(host: String, fingerprint: String, fingerprintShown: String, subject: String) {
        self.host = host
        self.fingerprint = fingerprint
        self.fingerprintShown = fingerprintShown
        self.subject = subject
    }

    /// From the core's answer. The subject is read out of the certificate
    /// itself; when it cannot be, the host stands in.
    init(host: String, fetched: ServerCertificate) {
        self.host = host
        fingerprint = fetched.fingerprint
        fingerprintShown = fetched.fingerprintShown
        let certificate = SecCertificateCreateWithData(nil, fetched.der as CFData)
        subject = certificate.flatMap { SecCertificateCopySubjectSummary($0) as String? } ?? host
    }

    /// The fingerprint in lines of eight pairs, to compare by eye.
    var fingerprintLines: [String] {
        let pairs = fingerprintShown.split(separator: ":").map(String.init)
        return stride(from: 0, to: pairs.count, by: 8).map {
            pairs[$0..<min($0 + 8, pairs.count)].joined(separator: ":")
        }
    }
}

extension FerryError {
    /// Whether a connection failed because nobody vouches for the server's
    /// certificate: the one failure the pinning sheet answers (SPEC §8.7).
    var isUntrustedCertificate: Bool {
        // The core's own code for it, from every backend that speaks TLS
        // (ARCHITECTURE §5.1.1). Never the message's text.
        detail().code == "store.tls.untrusted"
    }
}
