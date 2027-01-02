package com.roadwaffle.ferry.ui.common

import android.content.Context
import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import uniffi.ferry_ffi.ServerCertificate
import java.security.cert.CertificateException
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate

/** What a certificate says of itself. Nothing of it is proof: that is what the fingerprint is for. */
data class CertificateFacts(
    val subject: String?,
    val untilMs: Long?,
    /** It is signed by nobody but itself. */
    val own: Boolean,
) {
    fun expired(now: Long = System.currentTimeMillis()): Boolean = untilMs != null && untilMs < now

    companion object {
        fun of(der: ByteArray): CertificateFacts {
            val read =
                try {
                    CertificateFactory.getInstance("X.509").generateCertificate(der.inputStream()) as X509Certificate
                } catch (_: CertificateException) {
                    return CertificateFacts(null, null, own = true)
                }
            val subject = read.subjectX500Principal
            return CertificateFacts(
                commonName(subject.name) ?: subject.name.ifEmpty { null },
                read.notAfter.time,
                subject == read.issuerX500Principal,
            )
        }

        private fun commonName(name: String): String? =
            Regex("(?:^|,)CN=((?:\\\\.|[^,\\\\])+)")
                .find(name)
                ?.groupValues
                ?.get(1)
                ?.replace(Regex("\\\\(.)"), "$1")

        /** In lines of eight pairs, to compare by eye. */
        fun lines(fingerprint: String): String =
            fingerprint.split(':').chunked(8).joinToString("\n") { it.joinToString(":") }

        /** As people compare it, from the 64 digits that are kept. */
        fun shown(hex: String): String = hex.uppercase().chunked(2).joinToString(":")
    }
}

/** A server that vouches for itself: what that means, its fingerprint, and the choice (SPEC §8.7). */
@Composable
fun CertificateDialog(
    host: String,
    certificate: ServerCertificate,
    /** The one trusted until now, as 64 digits, when the server shows another. */
    before: String? = null,
    onAnswer: (Boolean) -> Unit,
) {
    val facts = remember(certificate) { CertificateFacts.of(certificate.der) }
    val context = LocalContext.current
    AlertDialog(
        // Only one of the two buttons answers.
        onDismissRequest = {},
        confirmButton = {
            TextButton({ onAnswer(true) }, Modifier.testTag("trust")) {
                Text(stringResource(R.string.certificate_trust))
            }
        },
        dismissButton = { TextButton({ onAnswer(false) }) { Text(stringResource(R.string.certificate_dont)) } },
        title = {
            AwayFromFold()
            Text(stringResource(R.string.certificate_title))
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Text(
                    when {
                        before != null -> {
                            stringResource(R.string.certificate_changed, host)
                        }

                        facts.untilMs != null && facts.expired() -> {
                            stringResource(R.string.certificate_expired, host, day(context, facts.untilMs))
                        }

                        else -> {
                            stringResource(
                                if (facts.own) R.string.certificate_own else R.string.certificate_other,
                                host,
                            )
                        }
                    },
                )
                facts.subject?.let { Fact(stringResource(R.string.certificate_subject), it) }
                facts.untilMs?.let { Fact(stringResource(R.string.certificate_until), day(context, it)) }
                Print(
                    stringResource(R.string.certificate_fingerprint),
                    certificate.fingerprintShown,
                    Modifier.testTag("fingerprint"),
                )
                before?.let { Print(stringResource(R.string.certificate_before), CertificateFacts.shown(it)) }
                Text(stringResource(R.string.certificate_compare))
            }
        },
    )
}

/** With its year: one that lasts ten years would otherwise seem to end this month. */
private fun day(
    context: Context,
    ms: Long,
): String = DateUtils.formatDateTime(context, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR)

@Composable
private fun Fact(
    title: String,
    value: String,
) = Column {
    Text(title, style = MaterialTheme.typography.titleSmall)
    Text(value, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun Print(
    title: String,
    fingerprint: String,
    modifier: Modifier = Modifier,
) = Column {
    Text(title, style = MaterialTheme.typography.titleSmall)
    SelectionContainer {
        Text(
            CertificateFacts.lines(fingerprint),
            modifier,
            style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
        )
    }
}
