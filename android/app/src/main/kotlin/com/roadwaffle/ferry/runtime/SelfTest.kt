package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SelfTestCheck
import uniffi.ferry_ffi.SelfTestOptions
import uniffi.ferry_ffi.SelfTestRun
import uniffi.ferry_ffi.SelfTestStep

data class SelfTestState(
    val running: Boolean = false,
    val steps: Map<SelfTestCheck, SelfTestStep> = emptyMap(),
    val problem: Problem? = null,
) {
    /** The one at work now: they run in order, so it is the first without a result. */
    val current: SelfTestCheck? get() = if (running) SHOWN.firstOrNull { it !in steps } else null

    companion object {
        /** Those that say something here: Ferry on Android gives the core no store of its own to check. */
        val SHOWN = listOf(SelfTestCheck.RUNTIME, SelfTestCheck.FOLDERS, SelfTestCheck.SECRETS)
    }
}

/** The core's check of itself. What it found is kept for the diagnostic report until Ferry ends. */
class SelfTest(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
) {
    private val mutableState = MutableStateFlow(SelfTestState())
    val state: StateFlow<SelfTestState> = mutableState.asStateFlow()
    private var run: SelfTestRun? = null

    fun begin() {
        if (mutableState.value.running) return
        mutableState.value = SelfTestState(running = true)
        scope.launch {
            // Listening first, so that no step is missed.
            val following =
                launch(start = CoroutineStart.UNDISPATCHED) {
                    events.filterIsInstance<Event.SelfTestProgress>().collect { add(it.step) }
                }
            try {
                // A short rest before each check, so that its name can be read.
                val begun = core.selfTest(SelfTestOptions(REST_MS))
                run = begun
                begun.wait().steps.forEach(::add)
            } catch (error: Exception) {
                if (!error.isCancelled()) mutableState.update { it.copy(problem = error.problem()) }
            } finally {
                following.cancel()
                run = null
                mutableState.update { it.copy(running = false) }
            }
        }
    }

    fun stop() {
        run?.cancel()
    }

    private fun add(step: SelfTestStep) =
        mutableState.update {
            it.copy(
                steps = it.steps + (step.check to step),
                problem =
                    it.problem ?: step.failure?.problem(),
            )
        }

    private companion object {
        const val REST_MS = 250u
    }
}
