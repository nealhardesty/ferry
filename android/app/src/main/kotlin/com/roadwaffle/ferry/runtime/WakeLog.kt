package com.roadwaffle.ferry.runtime

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import uniffi.ferry_ffi.DeviceEnvironment
import uniffi.ferry_ffi.DueReport
import java.io.File

/** What started Ferry in the background (SPEC §20.3). */
@Serializable
enum class WakeSource {
    /** Every quarter of an hour, as near to it as Android comes. */
    REGULAR,

    /** The time the next sync is due. */
    NEXT,
    NETWORK,
    WIFI,
    POWER,
    CHANGED,

    /** After a restart, an update or a new clock, or to finish what was begun on screen. */
    ASKED,

    /** Sync Now on a notification. */
    NOTICE,

    /** Tasker and its like (SPEC §21.3). */
    APP,

    /** The button in Settings. */
    TEST,
    ;

    companion object {
        /** By the name of the piece of work that Android runs. */
        fun of(work: String): WakeSource =
            when (work) {
                Background.NEXT -> {
                    NEXT
                }

                Background.NETWORK -> {
                    NETWORK
                }

                Background.WIFI -> {
                    WIFI
                }

                Background.POWER -> {
                    POWER
                }

                Background.CHANGED -> {
                    CHANGED
                }

                Background.ASKED -> {
                    ASKED
                }

                Background.TEST -> {
                    TEST
                }

                else -> {
                    when {
                        work.startsWith(Background.ASKED) -> NOTICE
                        work.startsWith(Background.AUTOMATION) -> APP
                        else -> REGULAR
                    }
                }
            }
    }
}

/**
 * One time Ferry worked in the background, as Background Activity shows it. It names syncs as the person named
 * them, which the log never does (SPEC §14.6): it stays on this device unless its reader shares it. It holds no
 * path, address or file name.
 */
@Serializable
data class WakeEntry(
    val id: Long,
    val source: WakeSource,
    val startedMs: Long,
    /** `null` while it goes on, and for ever when the process ended in the middle. */
    val endedMs: Long? = null,
    val device: Device? = null,
    val ran: List<Ran> = emptyList(),
    val waiting: List<Waiting> = emptyList(),
    /** A run was stopped, or not begun, because the time was up. */
    val cutOff: Boolean = false,
    /** The notification of a run kept Ferry going: without it Android gives about ten minutes. */
    val held: Boolean = false,
    /** Why Android stopped the work: WorkManager's number. */
    val stop: Int? = null,
    /** Why the process ended in the middle: the number of Android's `ApplicationExitInfo`. */
    val exit: Int? = null,
    val nextMs: Long? = null,
    /** The code of what stopped it as a whole. */
    val failure: String? = null,
) {
    @Serializable
    data class Device(
        val network: String,
        /** Whether the name of the Wi-Fi network could be read. Never the name. */
        val wifiNamed: Boolean,
        val onPower: Boolean,
        val saver: Boolean,
    ) {
        companion object {
            fun of(now: DeviceEnvironment) =
                Device(now.network.name.lowercase(), now.wifiName != null, now.onPower, now.lowPowerMode)
        }
    }

    @Serializable
    data class Ran(
        val syncId: Long,
        val name: String,
        /** `null` when it never ended. */
        val result: String? = null,
        val detail: String? = null,
        val errorCode: String? = null,
        val cutOff: Boolean = false,
        val files: Long = 0,
        val bytes: Long = 0,
        val conflicts: Long = 0,
    )

    @Serializable
    data class Waiting(
        val syncId: Long,
        val name: String,
        val reason: String,
        val retryMs: Long? = null,
    )

    val tookMs: Long? get() = endedMs?.let { (it - startedMs).coerceAtLeast(0) }

    /** Nothing was owed and nothing waited. */
    val wasIdle: Boolean get() = ran.isEmpty() && waiting.isEmpty() && failure == null && stop == null && exit == null

    fun with(
        report: DueReport,
        names: Map<Long, String>,
    ) = copy(
        ran =
            report.ran.map {
                Ran(
                    it.syncId,
                    names[it.syncId].orEmpty(),
                    it.result?.name?.lowercase(),
                    it.detail,
                    it.errorCode,
                    it.cutOff,
                    (it.counts.filesToTarget + it.counts.filesToHub).toLong(),
                    (it.counts.bytesToTarget + it.counts.bytesToHub).toLong(),
                    it.counts.conflicts.toLong(),
                )
            },
        waiting = report.waiting.map { Waiting(it.syncId, names[it.syncId].orEmpty(), it.reason, it.retryAtMs) },
        cutOff = report.cutOff,
        nextMs = report.nextWakeMs,
    )

    /** For the core's own log: numbers and codes, never a name. */
    fun note(): String =
        listOfNotNull(
            "wake ${source.name.lowercase()}",
            "${ran.size} ran",
            "${waiting.size} waited",
            tookMs?.let { "$it ms" },
            "held".takeIf { held },
            "cut off".takeIf { cutOff },
            stop?.let { "stopped by Android, reason $it" },
            exit?.let { "the process ended, reason $it" },
            failure?.let { "failed $it" },
        ).joinToString(", ")
}

