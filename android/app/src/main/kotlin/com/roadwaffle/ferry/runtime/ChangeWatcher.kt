package com.roadwaffle.ferry.runtime

import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncTrigger

/** What Android's index of the shared storage says of one folder: how many files, and the last change among them. */
data class FolderTrace(
    val files: Int,
    val generation: Long,
) {
    override fun toString() = "$files/$generation"
}

/**
 * Notices what other apps changed in a sync's folder on this phone (SPEC §5.7,
 * "On change"). Android keeps an index of the shared storage and can start
 * Ferry when it changes; the index then says, without reading a folder,
 * whether one of Ferry's was meant.
 */
class ChangeWatcher(
    private val context: Context,
    private val core: CoreInterface,
    private val scope: CoroutineScope,
    private val storage: DeviceStorage,
) {
    private val seen = context.getSharedPreferences("changes", Context.MODE_PRIVATE)
    private val signals = Channel<Unit>(Channel.CONFLATED)
    private val looking = Mutex()

    @OptIn(FlowPreview::class)
    fun begin() {
        context.contentResolver.registerContentObserver(
            files,
            true,
            object : ContentObserver(Handler(Looper.getMainLooper())) {
                override fun onChange(
                    selfChange: Boolean,
                    uri: Uri?,
                ) {
                    signals.trySend(Unit)
                }
            },
        )
        scope.launch { signals.receiveAsFlow().debounce(QUIET_MS).collect { quietly { look() } } }
    }

    fun isWatching(syncs: Collection<SyncOverview>): Boolean = storage.isAllowed() && syncs.isNotEmpty()

    /**
     * Tells the core of every folder that changed since the last look. Returns how long the core
     * waits before it runs what that is owed, or `null` when nothing changed.
     */
    suspend fun look(): Long? =
        looking.withLock {
            if (!storage.isAllowed()) return null
            val places = core.locations().associateBy { it.id }
            var wait: Long? = null
            val looked = mutableMapOf<Long, Boolean>()
            for (sync in core.syncs().filter { it.sync.settings.enabled }) {
                val delay =
                    sync.sync.settings.triggers
                        .filterIsInstance<SyncTrigger.OnChange>()
                        .firstOrNull()
                        ?.delaySecs ?: continue
                for (side in listOf(sync.sync.settings.hubLocationId) + sync.targets.map { it.locationId }) {
                    val changed = looked.getOrPut(side) { places[side]?.let(::hasChanged) ?: false }
                    if (changed) wait = maxOf(wait ?: 0L, delay.toLong() * SECOND_MS + SECOND_MS)
                }
            }
            looked.filterValues { it }.keys.forEach(core::noteChanged)
            wait
        }

    private fun hasChanged(place: LocationRecord): Boolean {
        val path = place.path.trimEnd('/')
        if (place.kind != LocationKind.DEVICE || !path.startsWith(storage.root.path + "/")) return false
        val now = trace(path) ?: return false
        val before = seen.getString(path, null)
        if (before == now.toString()) return false
        seen.edit { putString(path, now.toString()) }
        // The first look has nothing to compare with; a new sync runs by itself anyway.
        return before != null
    }

    private fun trace(path: String): FolderTrace? {
        val escaped = path.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
        return context.contentResolver
            .query(
                files,
                arrayOf(MediaStore.MediaColumns.GENERATION_MODIFIED),
                "${MediaStore.MediaColumns.DATA} LIKE ? ESCAPE '\\'",
                arrayOf("$escaped/%"),
                "${MediaStore.MediaColumns.GENERATION_MODIFIED} DESC",
            )?.use { rows -> FolderTrace(rows.count, if (rows.moveToFirst()) rows.getLong(0) else 0L) }
    }

    private companion object {
        val files: Uri = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
        const val QUIET_MS = 2_000L
        const val SECOND_MS = 1_000L
    }
}
