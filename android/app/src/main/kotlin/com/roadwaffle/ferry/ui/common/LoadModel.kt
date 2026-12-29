package com.roadwaffle.ferry.ui.common

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event

data class LoadState<T>(
    /** What was read last; it stays while it is read again. */
    val value: T? = null,
    /** Why it could not be read. */
    val problem: Problem? = null,
    /** Why something the person asked for failed. */
    val failed: Problem? = null,
    /** Something the person asked for is under way. */
    val working: Boolean = false,
)

/** One screen that reads something from the core, reads it again when it may have changed, and acts on it. */
class LoadModel<T>(
    events: Flow<Event>,
    private val changes: (Event) -> Boolean,
    private val read: suspend () -> T,
) : ViewModel() {
    private val mutableState = MutableStateFlow(LoadState<T>())
    val state: StateFlow<LoadState<T>> = mutableState.asStateFlow()

    init {
        viewModelScope.launch { events.collect { if (changes(it) || it is Event.Missed) load() } }
        viewModelScope.launch { load() }
    }

    private suspend fun load() {
        try {
            val value = read()
            mutableState.update { it.copy(value = value, problem = null) }
        } catch (stopped: CancellationException) {
            throw stopped
        } catch (error: Exception) {
            mutableState.update { it.copy(problem = error.problem()) }
        }
    }

    /** Does one thing at a time, then reads again. */
    fun act(work: suspend () -> Unit) {
        if (state.value.working) return
        mutableState.update { it.copy(working = true) }
        viewModelScope.launch {
            try {
                work()
            } catch (error: Exception) {
                if (!error.isCancelled()) mutableState.update { it.copy(failed = error.problem()) }
            } finally {
                mutableState.update { it.copy(working = false) }
            }
            load()
        }
    }

    fun failureSeen() = mutableState.update { it.copy(failed = null) }
}
