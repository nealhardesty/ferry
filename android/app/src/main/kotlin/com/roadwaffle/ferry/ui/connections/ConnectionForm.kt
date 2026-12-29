package com.roadwaffle.ferry.ui.connections

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionKind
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
) {
    /** What still has to be typed, or `null` when it can be tried. */
    @StringRes
    fun missing(): Int? =
        when (kind) {
            ConnectionKind.SMB -> {
                when {
                    host.isBlank() -> R.string.form_missing_address
                    portNumber() == null -> R.string.form_bad_port
                    signIn == SmbSignIn.ACCOUNT && user.isBlank() -> R.string.form_missing_user
                    !allShares && share.isBlank() -> R.string.form_missing_share
                    else -> null
                }
            }

            ConnectionKind.WEB_DAV -> {
                if (webAddress(url) == null) R.string.form_missing_address else null
            }

            ConnectionKind.S3 -> {
                when {
                    bucket.isBlank() -> R.string.form_missing_bucket
                    user.isBlank() || password.isEmpty() -> R.string.form_missing_key
                    else -> null
                }
            }

            ConnectionKind.GOOGLE_DRIVE -> {
                R.string.kind_drive_body
            }
        }

    /** Whether a password would travel where others on the network can read it. */
    fun isInTheOpen(): Boolean =
        kind == ConnectionKind.WEB_DAV && webAddress(url)?.scheme == "http" && user.isNotBlank()

    /** What the location is called when nobody names it. */
    fun suggestedName(): String =
        when (kind) {
            ConnectionKind.SMB -> if (allShares) host.trim() else share.trim()
            ConnectionKind.WEB_DAV -> webAddress(url)?.host.orEmpty()
            else -> bucket.trim()
        }

    fun finalName(): String = name.trim().ifEmpty(::suggestedName)

    fun draft(): ConnectionDraft =
        ConnectionDraft(
            name = finalName(),
            settings = settings(),
            secret = password.takeIf { it.isNotEmpty() && (kind != ConnectionKind.SMB || signIn == SmbSignIn.ACCOUNT) },
            accountId = null,
        )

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
                ConnectionSettings.WebDav(WebDavSettings(url.trim(), user.optional(), pinnedCertificate = null))
            }

            else -> {
                ConnectionSettings.S3(
                    S3Settings(
                        endpoint = endpoint.optional(),
                        region = region.optional(),
                        bucket = bucket.trim(),
                        prefix = null,
                        accessKeyId = user.trim(),
                        // Servers of one's own rarely have a name for each bucket.
                        virtualHostStyle = endpoint.isBlank(),
                    ),
                )
            }
        }

    private fun portNumber(): UShort? = port.trim().toUShortOrNull()?.takeIf { it > 0u }

    companion object {
        private val DEFAULT_PORT: UShort = 445u

        private fun String.optional() = trim().ifEmpty { null }

        /** The address as one, or `null` when it is not one a server can have. */
        fun webAddress(text: String): URI? =
            try {
                URI(text.trim()).takeIf { it.scheme in setOf("http", "https") && !it.host.isNullOrEmpty() }
            } catch (_: URISyntaxException) {
                null
            }
    }
}
