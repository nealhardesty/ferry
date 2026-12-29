//! What the HTTP backends share: one way to build a client, one TLS setup,
//! and one reading of a transport failure (ARCHITECTURE §7.8, §5.1).
//!
//! S3 and WebDAV both speak HTTP over the same `reqwest` client and the
//! same `rustls`. This module is the only place that configures either, so
//! the rules for trusting a server are written once:
//!
//! * **Public services** are checked against a root list compiled into the
//!   app (`webpki-roots`), never the device's own store. What Ferry trusts
//!   is then the same on every phone and is decided by a dependency update,
//!   which is reviewed, and not by whatever a device profile installed.
//! * **A home server with its own certificate authority** is trusted by
//!   adding that authority's certificate: [`TlsOptions::extra_roots_pem`].
//! * **A home server with a self-signed certificate** is trusted by showing
//!   its fingerprint on first connection and pinning it once the user
//!   accepts (SPEC §8.7): [`fetch_certificate`] reads the certificate
//!   without sending anything, and [`TlsOptions::pinned`] then accepts that
//!   certificate and no other.
//!
//! A certificate that is not trusted is reported as
//! `ErrorKind::Permission`, not `Unreachable`: waiting will not fix it,
//! and the app has something to ask the user.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};

use crate::error::{Error, Reason, Result};

#[cfg(test)]
pub(crate) mod mock;
#[cfg(test)]
mod tests;

/// The SHA-256 of a certificate in DER form: what the app shows the user on
/// first connection to a home server, and what is pinned (SPEC §8.7).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CertFingerprint([u8; 32]);

impl CertFingerprint {
    /// The fingerprint of a certificate given in DER form.
    #[must_use]
    pub fn of_der(der: &[u8]) -> Self {
        Self(Sha256::digest(der).into())
    }

    /// From the 32 raw bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The 32 raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Reads 64 hexadecimal digits, in either case, with or without the
    /// colons or spaces a person copies along with them.
    ///
    /// # Errors
    ///
    /// `Unsupported` when the text is not a SHA-256 fingerprint.
    pub fn from_hex(text: &str) -> Result<Self> {
        let mut bytes = [0_u8; 32];
        let mut nibbles = 0_usize;
        for c in text.chars() {
            if matches!(c, ':' | ' ' | '-') {
                continue;
            }
            let Some(digit) = c.to_digit(16) else {
                return Err(bad_fingerprint());
            };
            if nibbles >= 64 {
                return Err(bad_fingerprint());
            }
            // A hexadecimal digit is below 16, so the cast cannot lose bits.
            bytes[nibbles / 2] = (bytes[nibbles / 2] << 4) | (digit as u8);
            nibbles += 1;
        }
        if nibbles != 64 {
            return Err(bad_fingerprint());
        }
        Ok(Self(bytes))
    }

    /// Lowercase hexadecimal without separators.
    #[must_use]
    pub fn to_hex(&self) -> String {
        use fmt::Write as _;
        let mut hex = String::with_capacity(64);
        for byte in self.0 {
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }
}

fn bad_fingerprint() -> Error {
    Error::unsupported("a certificate fingerprint is 64 hexadecimal digits (SHA-256)")
}

/// `AB:CD:…`, the form certificate viewers show.
impl fmt::Display for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, byte) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(":")?;
            }
            write!(f, "{byte:02X}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sha256:{}", self.to_hex())
    }
}

/// Whom a connection trusts, beyond the compiled-in root list
/// (ARCHITECTURE §7.8).
///
/// Nothing here is secret: certificates are public.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TlsOptions {
    /// Extra certificate authorities to trust, each a PEM text holding one
    /// or more certificates. For a home server whose certificate was issued
    /// by a private authority.
    pub extra_roots_pem: Vec<String>,
    /// Trust exactly the server certificate with this fingerprint, and no
    /// other, whatever name or dates it carries. For a self-signed home
    /// server, after the user has accepted the fingerprint.
    pub pinned: Option<CertFingerprint>,
}

impl TlsOptions {
    /// The compiled-in root list and nothing else.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// These options, also trusting the authorities in `pem`.
    #[must_use]
    pub fn with_extra_root_pem(mut self, pem: impl Into<String>) -> Self {
        self.extra_roots_pem.push(pem.into());
        self
    }

    /// These options, trusting only the certificate with this fingerprint.
    #[must_use]
    pub fn with_pinned(mut self, fingerprint: CertFingerprint) -> Self {
        self.pinned = Some(fingerprint);
        self
    }
}

