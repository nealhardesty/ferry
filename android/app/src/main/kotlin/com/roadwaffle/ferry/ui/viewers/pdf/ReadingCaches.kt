package com.roadwaffle.ferry.ui.viewers.pdf

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.runtime.quietly
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemPlace
import java.io.File
import java.security.MessageDigest

/**
 * What the app itself keeps of documents, in its cache: for Continue Reading the page each was left at. Nothing here
 * outlives what the core says of the document, so nothing is there of a vault, of a location left out of Recents, or
 * while Recents is off (SPEC §22.10).
 */
internal class ReadingCaches(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
    caches: File,
) {
    private val pictures = File(caches, "reading")
    private val mutableNews = MutableStateFlow(0)

    /** Grows when a document was left, and again when its picture has been made: Recents looks anew. */
    val news: StateFlow<Int> = mutableNews.asStateFlow()

    fun tell() = mutableNews.update { it + 1 }

    /** Clears away now, and after everything that can have moved or deleted a document: at most a few times a second. */
    fun begin() {
        scope.launch {
            sweep()
            events.filter(::isAsked).conflate().collect {
                delay(A_MOMENT_MS)
                sweep()
            }
        }
    }

    private fun isAsked(event: Event) =
        when (event) {
            is Event.FolderChanged, is Event.DefinitionsChanged, is Event.Missed -> true
            is Event.SettingChanged -> event.key.startsWith("recents.") || event.key == Keys.CONTINUE_READING
            else -> false
        }

    /** Of what is listed in Continue Reading the picture stays; every other one goes. */
    suspend fun sweep() =
        withContext(Dispatchers.IO) {
            // Looked at first: a picture written from here on may be of a document the answer does not have yet.
            val there = pictures.listFiles().orEmpty()
            if (there.isEmpty()) return@withContext
            // Without an answer nothing is known to be gone.
            quietly {
                val kept = core.readingUnderWay(LISTED).map { name(ItemPlace(it.locationId, it.path)) }.toSet()
                there.filter { it.nameWithoutExtension !in kept }.forEach(File::delete)
            }
        }

    suspend fun keep(
        picture: Bitmap,
        of: ItemPlace,
    ) = withContext(Dispatchers.IO) {
        quietly {
            if (core.readingUnderWay(LISTED).none { it.locationId == of.locationId && it.path == of.path }) {
                return@withContext
            }
            pictures.mkdirs()
            // Whole or not at all: it may be looked at, or Ferry be ended, meanwhile.
            val made = File.createTempFile("new", null, pictures)
            made.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, QUALITY, it) }
            if (!made.renameTo(file(of))) made.delete()
        }
    }

    suspend fun picture(of: ItemPlace): Bitmap? =
        withContext(Dispatchers.IO) { BitmapFactory.decodeFile(file(of).path) }

    internal fun file(of: ItemPlace) = File(pictures, "${name(of)}.jpg")

    companion object {
        /** How many documents Continue Reading shows. */
        const val LISTED = 6u

        /** The longer side of a picture, in dots: as large as it is shown on the sharpest screen. */
        const val SIDE = 288
        private const val QUALITY = 80
        private const val A_MOMENT_MS = 300L

        /** A name that says nothing of the file. */
        fun name(of: ItemPlace): String =
            MessageDigest
                .getInstance("SHA-256")
                .digest("${of.locationId}/${of.path}".toByteArray())
                .joinToString("") { "%02x".format(it) }
    }
}
