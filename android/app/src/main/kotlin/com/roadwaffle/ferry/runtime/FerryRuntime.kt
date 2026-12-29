package com.roadwaffle.ferry.runtime

import android.content.Context
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.Core
import uniffi.ferry_ffi.CoreConfig
import uniffi.ferry_ffi.Services
import java.io.File

/** Whether the core is there to be asked. */
sealed interface CoreState {
    data object Starting : CoreState

    data class Ready(
        val ferry: Ferry,
    ) : CoreState

    data class Failed(
        val problem: Problem,
    ) : CoreState
}

/**
 * Starts the core once for the process and keeps it, whether or not there is
 * a window: a worker or a service starts the process with no activity.
 */
class FerryRuntime(
    private val context: Context,
) {
    /** Lives as long as the process: work that no screen and no job may cut short. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val mutableState = MutableStateFlow<CoreState>(CoreState.Starting)
    val state: StateFlow<CoreState> = mutableState.asStateFlow()

    fun start() {
        mutableState.value = CoreState.Starting
        scope.launch {
            mutableState.value =
                try {
                    CoreState.Ready(open())
                } catch (error: Exception) {
                    CoreState.Failed(error.problem())
                }
        }
    }

    /** The running core, or `null` when it could not start: for work that has no screen. */
    suspend fun ready(): Ferry? = (state.first { it !is CoreState.Starting } as? CoreState.Ready)?.ferry

    private suspend fun open(): Ferry {
        val folders = AppFolders.of(context)
        withContext(Dispatchers.IO) { folders.make() }
        val secrets = KeystoreSecretStore(folders.secrets, KeystoreKey())
        val core = Core.start(folders.config(), Services(secrets = secrets, platformStores = emptyList()))
        val ferry = Ferry(context, core, folders, scope)
        ferry.begin()
        return ferry
    }
}

/** The folders the core works in (ARCHITECTURE §10.2): all of them the app's own. */
data class AppFolders(
    val documents: File,
    val support: File,
    val caches: File,
    val temp: File,
    val secrets: File,
) {
    /** Folders of syncs that no other app can see: "Hidden from Other Apps". */
    val hidden: File get() = File(support, "Private")

    fun make() = listOf(documents, support, caches, temp, secrets, hidden).forEach { it.mkdirs() }

    fun config() =
        CoreConfig(
            documentsDir = documents.path,
            supportDir = support.path,
            cachesDir = caches.path,
            tempDir = temp.path,
        )

    companion object {
        fun of(context: Context) =
            AppFolders(
                documents = File(context.filesDir, "documents"),
                support = File(context.filesDir, "support"),
                caches = context.cacheDir,
                temp = File(context.cacheDir, "temp"),
                secrets = File(context.noBackupFilesDir, "secrets"),
            )
    }
}