/// A server's certificate as presented, before anyone has decided to trust
/// it ([`fetch_certificate`]).
#[derive(Clone, PartialEq, Eq)]
pub struct PeerCertificate {
    /// What to show the user and, once accepted, to pin.
    pub fingerprint: CertFingerprint,
    /// The certificate itself, in DER form, for an app that wants to show
    /// its subject and dates.
    pub der: Vec<u8>,
}

impl fmt::Debug for PeerCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerCertificate")
            .field("fingerprint", &self.fingerprint)
            .field("der_len", &self.der.len())
            .finish()
    }
}

/// The cryptography every connection uses: the process's installed provider
/// when the app chose one, otherwise the one compiled in. Never OpenSSL.
fn provider() -> Arc<CryptoProvider> {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
}

fn tls_error(error: &rustls::Error) -> Error {
    Error::internal(format!("TLS could not be set up: {error}"))
}

/// The TLS settings for `options`.
pub(crate) fn tls_config(options: &TlsOptions) -> Result<ClientConfig> {
    let provider = provider();
    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|error| tls_error(&error))?;
    if let Some(pin) = options.pinned {
        let verifier = PinnedVerifier {
            pin,
            algorithms: provider.signature_verification_algorithms,
        };
        return Ok(builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth());
    }
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for pem in &options.extra_roots_pem {
        let mut found = 0_usize;
        for certificate in CertificateDer::pem_slice_iter(pem.as_bytes()) {
            let certificate = certificate.map_err(|_| not_a_certificate())?;
            roots.add(certificate).map_err(|_| not_a_certificate())?;
            found += 1;
        }
        if found == 0 {
            return Err(not_a_certificate());
        }
    }
    Ok(builder.with_root_certificates(roots).with_no_client_auth())
}

fn not_a_certificate() -> Error {
    Error::unsupported("the trusted certificate is not a PEM certificate")
}

/// How a client treats a redirect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Redirects {
    /// Follow them, as S3 needs for a bucket in another region. `reqwest`
    /// drops credentials when the host changes.
    #[cfg_attr(not(any(test, feature = "s3")), allow(dead_code))]
    Follow,
    /// Hand them back. WebDAV verbs must not be replayed somewhere else.
    #[cfg_attr(not(any(test, feature = "webdav")), allow(dead_code))]
    Refuse,
}

