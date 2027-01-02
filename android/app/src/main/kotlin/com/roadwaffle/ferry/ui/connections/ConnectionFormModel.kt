package com.roadwaffle.ferry.ui.connections

import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.FoundServer
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionReport
import uniffi.ferry_ffi.ConnectionState
import uniffi.ferry_ffi.ConnectionTestRun
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.ServerCertificate

data class ConnectionFormState(
    val form: ConnectionForm,
    val busy: Boolean = false,
    /** The server is being asked, which can be stopped. */
    val testing: Boolean = false,
    /** The connection last tried and what came of it. */
    val tested: ConnectionDraft? = null,
    val report: ConnectionReport? = null,
    val problem: Problem? = null,
    /** What was asked about a certificate nobody vouches for, until the person answers. */
    val certificate: CertificateQuestion? = null,
    /** What would send a password for anybody on the way to read, until the person answers (SPEC §8.6). */
    val inTheOpen: (suspend () -> Unit)? = null,
    /** What needs the shares as they are, so that they cannot be chosen anew. */
    val sharesUse: SharesUse? = null,
    /** Whether that is known. Until it is, they cannot be changed. */
    val sharesKnown: Boolean = true,
) {
    val canChangeShares: Boolean get() = sharesKnown && sharesUse == null

    /** Whether the report still speaks of what is typed now. */
    val isCurrent: Boolean get() = report != null && tested?.copy(name = "") == form.draft().copy(name = "")

    /** It could not be reached: the server may only be elsewhere today, and what was typed can wait for it. */
    val canSaveForLater: Boolean get() =
        !busy && !form.needsShare && isCurrent &&
            report?.state == ConnectionState.UNREACHABLE
}

data class CertificateQuestion(
    val host: String,
    val certificate: ServerCertificate,
    /** The one trusted until now. */
    val before: String?,
    /** What the person was doing when it came up, which goes on once it is trusted. */
    val then: suspend () -> Unit,
)

/** A sync or a vault keeps its place by the share: with another one it would point somewhere else. */
enum class SharesUse(
    @StringRes val words: Int,
) {
    SYNCS(R.string.form_shares_syncs),
    VAULT(R.string.form_shares_vault),
}

/**
 * Tries a connection, and adds it with its location only when it works. With [editing], the form of one that is
 * there: it is saved whenever it is complete, since a server that is away today can still be described.
 */
