package com.roadwaffle.ferry.ui.connections

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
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
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationDraft

data class ConnectionFormState(
    val form: ConnectionForm,
    val busy: Boolean = false,
    /** The connection last tried and what came of it. */
    val tested: ConnectionDraft? = null,
    val report: ConnectionReport? = null,
    val problem: Problem? = null,
) {
    /** Whether the report still speaks of what is typed now. */
    val isCurrent: Boolean get() = report != null && tested?.copy(name = "") == form.draft().copy(name = "")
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
) : ViewModel() {
    private val mutableState =
        MutableStateFlow(
            ConnectionFormState(editing?.let { ConnectionForm.of(it, oneShare) } ?: ConnectionForm(kind)),
        )
    val state: StateFlow<ConnectionFormState> = mutableState.asStateFlow()

    fun change(edit: (ConnectionForm) -> ConnectionForm) = mutableState.update { it.copy(form = edit(it.form)) }

    fun test() = work { tryIt() }

    fun add(onAdded: (Long) -> Unit) =
        work {
            if (tryIt()) onAdded(save(state.value.form))
        }

    /** Saves what was changed. */
    fun save(onSaved: () -> Unit) =
        work {
            core.updateConnection(checkNotNull(editing).id, state.value.form.draft())
            onSaved()
        }

    private suspend fun tryIt(): Boolean {
        val now = state.value
        if (now.isCurrent && now.report?.ok == true) return true
        val draft = now.form.draft()
        mutableState.update { it.copy(tested = null, report = null) }
        val run = editing?.let { core.testConnectionEdit(it.id, draft) } ?: core.testConnectionDraft(draft)
        val report = run.wait()
        mutableState.update { it.copy(tested = draft, report = report, problem = report.failure?.problem()) }
        return report.ok
    }

    private suspend fun save(form: ConnectionForm): Long {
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
                        probe = true,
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