/** When the process ended, and why, as Android keeps it. */
data class ProcessExit(
    val atMs: Long,
    val reason: Int,
)

/**
 * The times Ferry worked in the background, newest last. Each change is one line added to a file, so that what
 * was begun is on disk before Android can end the process; the last line about a wake is the one that counts.
 */
class WakeLog(
    private val file: File,
) {
    private var kept: LinkedHashMap<Long, WakeEntry>? = null
    private var lines = 0

    /** Oldest first. */
    @Synchronized fun entries(): List<WakeEntry> = read().values.toList()

    @Synchronized
    fun begin(
        source: WakeSource,
        device: WakeEntry.Device?,
        now: Long = System.currentTimeMillis(),
    ): WakeEntry {
        val last = read().keys.maxOrNull() ?: 0
        return WakeEntry(maxOf(now, last + 1), source, now, device = device).also(::put)
    }

    /** Changes an entry, if it is still there: the person may have cleared the list meanwhile. */
    @Synchronized
    fun change(
        id: Long,
        how: (WakeEntry) -> WakeEntry,
    ): WakeEntry? = read()[id]?.let(how)?.also(::put)

    /** Android stopped the work of this kind that is under way. */
    @Synchronized
    fun stopped(
        source: WakeSource,
        reason: Int,
    ) {
        read().values.lastOrNull { it.source == source && it.endedMs == null }?.let { put(it.copy(stop = reason)) }
    }

    /** At a start: what was under way ended with the process before, and Android knows why. */
    @Synchronized
    fun settle(exits: List<ProcessExit>) {
        val open = read().values.filter { it.endedMs == null && it.exit == null }
        for (entry in open) {
            val exit = exits.filter { it.atMs >= entry.startedMs }.minByOrNull { it.atMs }
            put(entry.copy(exit = exit?.reason ?: UNKNOWN))
        }
    }

    @Synchronized
    fun clear() {
        kept = LinkedHashMap()
        lines = 0
        file.delete()
    }

    private fun put(entry: WakeEntry) {
        val all = read()
        all[entry.id] = entry
        while (all.size > LIMIT) all.remove(all.keys.first())
        // A full disk loses the line, never the sync.
        quietly {
            file.parentFile?.mkdirs()
            if (lines >= LIMIT * 2) {
                val beside = File(file.path + ".new")
                beside.writeText(all.values.joinToString("") { line(it) })
                beside.renameTo(file)
                lines = all.size
            } else {
                file.appendText(line(entry))
                lines += 1
            }
        }
    }

    private fun line(entry: WakeEntry) = json.encodeToString(entry) + "\n"

    private fun read(): LinkedHashMap<Long, WakeEntry> {
        kept?.let { return it }
        val all = LinkedHashMap<Long, WakeEntry>()
        quietly {
            if (file.isFile) {
                file.forEachLine { text ->
                    lines += 1
                    // The last line can be cut short, and another version may have written another shape.
                    runCatching { json.decodeFromString<WakeEntry>(text) }.getOrNull()?.let { all[it.id] = it }
                }
            }
        }
        while (all.size > LIMIT) all.remove(all.keys.first())
        return all.also { kept = it }
    }

    companion object {
        /** More than a week of looking every quarter of an hour. */
        const val LIMIT = 800

        /** Android's own number for "no reason known". */
        const val UNKNOWN = 0
        private val json = Json { ignoreUnknownKeys = true }
    }
}
