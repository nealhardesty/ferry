//! The settings of one S3 location (SPEC §8.4).

use std::fmt;

use crate::backend::net::TlsOptions;

/// How the bucket is named in a request's address (SPEC §8.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Addressing {
    /// `https://endpoint/bucket/key`. The default: it works with every
    /// self-hosted server and needs no wildcard certificate or DNS entry.
    #[default]
    Path,
    /// `https://bucket.endpoint/key`. What AWS prefers and some providers
    /// require.
    VirtualHost,
}

/// Everything needed to reach one bucket, and a prefix inside it.
///
/// The secret key is held only in memory, is never written to the
/// database, and is left out of [`Debug`] output (SPEC §8.9,
/// ARCHITECTURE §5.3).
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct S3Config {
    /// The service's address, such as `https://s3.eu-central-003.backblazeb2.com`
    /// or `http://nas.local:9000`. `None` means AWS itself, in
    /// [`region`](Self::region).
    pub endpoint: Option<String>,
    /// The region requests are signed for. Self-hosted servers usually
    /// accept anything; `us-east-1` is the conventional filler.
    pub region: String,
    /// The bucket.
    pub bucket: String,
    /// A key prefix that is this location's root, without a leading or
    /// trailing slash. Empty for the whole bucket.
    pub prefix: String,
    /// The access key ID.
    pub access_key: String,
    /// The secret access key.
    pub secret_key: String,
    /// A session token, for temporary credentials.
    pub session_token: Option<String>,
    /// Path-style or host-style addressing.
    pub addressing: Addressing,
    /// Whom to trust beyond the compiled-in roots (ARCHITECTURE §7.8).
    pub tls: TlsOptions,
    /// Whether the service honours `If-None-Match: *` and `If-Match` on a
    /// write. It varies by service and cannot be known from here, so it is
    /// off until [`S3Store::probe`](super::S3Store) has seen it work
    /// (ARCHITECTURE §6.3).
    pub conditional_writes: bool,
    /// The size of one part of a multipart upload, and the size above
    /// which an upload is multipart. SPEC §8.4: 8 MiB.
    pub part_size: usize,
    /// How many parts are in flight at once. SPEC §8.4: four.
    pub upload_concurrency: usize,
}

impl S3Config {
    /// SPEC §8.4: multipart above 8 MiB, in 8 MiB parts.
    pub const DEFAULT_PART_SIZE: usize = 8 * 1024 * 1024;
    /// SPEC §8.4: four parts at a time.
    pub const DEFAULT_UPLOAD_CONCURRENCY: usize = 4;
    /// The service's own floor for a part (SPEC §8.4).
    pub const MIN_PART_SIZE: usize = 5 * 1024 * 1024;
    /// The service's own ceiling for the number of parts (SPEC §8.4).
    pub const MAX_PARTS: u64 = 10_000;

    /// A bucket on AWS in `us-east-1`, path-style, with the defaults of
    /// SPEC §8.4. Change the rest with the `with_` methods.
    #[must_use]
    pub fn new(
        bucket: impl Into<String>,
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Self {
        Self {
            endpoint: None,
            region: "us-east-1".to_owned(),
            bucket: bucket.into(),
            prefix: String::new(),
            access_key: access_key.into(),
            secret_key: secret_key.into(),
            session_token: None,
            addressing: Addressing::default(),
            tls: TlsOptions::default(),
            conditional_writes: false,
            part_size: Self::DEFAULT_PART_SIZE,
            upload_concurrency: Self::DEFAULT_UPLOAD_CONCURRENCY,
        }
    }

    /// A custom endpoint: MinIO, Backblaze B2, Wasabi, Cloudflare R2, a NAS.
    #[must_use]
    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = Some(endpoint.into());
        self
    }

    /// The signing region.
    #[must_use]
    pub fn with_region(mut self, region: impl Into<String>) -> Self {
        self.region = region.into();
        self
    }

    /// The prefix that is this location's root.
    #[must_use]
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// A session token for temporary credentials.
    #[must_use]
    pub fn with_session_token(mut self, token: impl Into<String>) -> Self {
        self.session_token = Some(token.into());
        self
    }

    /// Path-style or host-style addressing.
    #[must_use]
    pub fn with_addressing(mut self, addressing: Addressing) -> Self {
        self.addressing = addressing;
        self
    }

    /// Extra trust: a private authority or a pinned certificate.
    #[must_use]
    pub fn with_tls(mut self, tls: TlsOptions) -> Self {
        self.tls = tls;
        self
    }

    /// Declares whether the service honours conditional writes, as a probe
    /// found.
    #[must_use]
    pub fn with_conditional_writes(mut self, on: bool) -> Self {
        self.conditional_writes = on;
        self
    }

    /// A different part size, clamped to the service's 5 MiB floor.
    #[must_use]
    pub fn with_part_size(mut self, bytes: usize) -> Self {
        self.part_size = bytes.max(Self::MIN_PART_SIZE);
        self
    }

    /// A different number of parts in flight, at least one.
    #[must_use]
    pub fn with_upload_concurrency(mut self, parts: usize) -> Self {
        self.upload_concurrency = parts.max(1);
        self
    }

    /// The prefix with stray slashes removed.
    pub(super) fn clean_prefix(&self) -> &str {
        self.prefix.trim_matches('/')
    }

    /// The address requests go to.
    pub(super) fn resolved_endpoint(&self) -> String {
        match &self.endpoint {
            Some(endpoint) => endpoint.trim_end_matches('/').to_owned(),
            None => format!("https://s3.{}.amazonaws.com", self.region),
        }
    }
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("prefix", &self.prefix)
            .field("access_key", &self.access_key)
            .field("secret_key", &"<hidden>")
            .field(
                "session_token",
                &self.session_token.as_ref().map(|_| "<hidden>"),
            )
            .field("addressing", &self.addressing)
            .field("tls", &self.tls)
            .field("conditional_writes", &self.conditional_writes)
            .field("part_size", &self.part_size)
            .field("upload_concurrency", &self.upload_concurrency)
            .finish()
    }
}
