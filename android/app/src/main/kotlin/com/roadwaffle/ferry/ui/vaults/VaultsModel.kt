package com.roadwaffle.ferry.ui.vaults

import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.FolderNames
import com.roadwaffle.ferry.runtime.Places
import com.roadwaffle.ferry.runtime.Syncs
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.childPath
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.isOfStorage
import com.roadwaffle.ferry.words.isWrongPassword
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.vaultProblem
import kotlinx.coroutines.Job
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
import uniffi.ferry_ffi.VaultStatus

data class VaultFormState(
    val name: String = "",
    val password: String = "",
    val again: String = "",
    val keep: Boolean = false,
    /** Syncs may use the kept password with nobody there. */
    val unattended: Boolean = false,
    val cipher: VaultCipher = VaultCipher.AES_GCM,
    /** Seconds without use; `null` is the setting. */
    val lockAfterSecs: UInt? = null,
    /** The chosen folder itself holds the encrypted files, and not a new one in it. */
    val inFolderItself: Boolean = false,
    val working: Boolean = false,
    val problem: Problem? = null,
    /** It is the place of the encrypted files that is in the way. */
    val storageAway: Boolean = false,
    /** How many times a typed password was refused. */
    val refused: Int = 0,
    /** The kept password did not open it: nothing asks for the finger again. */
    val keptFailed: Boolean = false,
    /** A folder is being looked at, and whether a vault was found in it. */
    val looking: Boolean = false,
    val found: Boolean? = null,
    /** The vault that was just made. */
    val made: VaultStatus? = null,
) {
    /** What still has to be typed before a vault can be made. */
    @StringRes
    fun missing(): Int? =
        when {
            name.isBlank() -> R.string.vault_missing_name
            password.isEmpty() -> R.string.vault_missing_password
            password.length < PasswordStrength.SHORTEST -> R.string.vault_short_password
            again.isEmpty() -> R.string.vault_missing_again
            again != password -> R.string.vault_different
            else -> null
        }

    /** Never the password (SPEC §25). */
    override fun toString() = "VaultFormState(working=$working)"
}

/** Makes a vault, adds one that is there, and opens one (SPEC §10.3, §10.7). */
class VaultsModel(
    private val core: CoreInterface,
    private val places: Places,
    private val syncs: Syncs? = null,
    /** The sync that the person opens it for. */
    private val runs: Long? = null,
) : ViewModel() {
    private val mutableState = MutableStateFlow(VaultFormState())
    val state: StateFlow<VaultFormState> = mutableState.asStateFlow()

    fun edit(change: (VaultFormState) -> VaultFormState) =
        mutableState.update { now ->
            val next = change(now)
            if (next == now) now else next.copy(problem = null, storageAway = false)
        }

    /** In a new folder named after the vault, inside the one that was chosen, or in that one itself. */
    fun create(
        location: Long,
        folder: String,
    ) = work {
        val form = state.value
        val name = form.name.trim()
        val storage =
            if (form.inFolderItself) {
                storageAt(location, folder)
            } else {
                storageAt(location, childPath(folder, FolderNames.safe(name)), create = true)
            }
        val made =
            core.createVault(
                VaultCreateRequest(
                    locationId = storage,
                    name = name,
                    password = form.password,
                    cipher = form.cipher,
                    keepPassword = form.keep,
                    unattended = form.keep && form.unattended,
                    lockAfterSecs = form.lockAfterSecs,
                ),
            )
        Worked(made = made)
    }

    /** Looks at what a folder holds before anything is asked (SPEC §10.3). */
    fun look(
        location: Long,
        folder: String,
    ) {
        looking?.cancel()
        mutableState.value = VaultFormState(looking = true)
        looking =
            viewModelScope.launch {
                try {
                    val storage = storageAt(location, folder)
                    val refusal = core.detectVault(storage).problem()
                    val name = lastName(folder).ifEmpty { places.state.value.name(location) }
                    mutableState.value = VaultFormState(name = name, found = refusal == null, problem = refusal)
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    mutableState.value = VaultFormState(found = false, problem = error.vaultProblem())
                }
            }
    }

    private var looking: Job? = null

    /**
     * The location a vault's encrypted files are in. One the core makes for a folder is not listed anywhere, and goes
     * by itself when nothing comes of it.
     */
    private suspend fun storageAt(
        location: Long,
        folder: String,
        create: Boolean = false,
    ): Long = if (folder.isEmpty()) location else core.addSyncFolder(location, folder, createFolder = create).id

    /** Adds the vault a folder holds and opens it. It is not kept unless the password opens it. */
    fun openHere(
        location: Long,
        folder: String,
        name: String,
        onOpen: (Long) -> Unit,
    ) = work {
        val storage = storageAt(location, folder)
        // The listing only suggested it: now it is looked at properly.
        val refusal = core.detectVault(storage).problem()
        if (refusal != null) {
            return@work Worked(problem = refusal)
        }
        val vault = core.addVault(storage, name).vault.id
        try {
            unlocked(vault)?.let { Worked { onOpen(it) } } ?: Worked()
        } catch (error: Exception) {
            letGo { core.removeVault(vault) }
            throw error
        }
    }

    fun unlock(
        vault: Long,
        onOpen: (Long) -> Unit,
    ) = work { unlocked(vault)?.let { Worked { onOpen(it) } } ?: Worked() }

    private suspend fun unlocked(vault: Long): Long? {
        val form = state.value
        syncs?.opens(vault, runs)
        val status =
            try {
                core.unlockVault(vault, form.password.ifEmpty { null }, skipUnreadable = false)
            } catch (error: Exception) {
                syncs?.opens(vault, null)
                throw error
            }
        // Nothing typed: it is the kept one that opened it.
        if (form.keep && form.password.isNotEmpty() && !status.vault.keepPassword) {
            core.updateVault(vault, status.vault.settings(keep = true, unattended = form.unattended), form.password)
        }
        return status.vault.locationId
    }

    /** Undoes a step, also when the screen was left meanwhile. */
    private suspend fun letGo(undo: suspend () -> Unit) = withContext(NonCancellable) { quietly { undo() } }

    /** What came of it. [then] leads on, and only when the form is empty: it may be filled in anew from there. */
    private class Worked(
        val made: VaultStatus? = null,
        val problem: Problem? = null,
        val then: () -> Unit = {},
    )

    private fun work(action: suspend () -> Worked) {
        if (state.value.working) return
        mutableState.update { it.copy(working = true, problem = null, storageAway = false) }
        val kept = state.value.password.isEmpty()
        viewModelScope.launch {
            try {
                val worked = action()
                mutableState.update {
                    // The core has the password; nothing here needs it any more.
                    if (worked.problem == null) {
                        VaultFormState(made = worked.made)
                    } else {
                        it.copy(working = false, problem = worked.problem)
                    }
                }
                worked.then()
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                val wrong = error.isWrongPassword()
                mutableState.update {
                    it.copy(
                        working = false,
                        problem = error.vaultProblem(kept),
                        storageAway = error.isOfStorage(),
                        refused = if (wrong && !kept) it.refused + 1 else it.refused,
                        keptFailed = it.keptFailed || (wrong && kept),
                    )
                }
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