/// Builds the one kind of HTTP client the backends use.
///
/// No request timeout is set: the timeout layer above every backend counts
/// time without progress (ARCHITECTURE §6.4), and a total time limit here
/// would cut a healthy large transfer.
pub(crate) fn http_client(options: &TlsOptions, redirects: Redirects) -> Result<reqwest::Client> {
    let tls = tls_config(options)?;
    let policy = match redirects {
        Redirects::Follow => reqwest::redirect::Policy::limited(5),
        Redirects::Refuse => reqwest::redirect::Policy::none(),
    };
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .redirect(policy)
        .user_agent(concat!("Ferry/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| Error::internal("the HTTP client could not be built"))
}

/// The same client for `ferry-git`, which speaks git's HTTP protocol and
/// GitHub's API over it (ARCHITECTURE §7.9): one place decides about
/// certificates for everything Ferry connects to. It never follows a
/// redirect by itself, because a redirect can lead a token to another
/// server.
///
/// # Errors
///
/// `Unsupported` for a certificate that is not one; `Internal` when the
/// client cannot be built.
pub fn client(options: &TlsOptions) -> Result<reqwest::Client> {
    http_client(options, Redirects::Refuse)
}

/// What a failure of that client means, sorted as every backend's
/// failures are (ARCHITECTURE §5.1).
#[must_use]
pub fn client_error(error: &reqwest::Error) -> Error {
    from_reqwest(error)
}

/// Accepts exactly one certificate, by fingerprint.
///
/// A pin is stronger than a chain: the user looked at this certificate and
/// accepted it, so its name, its dates and who signed it are beside the
/// point. The handshake signature is still checked, which proves the server
/// holds the certificate's key.
#[derive(Debug)]
struct PinnedVerifier {
    pin: CertFingerprint,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if CertFingerprint::of_der(end_entity.as_ref()) == self.pin {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// Notes the certificate a server presents and then refuses the handshake,
/// so that nothing is ever sent to a server nobody has agreed to trust.
#[derive(Debug)]
struct RecordingVerifier {
    seen: Arc<Mutex<Option<Vec<u8>>>>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for RecordingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(end_entity.as_ref().to_vec());
        Err(rustls::Error::General(
            "certificate recorded, connection not wanted".to_owned(),
        ))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// Connects to an `https://` address far enough to see the server's
/// certificate, and stops. No request, no credential and no path is sent.
///
/// This is the first half of trusting a home server (SPEC §8.7): the app
/// shows [`PeerCertificate::fingerprint`]; if the user accepts it, the
/// connection is made again with [`TlsOptions::with_pinned`].
///
/// # Errors
///
/// `Unsupported` for an address that is not `https://`; `Unreachable` when
/// the server cannot be reached or does not speak TLS.
pub async fn fetch_certificate(url: &str) -> Result<PeerCertificate> {
    if !url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        return Err(Error::unsupported(
            "only an https:// address has a certificate to show",
        ));
    }
    let provider = provider();
    let seen = Arc::new(Mutex::new(None));
    let verifier = RecordingVerifier {
        seen: Arc::clone(&seen),
        algorithms: provider.signature_verification_algorithms,
    };
    let tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| tls_error(&error))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    let client = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Error::internal("the HTTP client could not be built"))?;
    let outcome = client.head(url).send().await;
    let der = seen.lock().unwrap_or_else(PoisonError::into_inner).take();
    match (der, outcome) {
        (Some(der), _) => Ok(PeerCertificate {
            fingerprint: CertFingerprint::of_der(&der),
            der,
        }),
        (None, Err(error)) => Err(from_reqwest(&error)),
        (None, Ok(_)) => Err(Error::internal(
            "a TLS connection was made without its certificate being seen",
        )),
    }
}

/// The first cause of type `T` in an error's chain of sources.
///
/// `std::io::Error` needs help: its `source()` is the source of the error
/// it wraps, not that error itself, so a TLS failure that hyper carried as
/// an I/O error would be skipped. Its inner error is looked at as well.
pub(crate) fn find_cause<'a, T: std::error::Error + 'static>(
    error: &'a (dyn std::error::Error + 'static),
) -> Option<&'a T> {
    let mut next = Some(error);
    // A chain this long is a cycle.
    for _ in 0..32 {
        let current = next?;
        if let Some(found) = current.downcast_ref::<T>() {
            return Some(found);
        }
        next = match current
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::get_ref)
        {
            Some(inner) => Some(inner as &(dyn std::error::Error + 'static)),
            None => current.source(),
        };
    }
    None
}

/// The innermost cause's text: usually the operating system's own words
/// ("Connection refused"), which say more than any wrapper.
fn root_cause(error: &(dyn std::error::Error + 'static)) -> String {
    let mut current = error;
    while let Some(next) = current.source() {
        current = next;
    }
    current.to_string()
}

/// Reads a failure anywhere below an HTTP request as a storage error
/// (ARCHITECTURE §5.1).
///
/// The rule that matters: **a failure to reach the server is
/// `Unreachable`**, whether the name did not resolve, the port was closed,
/// the connection dropped half way or nothing arrived in time. That is what
/// lets the apps show "waiting" and not "failed" (SPEC §16.3). The two
/// exceptions are a certificate nobody trusts, which is `Permission`
/// because waiting will not fix it, and a failure that came from Ferry's
/// own side of a transfer (a body that could not be read), which is passed
/// on as it was.
pub(crate) fn from_transport(error: &(dyn std::error::Error + 'static)) -> Error {
    // A write whose body failed: the body's own error, not a network one.
    if let Some(own) = find_cause::<Error>(error) {
        return own.clone();
    }
    if let Some(tls) = find_cause::<rustls::Error>(error)
        && let rustls::Error::InvalidCertificate(why) = tls
    {
        return Error::permission(format!("the server's certificate is not trusted ({why:?})"))
            .with_reason(Reason::UntrustedCertificate)
            .with_retryable(false);
    }
    let timed_out = find_cause::<reqwest::Error>(error).is_some_and(reqwest::Error::is_timeout)
        || find_cause::<std::io::Error>(error)
            .is_some_and(|io| io.kind() == std::io::ErrorKind::TimedOut);
    let unreachable = Error::unreachable(format!(
        "the server could not be reached: {}",
        root_cause(error)
    ));
    if timed_out {
        unreachable.with_reason(Reason::Timeout)
    } else {
        unreachable
    }
}

/// [`from_transport`] for an error `reqwest` returned directly.
pub(crate) fn from_reqwest(error: &reqwest::Error) -> Error {
    if error.is_builder() {
        // An address that is not an address: a setting, not a network.
        return Error::unsupported(format!(
            "the request could not be built: {}",
            root_cause(error)
        ))
        .with_reason(Reason::InvalidPath);
    }
    from_transport(error)
}
