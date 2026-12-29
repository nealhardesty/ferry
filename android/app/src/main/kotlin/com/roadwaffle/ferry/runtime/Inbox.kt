package com.roadwaffle.ferry.runtime

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.IntentCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.net.URI
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale
import java.util.UUID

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

/** What another app shared to Ferry, waiting for the person to say where it goes. */
object Inbox {
    val pending = MutableStateFlow<List<Shared>>(emptyList())

    fun folder(context: Context) = File(context.noBackupFilesDir, "inbox")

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
        if (given.isEmpty() && intent?.action == Intent.ACTION_SEND) {
            val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty()
            return listOfNotNull(
                Shared.Words.of(text, intent.getStringExtra(Intent.EXTRA_SUBJECT), LocalDateTime.now()),
            )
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
    ): List<File> =
        withContext(Dispatchers.IO) {
            val into = File(folder(context), UUID.randomUUID().toString())
            if (!into.mkdirs()) throw IOException("no inbox")
            try {
                shared.map { one ->
                    val given = if (one is Shared.Words) one.name else nameOf(context, (one as Shared.Stream).uri)
                    val file = File(into, FolderNames.free(given) { File(into, it).exists() })
                    when (one) {
                        is Shared.Words -> {
                            file.writeText(one.text)
                        }

                        is Shared.Stream -> {
                            val input =
                                context.contentResolver.openInputStream(one.uri) ?: throw IOException("nothing to read")
                            input.use { from -> file.outputStream().use { from.copyTo(it) } }
                        }
                    }
                    file
                }
            } catch (error: Exception) {
                into.deleteRecursively()
                throw error
            }
        }

    /** The name the other app gives it, with nothing in it that could lead out of a folder. */
    private fun nameOf(
        context: Context,
        uri: Uri,
    ): String {
        val given =
            context.contentResolver
                .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
        return given?.takeIf { it.isNotBlank() && it.trim('.').isNotEmpty() } ?: "Shared"
    }
}
