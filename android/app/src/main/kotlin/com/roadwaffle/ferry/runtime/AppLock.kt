package com.roadwaffle.ferry.runtime

import android.os.SystemClock
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.PinCheck

/** What the lock screen says went wrong. */
sealed interface LockProblem {
    /** The finger, the face or the passcode was refused. */
    data object Refused : LockProblem

    /** The phone has no passcode any more, so there is nothing to ask for. */
    data object NoPasscode : LockProblem

    data class WrongPin(
        /** Before Ferry makes one wait; `null` once it has. */
        val left: Int?,
    ) : LockProblem

    /** The settings say a PIN and none is kept here. The phone's passcode stands in. */
    data object PinMissing : LockProblem
}

data class LockState(
    /** Until this is so nothing of Ferry's is drawn. */
    val decided: Boolean = false,
    val enabled: Boolean = false,
    val locked: Boolean = false,
    /** Seconds away before it applies. Zero: at once. */
    val after: Long = 0,
    /** A PIN of Ferry's own stands behind the finger, not the phone's passcode. */
    val pin: Boolean = false,
    val biometrics: Boolean = false,
    /** There is a finger or a face, but not one the PIN has vouched for. */
    val changed: Boolean = false,
    val asking: Boolean = false,
    val problem: LockProblem? = null,
    /** No PIN is looked at before this time of the clock. */
    val waitUntil: Long? = null,
) {
    val open: Boolean get() = decided && !locked

    /** Whether a finger or a face opens Ferry now. */
    val offersBiometrics: Boolean get() = biometrics && !changed
}

/** A change to the lock that only the PIN makes. */
sealed interface PinChange {
    data object SwitchOff : PinChange

    data object UsePasscode : PinChange

    /** Never what it is (SPEC §25). */
    class NewPin(
        val pin: String,
    ) : PinChange
}

/** What came of a change: done, or why not. */
sealed interface LockChange {
    data object Done : LockChange

    data object Refused : LockChange

    data object Cancelled : LockChange

    data object NoPasscode : LockChange

    data class WrongPin(
        val left: Int?,
        val waitUntil: Long?,
    ) : LockChange

    data class Failed(
        val problem: Problem,
    ) : LockChange
}

/**
 * The app lock (SPEC §14.3). It guards what is on the screen and is no second encryption: when it applies, every vault
 * locks and nothing of Ferry's is drawn. Syncs go on. The PIN itself, its tries and its waits are the core's.
 */
