package com.roadwaffle.ferry.runtime

import android.content.ContentResolver
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.RepoAutoSync
import uniffi.ferry_ffi.SyncTrigger
import java.io.File

/**
 * The names, sizes and times of everything in a folder, as one short text that differs when any of them does.
 * `null` when there are more than [most] files, or the folder is not there.
 */
fun folderTrace(
    folder: File,
    most: Int,
    /** Folders by this name do not count, whatever is in them. */
    without: Set<String> = setOf(TRASH),
): String? {
    if (!folder.isDirectory) return null
    var files = 0
    var sum = 0L
    for (file in folder.walkTopDown().onEnter { it.name !in without }) {
        if (file.isDirectory) continue
        files += 1
        if (files > most) return null
        val one = 31L * (31L * file.path.hashCode() + file.length()) + file.lastModified()
        // Folders are listed in any order, so the order must not count.
        sum += one * -0x61c8864680b583ebL xor (one ushr 29)
    }
    return "$files/$sum"
}

/** What Ferry itself puts in its trash is no reason to sync. */
private const val TRASH = ".sync-trash"

/** Nor is what git writes for itself a change of a repository's files. */
private const val GIT = ".git"

/** One folder that is synced when something in it changes. */
private data class Watched(
    val locationId: Long,
    val delaySecs: UInt,
    val isRepository: Boolean,
)

