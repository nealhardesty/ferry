package com.roadwaffle.ferry.runtime

import android.content.Context
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.ferry_ffi.CoreInterface

/**
 * Whether Welcome is to be shown (SPEC §22.3): on a fresh install, until it was gone through or passed over, and
 * never again. What is fresh is known by the core, which has just made its database.
 */
class Welcome(
    context: Context,
    core: CoreInterface,
) {
    private val kept = context.getSharedPreferences("welcome", Context.MODE_PRIVATE)
    private val mutableDue =
        MutableStateFlow(
            kept.getBoolean(DUE, false) ||
                (!kept.contains(DUE) && runCatching { core.startReport().databaseCreated }.getOrDefault(false)),
        )
    val due: StateFlow<Boolean> = mutableDue.asStateFlow()

    init {
        // Kept at once: the process may end in the middle, and the next start finds a database.
        kept.edit { putBoolean(DUE, mutableDue.value) }
    }

    fun seen() {
        kept.edit { putBoolean(DUE, false) }
        mutableDue.value = false
    }

    private companion object {
        const val DUE = "due"
    }
}
