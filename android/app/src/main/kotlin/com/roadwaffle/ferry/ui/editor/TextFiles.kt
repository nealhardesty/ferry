package com.roadwaffle.ferry.ui.editor

import com.roadwaffle.ferry.runtime.quietly
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.FileEntry
import uniffi.ferry_ffi.FileVersion
import uniffi.ferry_ffi.SaveMode
import uniffi.ferry_ffi.SaveResult
import java.io.File
import java.io.RandomAccessFile

/** What a file was when it was read: a save is checked against it. */
@Serializable
internal data class Seen(
    val size: Long? = null,
    val modifiedMs: Long? = null,
    val version: String? = null,
) {
    val core: FileVersion get() = FileVersion(size?.toULong(), modifiedMs, version)

    /** The store's own tag says more than a size and a time, where there is one. */
    fun matches(other: Seen): Boolean =
        if (version != null && other.version != null) {
            version == other.version
        } else {
            size == other.size && modifiedMs == other.modifiedMs
        }

    companion object {
        fun of(version: FileVersion) = Seen(version.size?.toLong(), version.modifiedMs, version.version)

        fun of(entry: FileEntry) = Seen(entry.size?.toLong(), entry.modifiedMs, entry.version)
    }
}

internal sealed interface ReadText {
    val seen: Seen

    class Whole(
        val bytes: ByteArray,
        override val seen: Seen,
    ) : ReadText

    /** Too large to edit: only its size, since its pages are read one by one. */
    class Paged(
        val size: Long,
        override val seen: Seen,
    ) : ReadText
}

/** Where a text comes from, and where it is written back to. */
internal interface TextStore {
    /** Whether it may be changed at all. */
    suspend fun mayWrite(
        locationId: Long,
        path: String,
    ): Boolean

    suspend fun read(
        locationId: Long,
        path: String,
    ): ReadText

    /** The bytes of [TextPages.range]. */
    suspend fun page(
        locationId: Long,
        path: String,
        page: Int,
        size: Long,
    ): ByteArray

    suspend fun save(
        locationId: Long,
        path: String,
        bytes: ByteArray,
        seen: Seen?,
        mode: SaveMode,
    ): SaveResult

    /** What the file is now, or `null` when it is not there or its place does not answer. */
    suspend fun look(
        locationId: Long,
        path: String,
    ): Seen?
}

/** A text in a zip: it is read from the copy that was taken out of it, and never written. */
internal class TextInArchive(
    private val fetch: suspend () -> File,
) : TextStore {
    override suspend fun mayWrite(
        locationId: Long,
        path: String,
    ) = false

    override suspend fun read(
        locationId: Long,
        path: String,
    ): ReadText {
        val file = fetch()
        return withContext(Dispatchers.IO) {
            val size = file.length()
            if (size >
                TextFiles.EDIT_LIMIT
            ) {
                ReadText.Paged(size, Seen(size))
            } else {
                ReadText.Whole(file.readBytes(), Seen(size))
            }
        }
    }

    override suspend fun page(
        locationId: Long,
        path: String,
        page: Int,
        size: Long,
    ): ByteArray {
        val file = fetch()
        val range = TextPages.range(page, size)
        return withContext(Dispatchers.IO) {
            RandomAccessFile(file, "r").use {
                it.seek(range.first)
                ByteArray((range.last - range.first + 1).toInt()).also(it::readFully)
            }
        }
    }

    override suspend fun save(
        locationId: Long,
        path: String,
        bytes: ByteArray,
        seen: Seen?,
        mode: SaveMode,
    ): SaveResult = error("A file in a zip is never written")

    override suspend fun look(
        locationId: Long,
        path: String,
    ): Seen? = null
}

/**
 * Text files in and out of memory. Nothing passes through a file on this device, so the text of a file in a vault
 * is nowhere but in the vault (SPEC §10.5), and a save is the core's own: whole, or not at all.
 */
internal class TextFiles(
    private val core: CoreInterface,
) : TextStore {
    override suspend fun mayWrite(
        locationId: Long,
        path: String,
    ) = core.isWritable(locationId) && !core.stat(locationId, path).readOnly

    override suspend fun look(
        locationId: Long,
        path: String,
    ): Seen? {
        var seen: Seen? = null
        quietly { seen = Seen.of(core.stat(locationId, path)) }
        return seen
    }

    override suspend fun read(
        locationId: Long,
        path: String,
    ): ReadText {
        repeat(TRIES) { attempt ->
            val before = core.stat(locationId, path)
            val seen = Seen.of(before)
            val size = before.size?.toLong() ?: 0
            if (size > EDIT_LIMIT) return ReadText.Paged(size, seen)
            if (size <= PIECE) {
                val small = core.readSmall(locationId, path)
                return ReadText.Whole(small.bytes, Seen.of(small.version))
            }
            val whole = ByteArray(size.toInt())
            var at = 0
            while (at < whole.size) {
                val piece = core.readRange(locationId, path, at.toULong(), minOf(PIECE, size - at).toULong())
                if (piece.isEmpty()) break
                piece.copyInto(whole, at)
                at += piece.size
            }
            // In pieces, a file that is written meanwhile would be half the old one and half the new.
            val isWhole = at == whole.size && Seen.of(core.stat(locationId, path)) == seen
            if (isWhole || attempt == TRIES - 1) return ReadText.Whole(whole.copyOf(at), seen)
        }
        error("unreachable")
    }

    override suspend fun page(
        locationId: Long,
        path: String,
        page: Int,
        size: Long,
    ): ByteArray {
        val range = TextPages.range(page, size)
        return core.readRange(locationId, path, range.first.toULong(), (range.last - range.first + 1).toULong())
    }

    override suspend fun save(
        locationId: Long,
        path: String,
        bytes: ByteArray,
        seen: Seen?,
        mode: SaveMode,
    ): SaveResult {
        val save = core.beginSave(locationId, path, seen?.core, mode, bytes.size.toULong())
        try {
            if (!save.changed()) {
                for (from in bytes.indices step PIECE.toInt()) {
                    save.write(bytes.copyOfRange(from, minOf(bytes.size, from + PIECE.toInt())))
                }
            }
            return save.commit()
        } finally {
            // After a commit it does nothing; before one it leaves the file at the source as it was.
            save.abort()
        }
    }

    companion object {
        const val EDIT_LIMIT = 5L * 1024 * 1024
        private const val PIECE = 1024L * 1024
        private const val TRIES = 3
    }
}
