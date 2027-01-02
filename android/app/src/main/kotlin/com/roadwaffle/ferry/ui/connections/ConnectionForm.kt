package com.roadwaffle.ferry.ui.connections

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.S3Settings
import uniffi.ferry_ffi.SmbSettings
import uniffi.ferry_ffi.SmbSignIn
import uniffi.ferry_ffi.WebDavSettings
import java.net.URI
import java.net.URISyntaxException

/** What is typed in the form, and the connection it describes. */
data class ConnectionForm(
    val kind: ConnectionKind,
    val name: String = "",
    val folder: String = "",
    val host: String = "",
    val awayHost: String = "",
    val port: String = "445",
    val signIn: SmbSignIn = SmbSignIn.ACCOUNT,
    val allShares: Boolean = true,
    val share: String = "",
    val domain: String = "",
    val url: String = "",
    val user: String = "",
    val password: String = "",
    val endpoint: String = "",
    val region: String = "",
    val bucket: String = "",
    val prefix: String = "",
    /** Chosen by the person; until then as the service most likely wants it. */
    val bucketInHost: Boolean? = null,
    /** The certificate that is trusted (SPEC §8.7), and the server it was trusted for. */
    val pin: Pin? = null,
    /** What a connection that is there has, and this form cannot show. */
    val kept: Kept? = null,
) {
    data class Kept(
        val hasSecret: Boolean,
    )

    data class Pin(
        val server: String,
        val fingerprint: String,
    )

    /** The trusted certificate of the server the address names now. Another server's is not asked of it. */
    val pinned: String? get() = pin?.takeIf { it.server == webAddress(url)?.authority }?.fingerprint

    fun trusting(fingerprint: String): ConnectionForm =
        copy(pin = webAddress(url)?.authority?.let { Pin(it, fingerprint) })

    /** What still has to be typed, or `null` when it can be tried. */
    @StringRes
    fun missing(): Int? =
        when (kind) {
            ConnectionKind.SMB -> {
                when {
                    host.isBlank() -> R.string.form_missing_address
                    portNumber() == null -> R.string.form_bad_port
                    signIn == SmbSignIn.ACCOUNT && user.isBlank() -> R.string.form_missing_user
                    else -> null
                }
            }

            ConnectionKind.WEB_DAV -> {
                if (webAddress(url) == null) R.string.form_missing_address else null
            }

            ConnectionKind.S3 -> {
                when {
                    endpoint.isNotBlank() && webAddress(endpoint) == null -> R.string.form_bad_endpoint
                    bucket.isBlank() -> R.string.form_missing_bucket
                    user.isBlank() || (password.isEmpty() && kept?.hasSecret != true) -> R.string.form_missing_key
                    else -> null
                }
            }

            ConnectionKind.GOOGLE_DRIVE -> {
                R.string.kind_drive_body
            }

            // Has no form yet, so nothing can be saved by this one.
            ConnectionKind.SSH -> {
                R.string.kind_ssh
            }
        }

    /** One share is wanted and not said which. It can be tried, and the server says which there are. */
    val needsShare: Boolean get() = kind == ConnectionKind.SMB && !allShares && share.isBlank()

    /** Servers of one's own rarely have a name for each bucket. */
    val isBucketInHost: Boolean get() = bucketInHost ?: endpoint.isBlank()

    /** Whether a password would travel where others on the network can read it. */
    fun isInTheOpen(): Boolean =
        kind == ConnectionKind.WEB_DAV && webAddress(url)?.scheme == "http" && user.isNotBlank()

    /** What the location is called when nobody names it. */
    fun suggestedName(): String =
        when (kind) {
            ConnectionKind.SMB -> if (allShares || share.isBlank()) host.trim() else share.trim()
            ConnectionKind.WEB_DAV -> webAddress(url)?.host.orEmpty()
            else -> bucket.trim()
        }

    fun finalName(): String = name.trim().ifEmpty(::suggestedName)

    fun draft(): ConnectionDraft =
        ConnectionDraft(name = finalName(), settings = settings(), secret = secret(), accountId = null)

    /** None keeps the one that is stored, and an empty one removes it: a guest has no password. */
    private fun secret(): String? =
        when {
            kind == ConnectionKind.SMB && signIn != SmbSignIn.ACCOUNT -> if (kept == null) null else ""
            else -> password.ifEmpty { null }
        }

    private fun settings(): ConnectionSettings =
        when (kind) {
            ConnectionKind.SMB -> {
                ConnectionSettings.Smb(
                    SmbSettings(
                        host = host.trim(),
                        awayHost = awayHost.optional(),
                        port = portNumber() ?: DEFAULT_PORT,
                        share = if (allShares) "" else share.trim(),
                        user = user.optional().takeIf { signIn == SmbSignIn.ACCOUNT },
                        domain = domain.optional().takeIf { signIn == SmbSignIn.ACCOUNT },
                        signIn = signIn,
                    ),
                )
            }

            ConnectionKind.WEB_DAV -> {
                ConnectionSettings.WebDav(WebDavSettings(url.trim(), user.optional(), pinned))
            }

            else -> {
                ConnectionSettings.S3(
                    S3Settings(
                        endpoint = endpoint.optional(),
                        region = region.optional(),
                        bucket = bucket.trim(),
                        prefix = prefix.trim(' ', '/').ifEmpty { null },
                        accessKeyId = user.trim(),
                        virtualHostStyle = isBucketInHost,
                    ),
                )
            }
        }

    private fun portNumber(): UShort? = port.trim().toUShortOrNull()?.takeIf { it > 0u }

    companion object {
        private val DEFAULT_PORT: UShort = 445u

        private fun String.optional() = trim().ifEmpty { null }

        /** The form of a connection that is there. Its password is never given out, so that field is empty. */
        fun of(
            record: ConnectionRecord,
            oneShare: Boolean = false,
        ): ConnectionForm {
            val form = ConnectionForm(record.kind, name = record.name, kept = Kept(record.hasSecret))
            return when (val settings = record.settings) {
                is ConnectionSettings.Smb -> {
                    val smb = settings.smb
                    form.copy(
                        host = smb.host,
                        awayHost = smb.awayHost.orEmpty(),
                        port = smb.port.toString(),
                        signIn = smb.signIn,
                        allShares = smb.share.isEmpty() && !oneShare,
                        share = smb.share,
                        user = smb.user.orEmpty(),
                        domain = smb.domain.orEmpty(),
                    )
                }

                is ConnectionSettings.WebDav -> {
                    val dav = settings.webdav
                    form.copy(
                        url = dav.url,
                        user = dav.user.orEmpty(),
                        pin = dav.pinnedCertificate?.let { Pin(webAddress(dav.url)?.authority.orEmpty(), it) },
                    )
                }

                is ConnectionSettings.S3 -> {
                    val s3 = settings.s3
                    form.copy(
                        endpoint = s3.endpoint.orEmpty(),
                        region = s3.region.orEmpty(),
                        bucket = s3.bucket,
                        user = s3.accessKeyId,
                        prefix = s3.prefix.orEmpty(),
                        bucketInHost = s3.virtualHostStyle,
                    )
                }

                is ConnectionSettings.GoogleDrive, is ConnectionSettings.Ssh -> {
                    form
                }
            }
        }

        /** The address as one, or `null` when it is not one a server can have. */
        fun webAddress(text: String): URI? =
            try {
                URI(text.trim()).takeIf { it.scheme in setOf("http", "https") && !it.host.isNullOrEmpty() }
            } catch (_: URISyntaxException) {
                null
            }
    }
}