class AppLock(
    private val core: CoreInterface,
    private val scope: CoroutineScope,
    val owner: Owner,
    /** Time that goes on while the phone sleeps, and that nobody can set. */
    private val clock: () -> Long = SystemClock::elapsedRealtime,
    private val visible: () -> Boolean = Visibility::isVisible,
) {
    private val mutableState = MutableStateFlow(LockState())
    val state: StateFlow<LockState> = mutableState.asStateFlow()

    private var leftAt: Long? = null
    private var applies: Job? = null

    /** A Ferry that locks starts locked. */
    suspend fun begin() {
        try {
            val on = core.settingBool(ON)
            val wantsPin = core.settingText(BEHIND) == PIN
            val held = core.pinState()
            var problem: LockProblem? = null
            var pin = wantsPin && held.isSet
            if (wantsPin && !held.isSet) {
                core.setSettingText(BEHIND, PASSCODE)
                if (on) problem = LockProblem.PinMissing
            } else if (!wantsPin && held.isSet) {
                if (on) {
                    // Ferry ended between keeping the PIN and saying so. It was chosen, so it holds.
                    core.setSettingText(BEHIND, PIN)
                    pin = true
                } else {
                    core.discardPinRecord()
                }
            }
            mutableState.update {
                it.copy(enabled = on, after = core.settingInt(AFTER), pin = pin, waitUntil = held.waitUntilMs)
            }
            if (on) lock(problem)
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            // Not knowing is no reason to show everything. The phone's owner can still open it.
            mutableState.update { it.copy(enabled = true) }
            lock()
        }
        look()
        mutableState.update { it.copy(decided = true) }
    }

    /** The last of Ferry's screens is gone. */
    fun left() {
        val now = state.value
        // The phone's own question can be a screen of its own.
        if (!now.enabled || now.locked || now.asking) return
        leftAt = clock()
        if (now.after == 0L) return lock()
        applies =
            scope.launch {
                delay(now.after * MILLIS)
                if (leftAt != null) lock()
            }
    }

    /** One of Ferry's screens is back. Whether it is locked is known when this returns. */
    fun returned() {
        applies?.cancel()
        val away = leftAt?.let { clock() - it }
        leftAt = null
        if (away != null && state.value.enabled && away >= state.value.after * MILLIS) lock()
        look()
    }

    private fun lock(problem: LockProblem? = null) {
        if (state.value.locked) return
        mutableState.update { it.copy(locked = true, problem = problem) }
        core.reportAppLock(true)
    }

    private fun open() {
        mutableState.update { it.copy(locked = false, problem = null, waitUntil = null) }
        core.reportAppLock(false)
    }

    /** Fingers are added and passcodes taken away while Ferry is not looking. */
    fun look() {
        val has = owner.hasBiometrics()
        mutableState.update { it.copy(biometrics = has, changed = has && it.pin && !owner.isTrusted()) }
    }

    /** Asks the phone for its owner. With a PIN this is the finger or the face alone; the keypad does the rest. */
    suspend fun unlock() {
        val now = state.value
        if (!now.locked || (now.pin && !now.offersBiometrics)) return
        when (ask(R.string.lock_unlock_ferry, passcode = !now.pin) ?: return) {
            OwnerAnswer.YES -> {
                if (now.pin) quietly { core.forgivePinTries() }
                open()
            }

            OwnerAnswer.REFUSED -> {
                mutableState.update { it.copy(problem = LockProblem.Refused) }
            }

            OwnerAnswer.UNAVAILABLE -> {
                if (!now.pin) mutableState.update { it.copy(problem = LockProblem.NoPasscode) }
            }

            OwnerAnswer.CANCELLED -> {}
        }
    }

    /** `null` when something is asked already. */
    private suspend fun ask(
        title: Int,
        passcode: Boolean,
    ): OwnerAnswer? {
        if (!take()) return null
        var answer: OwnerAnswer? = null
        try {
            answer = owner.ask(title, passcode)
        } finally {
            mutableState.update { it.copy(asking = false) }
            // Whoever left while it asked has left, unless it was the owner, on a screen of the phone's own.
            if (answer != OwnerAnswer.YES && !visible()) left()
        }
        return answer
    }

    private fun take(): Boolean {
        while (true) {
            val now = state.value
            if (now.asking) return false
            if (mutableState.compareAndSet(now, now.copy(asking = true))) return true
        }
    }

    /** A PIN typed on the lock screen. */
    suspend fun enter(pin: String): LockChange {
        if (!state.value.locked || !state.value.pin || !take()) return LockChange.Cancelled
        return try {
            val result = counted { core.checkPin(pin) }
            when (result) {
                LockChange.Done -> {
                    vouch()
                    open()
                }

                is LockChange.WrongPin -> {
                    mutableState.update {
                        it.copy(problem = LockProblem.WrongPin(result.left), waitUntil = result.waitUntil)
                    }
                }

                else -> {}
            }
            result
        } finally {
            mutableState.update { it.copy(asking = false) }
        }
    }

    /** The wait is over: the keypad comes back by itself. */
    suspend fun waited() =
        quietly {
            val until = core.pinState().waitUntilMs
            mutableState.update { it.copy(waitUntil = until) }
        }

    /** The phone has no passcode any more, so the lock can hold nobody: it goes, and Ferry opens. */
    suspend fun giveUp() {
        if (state.value.problem != LockProblem.NoPasscode || owner.hasPasscode()) return
        quietly { core.setSettingBool(ON, false) }
        mutableState.update { it.copy(enabled = false) }
        open()
    }

    /** On or off while the phone's passcode is behind it. Either way the phone knows its owner first. */
    suspend fun turn(on: Boolean): LockChange {
        if (state.value.pin) return LockChange.Refused
        return confirmed(if (on) R.string.lock_confirm_on else R.string.lock_confirm_off) {
            core.setSettingBool(ON, on)
            mutableState.update { it.copy(enabled = on) }
        }
    }

    /** A first PIN, in place of the phone's passcode. */
    suspend fun adopt(pin: String): LockChange {
        if (!state.value.enabled || state.value.pin) return LockChange.Refused
        return confirmed(R.string.lock_confirm_pin) {
            core.setPin(null, pin)
            core.setSettingText(BEHIND, PIN)
            mutableState.update { it.copy(pin = true) }
            vouch()
        }
    }

    /** Whether this is the PIN. A wrong one counts as it does on the lock screen. */
    suspend fun check(pin: String): LockChange = counted { core.checkPin(pin) }

    /** What only the PIN changes: no finger and no passcode serves here. */
    suspend fun change(
        to: PinChange,
        current: String,
    ): LockChange {
        val result =
            counted {
                if (to is PinChange.NewPin) core.setPin(current, to.pin) else core.removePin(current)
            }
        if (result != LockChange.Done) return result
        return attempt {
            if (to is PinChange.NewPin) return@attempt vouch()
            core.setSettingText(BEHIND, PASSCODE)
            mutableState.update { it.copy(pin = false, changed = false) }
            if (to == PinChange.SwitchOff) {
                core.setSettingBool(ON, false)
                mutableState.update { it.copy(enabled = false) }
            }
        }
    }

    suspend fun applyAfter(seconds: Long): LockChange =
        attempt {
            core.setSettingInt(AFTER, seconds)
            mutableState.update { it.copy(after = seconds) }
        }

    private fun vouch() {
        owner.trust()
        look()
    }

    private suspend fun confirmed(
        title: Int,
        work: suspend () -> Unit,
    ): LockChange =
        when (ask(title, passcode = true)) {
            OwnerAnswer.YES -> attempt(work)
            OwnerAnswer.REFUSED -> LockChange.Refused
            OwnerAnswer.UNAVAILABLE -> LockChange.NoPasscode
            OwnerAnswer.CANCELLED, null -> LockChange.Cancelled
        }

    private suspend fun attempt(work: suspend () -> Unit): LockChange =
        try {
            work()
            LockChange.Done
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            LockChange.Failed(error.problem())
        }

    private suspend fun counted(work: suspend () -> PinCheck): LockChange {
        var answer: PinCheck? = null
        val failed = attempt { answer = work() }
        val check = answer ?: return failed
        if (check.ok) return LockChange.Done
        return LockChange.WrongPin(
            left = (FREE_TRIES - check.wrongTries.toInt()).takeIf { it > 0 && !check.waiting },
            waitUntil = check.waitUntilMs,
        )
    }

    companion object {
        const val SHORTEST = 6
        const val LONGEST = 12

        /** What the setting offers, in seconds. */
        val DELAYS = listOf(0L, 60L, 300L, 900L)

        private const val FREE_TRIES = 5
        private const val MILLIS = 1000L
        private const val ON = "security.app_lock"
        private const val AFTER = "security.app_lock_after_secs"
        private const val BEHIND = "security.app_lock_fallback"
        private const val PIN = "pin"
        private const val PASSCODE = "passcode"
    }
}