class ConnectionFormModel(
    private val core: CoreInterface,
    kind: ConnectionKind,
    private val editing: ConnectionRecord? = null,
    oneShare: Boolean = false,
    found: FoundServer? = null,
) : ViewModel() {
    private val mutableState =
        MutableStateFlow(
            ConnectionFormState(
                editing?.let { ConnectionForm.of(it, oneShare) }
                    ?: ConnectionForm(kind).let { if (found == null) it else it.at(found) },
                sharesKnown = editing == null || kind != ConnectionKind.SMB,
            ),
        )
    val state: StateFlow<ConnectionFormState> = mutableState.asStateFlow()
    private var run: ConnectionTestRun? = null

    /** The server that may have the password unencrypted: the one answered for, or saved so before. */
    private var openTo: String? =
        state.value.form
            .takeIf { editing != null && it.isInTheOpen() }
            ?.server()

    init {
        if (editing != null && kind == ConnectionKind.SMB) viewModelScope.launch { learnSharesUse(editing) }
    }

    private suspend fun learnSharesUse(connection: ConnectionRecord) {
        var found: SharesUse? = null
        quietly {
            // Syncs' own folders too: each is a location on the connection.
            for (location in core.locations().filter { it.connectionId == connection.id }) {
                val use = core.locationUse(location.id)
                if (use.removable) continue
                found =
                    if (use.syncsAsHub + use.syncTargets > 0u || use.vaults == 0uL) SharesUse.SYNCS else SharesUse.VAULT
                if (found == SharesUse.SYNCS) break
            }
        }
        mutableState.update {
            // Opened to choose one share, and it cannot be: as it was.
            val was = ConnectionForm.of(connection)
            val form = if (found == null) it.form else it.form.copy(allShares = was.allShares, share = was.share)
            it.copy(form = form, sharesUse = found, sharesKnown = true)
        }
    }

    fun change(edit: (ConnectionForm) -> ConnectionForm) = mutableState.update { it.copy(form = edit(it.form)) }

    fun test() = work(::justTest)

    private suspend fun justTest() {
        tryIt(::justTest)
    }

    /** Ends a test that takes too long. */
    fun stopTest() {
        run?.cancel()
    }

    fun add(onAdded: (Long) -> Unit) = work { testAndAdd(onAdded) }

    private suspend fun testAndAdd(onAdded: (Long) -> Unit) {
        // With no share named, what works is the whole server, and that is not what the form says.
        if (tryIt { testAndAdd(onAdded) } && !state.value.form.needsShare) onAdded(save(state.value.form))
    }

    /** Keeps what was typed for a server that is away now. Nothing is asked of it. */
    fun saveForLater(onAdded: (Long) -> Unit) = work { onAdded(save(state.value.form, reachable = false)) }

    fun answerCertificate(trusts: Boolean) {
        val question = state.value.certificate ?: return
        mutableState.update { it.copy(certificate = null) }
        if (trusts) {
            change { it.trusting(question.certificate.fingerprint) }
            work(question.then)
        } else {
            mutableState.update { it.copy(problem = refusedCertificate) }
        }
    }

    fun keepPrivate() = mutableState.update { it.copy(inTheOpen = null) }

    /** The password may go to this server unencrypted: [job], which waited for that, goes on. */
    fun sendInTheOpen(job: suspend () -> Unit) {
        keepPrivate()
        openTo = state.value.form.server()
        work(job)
    }

    private fun ConnectionForm.server(): String? = ConnectionForm.webAddress(url)?.authority

    fun forgetCertificate() = mutableState.update { it.copy(form = it.form.copy(pin = null), report = null) }

    /** Saves what was changed. */
    fun save(onSaved: () -> Unit) =
        work {
            core.updateConnection(checkNotNull(editing).id, state.value.form.draft())
            onSaved()
        }

    /** [again]: what goes on once a certificate that stopped the test is trusted. */
    private suspend fun tryIt(again: suspend () -> Unit): Boolean {
        val now = state.value
        if (now.isCurrent && now.report?.ok == true) return true
        val draft = now.form.draft()
        mutableState.update { it.copy(tested = null, report = null, testing = true) }
        val run = editing?.let { core.testConnectionEdit(it.id, draft) } ?: core.testConnectionDraft(draft)
        this.run = run
        val report =
            try {
                run.wait()
            } finally {
                this.run = null
                mutableState.update { it.copy(testing = false) }
            }
        if (report.failure?.isUntrusted() == true) {
            val question = question(now.form, again)
            if (question != null) {
                mutableState.update { it.copy(certificate = question) }
                return false
            }
        }
        mutableState.update {
            it.copy(
                tested = draft,
                report = report,
                problem = report.failure?.problem(now.form.kind),
            )
        }
        return report.ok
    }

    /** The certificate the server shows, unless there is none to ask about. Only WebDAV can keep a trusted one. */
    private suspend fun question(
        form: ConnectionForm,
        then: suspend () -> Unit,
    ): CertificateQuestion? {
        if (form.kind != ConnectionKind.WEB_DAV) return null
        return core.presented(form.url.trim(), form.pinned)?.copy(then = then)
    }

    private suspend fun save(
        form: ConnectionForm,
        reachable: Boolean = true,
    ): Long {
        val connection = core.addConnection(form.draft())
        try {
            return core
                .addLocation(
                    LocationDraft(
                        name = form.finalName(),
                        connectionId = connection.id,
                        path = form.folder.trim().trim('/'),
                        bookmark = null,
                        createFolder = false,
                        probe = reachable,
                    ),
                ).id
        } catch (error: Exception) {
            // A connection with no location would be nowhere to be seen.
            quietly { core.removeConnection(connection.id) }
            throw error
        }
    }

    private fun work(job: suspend () -> Unit) {
        if (state.value.busy || state.value.form.missing() != null) return
        // Before it is sent the first time, and not only before it is kept: a test sends it too.
        if (state.value.form.isInTheOpen() && openTo != state.value.form.server()) {
            mutableState.update { it.copy(inTheOpen = job) }
            return
        }
        mutableState.update { it.copy(busy = true, problem = null) }
        viewModelScope.launch {
            try {
                job()
            } catch (error: Exception) {
                if (!error.isCancelled()) mutableState.update { it.copy(problem = error.problem()) }
            } finally {
                mutableState.update { it.copy(busy = false) }
            }
        }
    }
}
