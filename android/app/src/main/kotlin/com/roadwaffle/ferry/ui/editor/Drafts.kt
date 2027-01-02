package com.roadwaffle.ferry.ui.editor

import com.roadwaffle.ferry.runtime.PlacesState
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest

/** What was typed and is not saved yet. */
@Serializable
internal data class Draft(
    val locationId: Long,
    val path: String,
    val text: String,
    val keptMs: Long,
    /** The file the typing began from; `null` for one that is not there any more. */
    val seen: Seen?,
    val format: TextFormat = TextFormat(),
    /** It was cut off, by a vault that locked: it comes back without a question. */
    val returns: Boolean = false,
)

/**
 * Unsaved text, kept so that nothing typed is ever lost. What belongs to a vault stays in memory and is never
 * written anywhere (SPEC §10.5); everything else is a file in Ferry's own storage, outside every backup.
 */
internal class Drafts(
    private val folder: File,
    private val places: StateFlow<PlacesState>,
    private val disk: CoroutineDispatcher = Dispatchers.IO,
) {
    private val writing = Mutex()
    private val inMemory = HashMap<Pair<Long, String>, Draft>()

    private val mutableSecret = MutableStateFlow<Set<Long>>(emptySet())

    /** The vaults, by the location that is their inside, with text that is kept until Ferry is closed. */
    val secret: StateFlow<Set<Long>> = mutableSecret.asStateFlow()

    /** Whether the text of a file may be written down. What is not known is treated as a secret. */
    fun mayWrite(locationId: Long): Boolean = places.value.mayRemember(locationId)

    suspend fun keep(draft: Draft) =
        writing.withLock {
            if (!mayWrite(draft.locationId)) {
                inMemory[draft.locationId to draft.path] = draft
                told()
                return@withLock
            }
            withContext(disk) { write(draft) }
        }

    suspend fun find(
        locationId: Long,
        path: String,
    ): Draft? =
        writing.withLock {
            inMemory[locationId to path] ?: withContext(disk) { read(file(locationId, path)) }
                // Two names could share a file only by the rarest accident, which must not open another's text.
                ?.takeIf { it.locationId == locationId && it.path == path }
        }

    suspend fun forget(
        locationId: Long,
        path: String,
    ) = writing.withLock {
        inMemory.remove(locationId to path)
        told()
        withContext(disk) { file(locationId, path).delete() }
        Unit
    }

    /** What was typed last before Ferry was ended, in a place that is still there. */
    suspend fun newest(): Draft? =
        writing.withLock {
            val now = places.value
            // Until the places are known, a draft must not be taken for one of a place that was removed.
            if (!now.loaded) return@withLock null
            withContext(disk) {
                val (here, gone) = all().partition { (_, draft) -> now.location(draft.locationId) != null }
                if (now.all.isNotEmpty()) gone.forEach { (file, _) -> file.delete() }
                here.map { it.second }.maxByOrNull { it.keptMs }
            }
        }

    /** Text of a vault that Ferry no longer has goes with it. */
    suspend fun follow(states: Flow<PlacesState>) =
        states.collect { now ->
            if (!now.loaded || now.all.isEmpty()) return@collect
            writing.withLock {
                inMemory.keys.retainAll { (location, _) -> now.location(location) != null }
                told()
            }
        }

    private fun told() {
        mutableSecret.value = inMemory.keys.mapTo(mutableSetOf()) { it.first }
    }

    private fun all(): List<Pair<File, Draft>> =
        folder.listFiles().orEmpty().filter { it.name.endsWith(ENDING) }.mapNotNull { file ->
            read(file)?.let { file to it }
        }

    private fun read(file: File): Draft? =
        try {
            if (file.exists()) json.decodeFromString<Draft>(file.readText()) else null
        } catch (_: IOException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }

    /** Whole, or not at all: a phone that goes dark meanwhile keeps the draft before. */
    private fun write(draft: Draft) {
        folder.mkdirs()
        val to = file(draft.locationId, draft.path)
        val part = File(folder, to.name + ".part")
        try {
            part.outputStream().use { out ->
                out.write(json.encodeToString(Draft.serializer(), draft).toByteArray())
                out.fd.sync()
            }
            Files.move(part.toPath(), to.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } finally {
            part.delete()
        }
    }

    private fun file(
        locationId: Long,
        path: String,
    ): File {
        val digest = MessageDigest.getInstance("SHA-256").digest("$locationId:$path".toByteArray())
        return File(folder, digest.joinToString("") { "%02x".format(it) } + ENDING)
    }

    private companion object {
        const val ENDING = ".json"
        val json = Json { ignoreUnknownKeys = true }
    }
}
