package com.roadwaffle.ferry.ui.vaults

import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.FolderNames
import com.roadwaffle.ferry.runtime.Places
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.childPath
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultCreateRequest

data class VaultFormState(
    val name: String = "",
    val password: String = "",
    val again: String = "",
    val keep: Boolean = false,
    /** Syncs may use the kept password with nobody there. */
    val unattended: Boolean = false,
    val working: Boolean = false,
    val problem: Problem? = null,
) {
    /** What still has to be typed before a vault can be made. */
    @StringRes
    fun missing(): Int? =
        when {
            name.isBlank() -> R.string.vault_missing_name
            password.isEmpty() -> R.string.vault_missing_password
            password.length < SHORTEST -> R.string.vault_short_password
            again.isEmpty() -> R.string.vault_missing_again
            again != password -> R.string.vault_different
            else -> null
        }

    /** Never the password (SPEC §25). */
    override fun toString() = "VaultFormState(working=$working)"

    companion object {
        const val SHORTEST = 8
    }
}

/** Makes a vault, adds one that is there, and opens one (SPEC §10.3, §10.7). */
class VaultsModel(
    private val core: CoreInterface,
    private val places: Places,
) : ViewModel() {
    private val mutableState = MutableStateFlow(VaultFormState())
    val state: StateFlow<VaultFormState> = mutableState.asStateFlow()

    fun edit(change: (VaultFormState) -> VaultFormState) =
        mutableState.update { now ->
            val next = change(now)
            if (next == now) now else next.copy(problem = null)
        }

    /** A new folder named after the vault, inside the folder that was chosen; then the vault in it. */
    fun create(
        location: Long,
        folder: String,
        onOpen: (Long) -> Unit,
    ) = work {
        val form = state.value
        val name = form.name.trim()
        val storage =
            core.addSyncFolder(location, childPath(folder, FolderNames.safe(name)), createFolder = true)
        try {
            core
                .createVault(
                    VaultCreateRequest(
                        locationId = storage.id,
                        name = name,
                        password = form.password,
                        cipher = VaultCipher.AES_GCM,
                        keepPassword = form.keep,
                        unattended = form.keep && form.unattended,
                        lockAfterSecs = null,
                    ),
                ).vault.locationId
        } catch (error: Exception) {
            forget(storage.id)
            throw error
        }?.let(onOpen)
    }

    /** Adds the vault a folder holds and opens it. It is not kept unless the password opens it. */
    fun openHere(
        location: Long,
        folder: String,
        name: String,
        onOpen: (Long) -> Unit,
    ) = work {
        val storage =
            if (folder.isEmpty()) {
                places.state.value
                    .location(location)
                    ?.id ?: location
            } else {
                core.addSyncFolder(location, folder, createFolder = false).id
            }
        val vault =
            try {
                core.addVault(storage, name).vault.id
            } catch (error: Exception) {
                if (folder.isNotEmpty()) forget(storage)
                throw error
            }
        try {
            unlocked(vault)?.let(onOpen)
        } catch (error: Exception) {
            letGo { core.removeVault(vault) }
            if (folder.isNotEmpty()) forget(storage)
            throw error
        }
    }

    fun unlock(
        vault: Long,
        onOpen: (Long) -> Unit,
    ) = work { unlocked(vault)?.let(onOpen) }

    private suspend fun unlocked(vault: Long): Long? {
        val form = state.value
        val status = core.unlockVault(vault, form.password.ifEmpty { null }, skipUnreadable = false)
        // Nothing typed: it is the kept one that opened it.
        if (form.keep && form.password.isNotEmpty() && !status.vault.keepPassword) {
            core.updateVault(vault, status.vault.settings(keep = true, unattended = form.unattended), form.password)
        }
        return status.vault.locationId
    }

    /** The place that was made only to hold this vault goes again. No file is touched. */
    private suspend fun forget(storage: Long) {
        letGo { core.removeLocation(storage) }
    }

    /** Undoes a step, also when the screen was left meanwhile. */
    private suspend fun letGo(undo: suspend () -> Unit) = withContext(NonCancellable) { quietly { undo() } }

    private fun work(action: suspend () -> Unit) {
        if (state.value.working) return
        mutableState.update { it.copy(working = true, problem = null) }
        viewModelScope.launch {
            try {
                action()
                // The core has the password; nothing here needs it any more.
                mutableState.value = VaultFormState()
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                mutableState.update { it.copy(working = false, problem = error.problem()) }
            } finally {
                places.reload()
            }
        }
    }
}

fun uniffi.ferry_ffi.VaultRecord.settings(
    keep: Boolean = keepPassword,
    unattended: Boolean = this.unattended,
    name: String = this.name,
) = uniffi.ferry_ffi.VaultSettings(name, lockAfterSecs, keepPassword = keep, unattended = keep && unattended)
