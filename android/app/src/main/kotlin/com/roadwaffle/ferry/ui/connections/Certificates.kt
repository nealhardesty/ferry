package com.roadwaffle.ferry.ui.connections

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.CertificateDialog
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.FerryException

/** What the core says of a certificate that is not trusted, from every kind of server. */
const val UNTRUSTED = "store.tls.untrusted"

internal fun FerryException.isUntrusted() = detail().code == UNTRUSTED

/** With advice that holds for this kind of server. */
internal fun Throwable.problem(kind: ConnectionKind): Problem {
    val problem = problem()
    val s3 = problem.code == UNTRUSTED && kind == ConnectionKind.S3
    return if (s3) problem.copy(advice = R.string.certificate_s3_advice) else problem
}

internal val refusedCertificate =
    Problem(R.string.certificate_refused, R.string.certificate_refused_advice, UNTRUSTED)

/** What the server at an address shows. Nothing but the greeting goes to it: no name, no password, no path. */
internal suspend fun CoreInterface.presented(
    address: String,
    before: String?,
): CertificateQuestion? {
    val host = ConnectionForm.webAddress(address)?.host ?: return null
    val certificate =
        try {
            fetchCertificate(address)
        } catch (stopped: CancellationException) {
            throw stopped
        } catch (_: Exception) {
            return null
        }
    return CertificateQuestion(host, certificate, before?.takeIf { it != certificate.fingerprint }) {}
}

/** Keeps the certificate with the connection. Its password stays as it is. */
internal suspend fun CoreInterface.trust(
    connection: ConnectionRecord,
    fingerprint: String,
) {
    val form = ConnectionForm.of(connection).trusting(fingerprint)
    updateConnection(connection.id, form.draft().copy(accountId = connection.accountId))
}

/** The way out where a server's certificate stopped something: it is looked at and trusted there. */
@Composable
fun CheckCertificate(
    ferry: Ferry,
    connectionId: Long?,
    code: String?,
    modifier: Modifier = Modifier,
    onTrusted: () -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val connection = places.connections[connectionId] ?: return
    val dav = (connection.settings as? ConnectionSettings.WebDav)?.webdav
    val scope = rememberCoroutineScope()
    var question by remember { mutableStateOf<CertificateQuestion?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun attempt(work: suspend () -> Unit) {
        busy = true
        scope.launch {
            try {
                work()
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.problem()
            } finally {
                busy = false
            }
        }
    }
    question?.let { asked ->
        CertificateDialog(asked.host, asked.certificate, asked.before) { trusts ->
            question = null
            if (trusts) {
                attempt {
                    ferry.core.trust(connection, asked.certificate.fingerprint)
                    // So that everything that waits for this server hears that it answers.
                    ferry.core.testConnection(connection.id).wait()
                    ferry.places.reload()
                    onTrusted()
                }
            } else {
                problem = refusedCertificate
            }
        }
    }
    ProblemDialog(problem, { problem = null })
    if (dav == null || code != UNTRUSTED) return
    OutlinedButton(
        {
            attempt {
                question = ferry.core.presented(dav.url, dav.pinnedCertificate)
                // The server went away meanwhile: the test says so in its own words.
                if (question == null) {
                    ferry.core
                        .testConnection(connection.id)
                        .wait()
                        .failure
                        ?.let { problem = it.problem() }
                }
            }
        },
        modifier.padding(horizontal = 16.dp).testTag("check-certificate"),
        enabled = !busy,
    ) { Text(stringResource(R.string.certificate_check)) }
}
