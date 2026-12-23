import CryptoKit
import Foundation
import Security

/// A server's own certificate, as shown before it is trusted (SPEC §8.7).
struct ServerCertificate: Sendable, Equatable {
    /// The host it was presented by.
    let host: String
    /// SHA-256 of the certificate, in lower-case hexadecimal: what the core
    /// pins (`WebDavSettings.pinnedCertificate`).
    let fingerprint: String
    /// Who the certificate says it is for.
    let subject: String
    /// Whether the system already trusts it. When it does, nothing needs
    /// pinning.
    let trustedBySystem: Bool

    /// The fingerprint in pairs, the way people compare them:
    /// `5F:2A:9C:…`, broken into lines of eight pairs.
    var fingerprintLines: [String] {
        let pairs = stride(from: 0, to: fingerprint.count, by: 2).map { offset -> String in
            let start = fingerprint.index(fingerprint.startIndex, offsetBy: offset)
            let end = fingerprint.index(start, offsetBy: 2, limitedBy: fingerprint.endIndex) ?? fingerprint.endIndex
            return fingerprint[start..<end].uppercased()
        }
        return stride(from: 0, to: pairs.count, by: 8).map {
            pairs[$0..<min($0 + 8, pairs.count)].joined(separator: ":")
        }
    }
}

/// Looks at the certificate a server presents, without trusting it and
/// without sending it anything else.
protocol CertificateInspecting: Sendable {
    /// `nil` for an address that is not `https://`: there is no certificate.
    func certificate(for url: URL) async throws -> ServerCertificate?
}

/// The real one: opens a TLS connection with the system's own stack, reads
/// the leaf certificate from the handshake, and cancels before any request
/// is sent. No password goes anywhere.
struct SystemCertificateInspector: CertificateInspecting {
    func certificate(for url: URL) async throws -> ServerCertificate? {
        guard url.scheme?.lowercased() == "https", let host = url.host() else { return nil }
        let catcher = Catcher(host: host)
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 15
        configuration.httpCookieStorage = nil
        configuration.urlCredentialStorage = nil
        let session = URLSession(configuration: configuration, delegate: catcher, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        var request = URLRequest(url: url)
        request.httpMethod = "OPTIONS"
        do {
            _ = try await session.data(for: request)
        } catch {
            // The handshake is cancelled on purpose once the certificate has
            // been seen; anything else is a server that did not answer.
            if catcher.seen == nil {
                throw FerryCertificateError.unreachable(host: host, message: error.localizedDescription)
            }
        }
        return catcher.seen
    }

    /// Reads the certificate out of the handshake and refuses to go further.
    private final class Catcher: NSObject, URLSessionDelegate, @unchecked Sendable {
        private let host: String
        private let lock = NSLock()
        private var found: ServerCertificate?

        init(host: String) {
            self.host = host
        }

        var seen: ServerCertificate? {
            lock.lock()
            defer { lock.unlock() }
            return found
        }

        func urlSession(
            _ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
            completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
        ) {
            guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
                let trust = challenge.protectionSpace.serverTrust
            else {
                completionHandler(.performDefaultHandling, nil)
                return
            }
            if let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = chain.first {
                let der = SecCertificateCopyData(leaf) as Data
                let print = SHA256.hash(data: der).map { String(format: "%02x", $0) }.joined()
                let certificate = ServerCertificate(
                    host: host, fingerprint: print,
                    subject: (SecCertificateCopySubjectSummary(leaf) as String?) ?? host,
                    trustedBySystem: SecTrustEvaluateWithError(trust, nil))
                lock.lock()
                found = certificate
                lock.unlock()
            }
            // Seen is enough: nothing is sent to a server not yet trusted.
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }
}

/// Why a certificate could not be looked at.
enum FerryCertificateError: Error, Sendable, Equatable {
    case unreachable(host: String, message: String)
}

/// A stand-in for previews and tests: `PreviewSetup.selfSignedHost` presents
/// a certificate nobody signed; every other host is trusted.
struct PreviewCertificateInspector: CertificateInspecting {
    func certificate(for url: URL) async throws -> ServerCertificate? {
        guard url.scheme?.lowercased() == "https", let host = url.host() else { return nil }
        if host == PreviewSetup.offlineHost {
            throw FerryCertificateError.unreachable(host: host, message: "timed out")
        }
        let own = host == PreviewSetup.selfSignedHost
        return ServerCertificate(
            host: host,
            fingerprint: own
                ? PreviewSetup.selfSignedFingerprint
                : "a3f1c2d4e5b60718293a4b5c6d7e8f90112233445566778899aabbccddeeff00",
            subject: host, trustedBySystem: !own)
    }
}
