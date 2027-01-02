package com.roadwaffle.ferry.runtime

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.core.content.IntentCompat
import com.roadwaffle.ferry.words.FileNames
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.net.URI
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** One thing another app shares. */
sealed interface Shared {
    data class Stream(
        val uri: Uri,
    ) : Shared

    /** Words or a link, which Ferry keeps as a small file. */
    data class Words(
        val name: String,
        val text: String,
    ) : Shared {
        companion object {
            private val LINK = Regex("https?://\\S+", RegexOption.IGNORE_CASE)

            /**
             * A link alone becomes a `.webloc`, which a Mac and an iPhone open, and anything else a `.txt`, as on an
             * iPhone. [title] is what the other app calls it, if it says.
             */
            fun of(
                text: String,
                title: String?,
                at: LocalDateTime,
            ): Words? {
                if (text.isBlank()) return null
                val link = text.trim().takeIf(LINK::matches)
                val stamp = at.format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm", Locale.ROOT))
                val given = title?.let(::named)
                return if (link == null) {
                    Words("${given ?: "Shared text $stamp"}.txt", text)
                } else {
                    Words(
                        "${given ?: runCatching { URI(link).host }.getOrNull() ?: "Link $stamp"}.webloc",
                        webloc(link),
                    )
                }
            }

            /** A title as a file's name: no slashes, one line, and not endless. */
            private fun named(title: String): String? =
                title
                    .replace(Regex("\\s*[\\x00-\\x1f/\\\\:*?\"<>|]+\\s*"), " ")
                    .trim(' ', '.')
                    .take(NAME_LENGTH)
                    .trim()
                    .ifEmpty { null }

            private const val NAME_LENGTH = 80

            private fun webloc(link: String): String {
                val safe = link.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
                return """
                    |<?xml version="1.0" encoding="UTF-8"?>
                    |<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
                    |<plist version="1.0">
                    |<dict>
                    |	<key>URL</key>
                    |	<string>$safe</string>
                    |</dict>
                    |</plist>
                    |
                    """.trimMargin()
            }
        }
    }
}

/** What another app shared at one time, in a folder of Ferry's own until the person says where it goes. */
data class Parcel(
    val folder: File,
    val files: List<File>,
)

/**
 * What came from other apps. It is copied here at once, for the leave to read it ends with the other app's screen,
 * and waits for a place however often Ferry is closed: nothing that was shared is lost unasked.
 */
object Inbox {
    /** What waits for a place, the oldest first. */
    val pending = MutableStateFlow<List<Parcel>>(emptyList())

    /** How many things are being copied here. */
    val coming = MutableStateFlow(0)

    /** Why something could not be read. */
    val problem = MutableStateFlow<Problem?>(null)

    /** Somebody said Later: nothing is asked until Ferry comes to the front again. */
    val putOff = MutableStateFlow(false)

    fun folder(context: Context) = File(context.noBackupFilesDir, "inbox")

    /** Marks a folder that waits for a place from one that a job is bringing in. */
    private const val WAITING = "wait-"

    fun isWaiting(folder: File): Boolean = folder.name.startsWith(WAITING)

    /** Keeps what another app shares, and has the person asked where it goes. */
    suspend fun receive(
        context: Context,
        shared: List<Shared>,
    ) {
        putOff.value = false
        receiving += currentCoroutineContext().job
        coming.update { it + shared.size }
        try {
            val files = take(context, shared, WAITING)
            files.firstOrNull()?.parentFile?.let { folder -> pending.update { it + Parcel(folder, files) } }
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            problem.value = error.problem()
        } finally {
            coming.update { it - shared.size }
            receiving -= currentCoroutineContext().job
        }
    }

    private val receiving = ConcurrentHashMap.newKeySet<Job>()

    /** Ends the copying that [receive] does. What was copied so far is deleted, and the original is where it was. */
    fun stop() = receiving.forEach { it.cancel() }

    /** What still waited when Ferry was closed. */
    fun restore(inbox: File) {
        val known = pending.value.map { it.folder }.toSet()
        val left =
            inbox
                .listFiles()
                .orEmpty()
                .filter { isWaiting(it) && it !in known && it !in copying }
                .sortedBy { it.lastModified() }
                .map { Parcel(it, it.listFiles().orEmpty().sortedBy(File::getName)) }
        // Cut off while it was copied here: nobody was asked about it yet, and it may not be whole.
        left.filter { it.files.isEmpty() || it.files.any { file -> file.name == UNFINISHED } }.forEach(::discard)
        pending.update { now -> left.filter { it.folder.exists() && it.folder !in now.map(Parcel::folder) } + now }
    }

    fun discard(parcel: Parcel) {
        parcel.folder.deleteRecursively()
        pending.update { it - parcel }
    }

