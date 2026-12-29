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
import java.util.UUID

/** What another app shared to Ferry, waiting for the person to say where it goes. */
object Inbox {
    val pending = MutableStateFlow<List<Uri>>(emptyList())

    fun folder(context: Context) = File(context.noBackupFilesDir, "inbox")

    /** The files an intent brings. Only another app's own: never a path, and never something of Ferry's. */
    fun of(
        context: Context,
        intent: Intent?,
    ): List<Uri> {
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
        return given.filter {
            it.scheme == ContentResolver.SCHEME_CONTENT && it.authority?.startsWith(context.packageName) != true
        }
    }

    /** Copies them where Ferry can read them for as long as it needs: the other app's leave ends with its screen. */
    suspend fun take(
        context: Context,
        uris: List<Uri>,
    ): List<File> =
        withContext(Dispatchers.IO) {
            val into = File(folder(context), UUID.randomUUID().toString())
            if (!into.mkdirs()) throw IOException("no inbox")
            try {
                uris.map { uri ->
                    val name =
                        FolderNames.free(nameOf(context, uri)) { File(into, it).exists() }
                    val file = File(into, name)
                    val input = context.contentResolver.openInputStream(uri) ?: throw IOException("nothing to read")
                    input.use { from -> file.outputStream().use { from.copyTo(it) } }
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