/**
 * Notices what other apps changed in a sync's folder on this phone (SPEC §5.7,
 * "On change"). Android keeps an index of the shared storage and can start
 * Ferry when it changes. Whether one of Ferry's folders was meant is read in
 * the folder: the index hides what another app wrote by its path until Android
 * has scanned it, and an edit made that way may never be in it.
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

    /** What the core was told of, until its wait is over; only then is it written down as seen. */
    private val told = mutableMapOf<String, String>()

    /** When the core may run what it was told of, on the clock that goes on while the phone sleeps. */
    @Volatile private var ready = 0L

    @OptIn(FlowPreview::class)
    fun begin(askForWake: () -> Unit) {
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
        scope.launch {
            signals.receiveAsFlow().debounce(QUIET_MS).collect {
                // Android freezes a process nobody looks at, and the core's wait with it: a wake holds it.
                quietly {
                    if (Visibility.isVisible) {
                        look()
                    } else if (hasMissed()) {
                        askForWake()
                    }
                }
            }
        }
        scope.launch { quietly { if (hasMissed()) askForWake() } }
    }

    fun canWatch(): Boolean = storage.isAllowed()

    private suspend fun watched(): List<Watched> {
        val syncs =
            core.syncs().filter { it.sync.settings.enabled }.flatMap { sync ->
                val delay =
                    sync.sync.settings.triggers
                        .filterIsInstance<SyncTrigger.OnChange>()
                        .firstOrNull()
                        ?.delaySecs
                val sides = listOf(sync.sync.settings.hubLocationId) + sync.targets.map { it.locationId }
                if (delay == null) emptyList() else sides.map { Watched(it, delay, isRepository = false) }
            }
        val repositories =
            core.repos().mapNotNull { repository ->
                (repository.autoSync as? RepoAutoSync.OnChange)?.let {
                    Watched(repository.locationId, it.delaySecs, isRepository = true)
                }
            }
        return syncs + repositories
    }

    /**
     * Tells the core of every folder that changed since the last look. Returns how long the core
     * waits before it runs what that is owed, or `null` when nothing changed.
     */
    suspend fun look(): Long? =
        looking.withLock {
            if (!storage.isAllowed()) return null
            val places = core.locations().associateBy { it.id }
            var wait: Long? = null
            val looked = mutableMapOf<Pair<Long, Boolean>, Boolean>()
            for (one in watched()) {
                val key = one.locationId to one.isRepository
                val changed =
                    looked.getOrPut(key) { places[one.locationId]?.let { hasChanged(it, one.isRepository) } ?: false }
                if (changed) wait = maxOf(wait ?: 0L, one.delaySecs.toLong() * SECOND_MS + SECOND_MS)
            }
            looked
                .filterValues { it }
                .keys
                .map { it.first }
                .distinct()
                .forEach(core::noteChanged)
            wait?.let { ready = maxOf(ready, SystemClock.elapsedRealtime() + it) }
            if (wait != null) settle(wait)
            wait
        }

    /**
     * Writes down how each sync's folder is that was never looked at, as soon as it is to be watched. Otherwise
     * the first change with Ferry closed would be the first look, with nothing to tell that it is one.
     */
    suspend fun startWatching() =
        looking.withLock {
            if (!storage.isAllowed()) return@withLock
            val places = core.locations().associateBy { it.id }
            watched().filterNot { it.isRepository }.distinctBy { it.locationId }.forEach { one ->
                val place = places[one.locationId] ?: return@forEach
                if (seen.contains(place.path.trimEnd('/'))) return@forEach
                hasChanged(place, isRepository = false)
            }
        }

    /** Looks, and returns how long to wait for the core to begin what it was told of: now, or shortly before. */
    suspend fun lookAndWait(): Long? {
        look()
        return (ready - SystemClock.elapsedRealtime()).takeIf { it > 0 }
    }

    /** Whether the core still waits to run something: true too when Ferry leaves the screen in that time. */
    val isOwed: Boolean get() = ready > SystemClock.elapsedRealtime()

    /** If the process ends before the wait does, the next one finds the change again. */
    private fun settle(wait: Long) {
        val until = told.toMap()
        scope.launch {
            delay(wait)
            seen.edit { until.forEach(::putString) }
        }
    }

    /**
     * Whether a folder that is synced when it changes did so since the last look; that look stays the last.
     * WorkManager forgets what it was started for when it believes Ferry was stopped by force, and nothing
     * watches while Ferry really is.
     */
    suspend fun hasMissed(): Boolean =
        looking.withLock {
            if (!storage.isAllowed()) return false
            val places = core.locations().associateBy { it.id }
            watched().any { one ->
                places[one.locationId]?.let { hasChanged(it, one.isRepository, remember = false) } ?: false
            }
        }

    private suspend fun hasChanged(
        place: LocationRecord,
        isRepository: Boolean,
        remember: Boolean = true,
    ): Boolean {
        val path = place.path.trimEnd('/')
        if (place.kind != LocationKind.DEVICE || !path.startsWith(storage.root.path + "/")) return false
        val now = withContext(Dispatchers.IO) { trace(path, isRepository) } ?: return false
        val key = if (isRepository) "$GIT:$path" else path
        val before = told[key] ?: seen.getString(key, null)
        if (before == now) return false
        if (remember) {
            told[key] = now
            if (before == null && !isRepository) seen.edit { putString(key, now) }
        }
        // The first look has nothing to compare with. For a sync [startWatching] was that look. A repository may
        // have had changes before it was set to sync by itself, and the core runs it only if there are any.
        return before != null || isRepository
    }

    private fun trace(
        path: String,
        isRepository: Boolean,
    ): String? {
        val without = if (isRepository) setOf(TRASH, GIT) else setOf(TRASH)
        return folderTrace(File(path), MOST_FILES, without) ?: indexTrace(path)
    }

    /** For a folder too large to read at every change: how many files the index has, and the last change among them. */
    private fun indexTrace(path: String): String? {
        val escaped = path.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
        val which =
            Bundle().apply {
                putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.MediaColumns.DATA} LIKE ? ESCAPE '\\'")
                putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf("$escaped/%"))
                putString(
                    ContentResolver.QUERY_ARG_SQL_SORT_ORDER,
                    "${MediaStore.MediaColumns.GENERATION_MODIFIED} DESC",
                )
                putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_INCLUDE)
            }
        return context.contentResolver
            .query(files, arrayOf(MediaStore.MediaColumns.GENERATION_MODIFIED), which, null)
            ?.use { rows -> "index ${rows.count}/${if (rows.moveToFirst()) rows.getLong(0) else 0L}" }
    }

    private companion object {
        val files: Uri = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
        const val QUIET_MS = 2_000L
        const val MOST_FILES = 20_000
        const val SECOND_MS = 1_000L
    }
}