    /** Hands it to [use], which begins the job. It waits on when that could not be begun. */
    fun send(
        parcel: Parcel,
        use: (List<File>) -> Unit,
    ) {
        val out = File(parcel.folder.parentFile, parcel.folder.name.removePrefix(WAITING))
        if (!parcel.folder.renameTo(out)) throw IOException("the inbox cannot be written")
        try {
            use(parcel.files.map { File(out, it.name) })
        } catch (error: Exception) {
            out.renameTo(parcel.folder)
            throw error
        }
        pending.update { it - parcel }
    }

    /** The files an intent brings, or its words when it brings no file. Only another app's own: never a path, and never something of Ferry's. */
    fun of(
        context: Context,
        intent: Intent?,
    ): List<Shared> {
        val given =
            when (intent?.action) {
                Intent.ACTION_SEND -> {
                    listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
                }

                Intent.ACTION_SEND_MULTIPLE -> {
                    IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
                }

                else -> {
                    emptyList()
                }
            }
        if (given.isEmpty() && intent != null) {
            val texts =
                when (intent.action) {
                    Intent.ACTION_SEND -> listOf(intent.getCharSequenceExtra(Intent.EXTRA_TEXT))
                    Intent.ACTION_SEND_MULTIPLE -> intent.getCharSequenceArrayListExtra(Intent.EXTRA_TEXT).orEmpty()
                    else -> emptyList()
                }
            // One title is the name of one text; of several it would be the same for all.
            val title = intent.getStringExtra(Intent.EXTRA_SUBJECT).takeIf { texts.size == 1 }
            return texts.mapNotNull { Shared.Words.of(it?.toString().orEmpty(), title, LocalDateTime.now()) }
        }
        return given
            .filter {
                it.scheme == ContentResolver.SCHEME_CONTENT && it.authority?.startsWith(context.packageName) != true
            }.map(Shared::Stream)
    }

    /** Copies them where Ferry can read them for as long as it needs: the other app's leave ends with its screen. */
    suspend fun take(
        context: Context,
        shared: List<Shared>,
        kind: String = "",
    ): List<File> =
        withContext(Dispatchers.IO) {
            val into = File(folder(context), kind + UUID.randomUUID())
            if (!into.mkdirs()) throw IOException("no inbox")
            val unfinished = File(into, UNFINISHED)
            copying += into
            try {
                unfinished.createNewFile()
                val all =
                    shared.map { one ->
                        val given = if (one is Shared.Words) one.name else nameOf(context, (one as Shared.Stream).uri)
                        val file = File(into, FileNames.free(FolderNames.safe(given)) { File(into, it).exists() })
                        when (one) {
                            is Shared.Words -> {
                                file.writeText(one.text)
                            }

                            is Shared.Stream -> {
                                val input =
                                    context.contentResolver.openInputStream(one.uri)
                                        ?: throw IOException("nothing to read")
                                input.use { from ->
                                    file.outputStream().use { to ->
                                        val piece = ByteArray(PIECE)
                                        while (true) {
                                            val count = from.read(piece)
                                            if (count < 0) break
                                            // A film takes a while: a person who has left is not waited for.
                                            ensureActive()
                                            to.write(piece, 0, count)
                                        }
                                    }
                                }
                            }
                        }
                        file
                    }
                unfinished.delete()
                all
            } catch (error: Exception) {
                into.deleteRecursively()
                throw error
            } finally {
                copying -= into
            }
        }

    private val copying = ConcurrentHashMap.newKeySet<File>()

    /** Beside files that are still being copied here. */
    private const val UNFINISHED = ".unfinished"
    private const val PIECE = 64 * 1024

    /** The name the other app gives it, with nothing in it that could lead out of a folder. */
    private fun nameOf(
        context: Context,
        uri: Uri,
    ): String {
        val (given, taken) =
            context.contentResolver.query(uri, null, null, null, null)?.use {
                if (!it.moveToFirst()) return@use null
                val name = it.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val time = it.getColumnIndex(MediaStore.MediaColumns.DATE_TAKEN)
                Pair(if (name < 0) null else it.getString(name), if (time < 0) 0L else it.getLong(time))
            } ?: Pair(null, 0L)
        val isPicked = uri.authority == MediaStore.AUTHORITY && uri.path.orEmpty().startsWith("/picker")
        if (given != null && isPicked) pickedName(given, taken, ZoneId.systemDefault())?.let { return it }
        val isName = given != null && given != UNFINISHED && given.isNotBlank() && given.trim('.').isNotEmpty()
        return if (isName) given else "Shared"
    }
}

/**
 * The system's photo picker keeps a picture's own name to itself and gives its number, "31534.png". When it was taken
 * says more. `null` for a name that is one.
 */
internal fun pickedName(
    given: String,
    taken: Long,
    zone: ZoneId,
): String? {
    val ending = given.substringAfterLast('.', "").ifEmpty { return null }
    if (taken <= 0 || !given.substringBeforeLast('.').all(Char::isDigit)) return null
    val stamp =
        Instant
            .ofEpochMilli(
                taken,
            ).atZone(zone)
            .format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss", Locale.ROOT))
    return "$stamp.$ending"
}
