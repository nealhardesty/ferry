package com.roadwaffle.ferry.ui.drive

import android.content.SharedPreferences
import androidx.annotation.StringRes
import androidx.core.content.edit
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.AppSignature
import com.roadwaffle.ferry.runtime.DriveSignIns
import com.roadwaffle.ferry.runtime.DriveStage
import com.roadwaffle.ferry.runtime.GoogleClientId
import com.roadwaffle.ferry.runtime.quietly
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.AccountRecord

/** What the wizard remembers from one visit to the next: only which steps are ticked. */
interface DriveTicks {
    var route: String?
    var done: Set<String>
}

class SavedTicks(
    private val saved: SharedPreferences,
) : DriveTicks {
    override var route: String?
        get() = saved.getString("route", null)
        set(value) = saved.edit { putString("route", value) }

    override var done: Set<String>
        get() = saved.getStringSet("done", null).orEmpty()
        set(value) = saved.edit { putStringSet("done", value) }
}

/** A signed-in account, and whether it has its Drive in Ferry. */
data class DriveAccount(
    val record: AccountRecord,
    val hasDrive: Boolean,
)

data class DriveWizardState(
    val route: DriveRoute,
    val steps: List<DriveStep>,
    val done: Set<DriveStepKind> = emptySet(),
    /** The step that is open. `null`: none; giving Ferry the ID is next. */
    val current: DriveStepKind? = null,
    /** The step whose page was opened and has not been come back from. */
    val away: DriveStepKind? = null,
    /** The ID Ferry holds for the sign-in. */
    val id: GoogleClientId? = null,
    /** What is being typed. */
    val typed: String = "",
    /** Why the last thing given to Ferry was not taken. */
    @param:StringRes val refused: Int? = null,
    val accounts: List<DriveAccount> = emptyList(),
) {
    /** Google's steps, giving Ferry the ID, and the test. */
    val count: Int get() = steps.size + 2

    fun number(kind: DriveStepKind) = steps.indexOfFirst { it.kind == kind } + 1
}

/**
 * Set Up Google Drive (SPEC §8.5, D-10): the steps on Google's side, ticked
 * as the person comes back from each; the client ID, by whichever way it
 * comes. The sign-in itself is [DriveSignIns], which outlives this screen.
 */
class DriveWizardModel(
    private val drive: DriveSignIns,
    private val app: AppSignature,
    private val ticks: DriveTicks,
) : ViewModel() {
    private val mutableState = MutableStateFlow(remembered())
    val state: StateFlow<DriveWizardState> = mutableState.asStateFlow()

    init {
        viewModelScope.launch {
            quietly {
                drive.kept()?.let { kept ->
                    mutableState.update {
                        if (it.id ==
                            null
                        ) {
                            it.holding(kept)
                        } else {
                            it
                        }
                    }
                }
            }
        }
        viewModelScope.launch {
            drive.state.map { it.stage }.distinctUntilChanged().collect { stage ->
                if (stage == DriveStage.CONNECTED) {
                    // Over: the next time begins with nothing ticked.
                    ticks.route = null
                    ticks.done = emptySet()
                }
                load()
            }
        }
    }

    private fun remembered(): DriveWizardState {
        val route = DriveRoute.entries.firstOrNull { it.name == ticks.route } ?: DriveRoute.JUST_ME
        val steps = DriveStep.of(route, app)
        val done = DriveStepKind.entries.filter { it.name in ticks.done }.toSet()
        return DriveWizardState(route, steps, done, steps.firstOrNull { it.kind !in done }?.kind)
    }

    suspend fun load() =
        quietly {
            val accounts = drive.accounts().map { DriveAccount(it, drive.connection(it) != null) }
            mutableState.update { it.copy(accounts = accounts) }
        }

    fun choose(route: DriveRoute) {
        mutableState.update { now ->
            if (route == now.route) return
            val steps = DriveStep.of(route, app)
            // A step two ways share stays ticked.
            val done = now.done.filter { kind -> steps.any { it.kind == kind } }.toSet()
            now.copy(route = route, steps = steps, done = done, current = steps.firstOrNull { it.kind !in done }?.kind)
        }
        remember()
    }

    fun open(kind: DriveStepKind) = mutableState.update { it.copy(current = if (it.current == kind) null else kind) }

    /** The step's page is about to be opened in the browser. */
    fun leaving(kind: DriveStepKind) = mutableState.update { it.copy(away = kind, current = kind) }

    /** Ferry is in front again: the step whose page was opened is ticked and the next one opens. */
    fun cameBack() {
        val kind = state.value.away ?: return
        mutableState.update { it.copy(away = null) }
        tick(kind, true)
    }

    fun tick(
        kind: DriveStepKind,
        ticked: Boolean,
    ) {
        mutableState.update { now ->
            val done = if (ticked) now.done + kind else now.done - kind
            val next =
                when {
                    !ticked -> kind
                    now.current == kind -> now.steps.firstOrNull { it.kind !in done }?.kind
                    else -> now.current
                }
            now.copy(done = done, current = next)
        }
        remember()
    }

    private fun remember() {
        ticks.route = state.value.route.name
        ticks.done =
            state.value.done
                .map { it.name }
                .toSet()
    }

    // ----- Giving Ferry the ID -----

    fun take(
        read: GoogleClientId.Read,
        @StringRes nothing: Int = R.string.drive_nothing_pasted,
    ) {
        if (read is GoogleClientId.Read.Found) {
            hold(read.id)
            return
        }
        mutableState.update {
            it.copy(
                refused =
                    when (read) {
                        GoogleClientId.Read.ForIPhone -> R.string.drive_for_iphone
                        GoogleClientId.Read.OtherKind -> R.string.drive_other_kind
                        else -> nothing
                    },
            )
        }
    }

    fun type(text: String) = mutableState.update { it.copy(typed = text.replace("\n", ""), refused = null) }

    /** What was typed, when it is a client ID. */
    fun typed() = take(GoogleClientId.read(state.value.typed), R.string.drive_id_hint)

    private fun hold(id: GoogleClientId) {
        mutableState.update { it.holding(id) }
        viewModelScope.launch { quietly { drive.keep(id) } }
    }

    /** With the ID there, Google's steps are behind the person. */
    private fun DriveWizardState.holding(id: GoogleClientId) = copy(id = id, typed = "", refused = null, current = null)

    fun forget() {
        drive.cancel()
        mutableState.update { it.copy(id = null, typed = "", refused = null) }
        viewModelScope.launch { quietly { drive.keep(null) } }
    }

    // ----- Signing in -----

    fun signIn(open: (String) -> Boolean) {
        start(state.value.id?.value ?: return, null, open)
    }

    fun signInAgain(
        account: AccountRecord,
        open: (String) -> Boolean,
    ) = start("", account.id, open)

    private fun start(
        id: String,
        account: Long?,
        open: (String) -> Boolean,
    ) {
        viewModelScope.launch {
            val page = drive.start(id, account) ?: return@launch
            if (!open(page)) drive.noBrowser()
        }
    }

    override fun onCleared() = drive.cancel()
}
