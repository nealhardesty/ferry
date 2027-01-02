package com.roadwaffle.ferry.runtime

import android.content.Context
import android.content.Intent
import android.os.Environment
import android.os.storage.StorageManager
import android.os.storage.StorageVolume
import com.sun.jna.Library
import com.sun.jna.Native
import com.sun.jna.Pointer
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.VaultStatus
import java.io.File

/** An SD card or a USB drive that is in now. */
data class Volume(
    /** What its file system calls itself: a card keeps it in any slot, until it is formatted. */
    val id: String,
    /** Android's name for it: "SanDisk SD card". */
    val name: String,
    val root: File,
    val writable: Boolean,
) {
    val isUsb: Boolean get() = VolumePath.isUsb(root.path)
}

/** Android gives the right to read USB drives to an app as it starts, not to one that runs when it gets access. */
fun Context.startAgain() {
    val own = packageManager.getLaunchIntentForPackage(packageName)?.component ?: return
    startActivity(Intent.makeRestartActivityTask(own))
    Runtime.getRuntime().exit(0)
}

/**
 * Where Android puts what can be taken out. The path holds the ID of the file system, so another card is at
 * another path and can never be taken for the first, and a card that comes back is where it was.
 */
object VolumePath {
    private val form = Regex("^/(storage|mnt/media_rw)/([0-9A-Za-z-]+)(?:/|$)")
    private val own = setOf("emulated", "self", "sdcard0")

    /** The ID of the card or drive a path is on; `null` for the phone's own storage. */
    fun idOf(path: String): String? =
        form
            .find(path)
            ?.groupValues
            ?.get(2)
            ?.takeUnless { it in own }

    /** Android shows cards to all apps and USB drives only to file managers, each at a place of its own. */
    fun isUsb(path: String): Boolean = form.find(path)?.groupValues?.get(1) == "mnt/media_rw"
}

/** What Android says of the cards and drives that are in. Reading them by path needs All Files Access. */
class AndroidVolumes(
    private val context: Context,
) {
    private val manager = context.getSystemService(StorageManager::class.java)

    fun now(): List<Volume> = manager.storageVolumes.mapNotNull(::volume)

    private fun volume(volume: StorageVolume): Volume? {
        val writable = volume.state == Environment.MEDIA_MOUNTED
        if (volume.isPrimary || (!writable && volume.state != Environment.MEDIA_MOUNTED_READ_ONLY)) return null
        val root = volume.directory ?: return null
        // One without an ID could not be told from the next one put in, so it is left to Android's own Files app.
        val id = volume.uuid ?: return null
        if (VolumePath.idOf(root.path) != id) return null
        return Volume(id, volume.getDescription(context), root, writable)
    }

    /** Something was put in, taken out or mounted another way. */
    val changes: Flow<Unit> =
        callbackFlow {
            val callback =
                object : StorageManager.StorageVolumeCallback() {
                    override fun onStateChanged(volume: StorageVolume) {
                        trySend(Unit)
                    }
                }
            manager.registerStorageVolumeCallback({ it.run() }, callback)
            awaitClose { manager.unregisterStorageVolumeCallback(callback) }
        }
}

/**
 * Time to close the files of a card that is going. Android's volume daemon (vold, KillProcessesUsingPath) sends
 * SIGINT at once to every app with a file of it open, which ends the app and all else it is doing; five seconds
 * later it sends SIGTERM to those that still have one. Nothing else sends an app SIGINT, so Ferry does not heed it
 * and lets go by itself ([Transfers.away]). Should this fail, all is as it was without it.
 */
internal object CardSignal {
    private const val SIGINT = 2
    private val ignore = Pointer.createConstant(1)

    private interface Signals : Library {
        fun signal(
            number: Int,
            handler: Pointer,
        ): Pointer?
    }

    fun ignore() {
        runCatching { Native.load("c", Signals::class.java).signal(SIGINT, ignore) }
    }
}

/** Which locations are on cards and drives. */
internal class CardPlaces private constructor(
    val ids: Map<Long, String>,
    val away: Set<Long>,
) {
    companion object {
        fun of(
            all: List<LocationRecord>,
            vaults: List<VaultStatus>,
            volumes: List<Volume>,
            volumeOf: (String) -> String?,
        ): CardPlaces {
            val byId = all.associateBy { it.id }

            /** Where its files really are: a vault's in its storage, a folder's in the place it is in. */
            fun top(location: LocationRecord): LocationRecord =
                generateSequence(location) { now ->
                    if (now.kind == LocationKind.VAULT && !now.hidden) {
                        byId[vaults.firstOrNull { it.vault.locationId == now.id }?.vault?.storageLocationId]
                    } else {
                        byId[now.parentLocationId]
                    }
                }.take(all.size + 1).last()
            val ids = mutableMapOf<Long, String>()
            val away = mutableSetOf<Long>()
            for (location in all) {
                val top = top(location)
                if (top.kind != LocationKind.DEVICE) continue
                ids[location.id] = volumeOf(top.path) ?: continue
                val isIn = volumes.any { top.path == it.root.path || top.path.startsWith("${it.root.path}/") }
                if (!isIn) away += location.id
            }
            return CardPlaces(ids, away)
        }
    }
}
