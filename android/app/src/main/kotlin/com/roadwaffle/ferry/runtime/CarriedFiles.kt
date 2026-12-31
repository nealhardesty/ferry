package com.roadwaffle.ferry.runtime

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import com.roadwaffle.ferry.FerryApplication
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.runBlocking
import java.io.File
import java.io.FileNotFoundException
import java.util.UUID

/**
 * Files dragged out to another app (SPEC §16.1). A file on a server is fetched when the other app reads it and not
 * when the drag begins, so letting go inside Ferry costs nothing. Android lets only the app that took the drop read.
 */
class CarriedFiles : ContentProvider() {
    override fun onCreate() = true

    override fun getType(uri: Uri): String? = path(uri)?.let(::typeOf)

    override fun query(
        uri: Uri,
        projection: Array<String>?,
        selection: String?,
        selectionArgs: Array<String>?,
        sortOrder: String?,
    ): Cursor? {
        val path = path(uri) ?: return null
        // The size is known once it is fetched; an app that asks for it before is told that it is not.
        val columns = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return MatrixCursor(columns, 1).apply {
            addRow(columns.map { if (it == OpenableColumns.DISPLAY_NAME) lastName(path) else null })
        }
    }

    override fun openFile(
        uri: Uri,
        mode: String,
    ): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("read only")
        val from = held(uri) ?: throw FileNotFoundException("no longer offered")
        val path = path(uri) ?: throw FileNotFoundException("no longer offered")
        val runtime = (context?.applicationContext as FerryApplication).runtime
        // Another app waits on a thread of its own for this.
        val at =
            try {
                runBlocking {
                    val ferry = runtime.ready() ?: throw FileNotFoundException("Ferry did not start")
                    ferry.core
                        .openFile(from.locationId, path)
                        .wait()
                        .localPath
                }
            } catch (error: Exception) {
                throw FileNotFoundException("cannot be read").apply { initCause(error) }
            }
        return ParcelFileDescriptor.open(File(at), ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun insert(
        uri: Uri,
        values: ContentValues?,
    ): Uri? = null

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<String>?,
    ) = 0

    override fun delete(
        uri: Uri,
        selection: String?,
        selectionArgs: Array<String>?,
    ) = 0

    companion object {
        private const val KEPT = 16
        private val offered = LinkedHashMap<String, Selection>()

        /** An address for each file. The oldest drags are forgotten, and nothing outlives the app. */
        fun offer(
            packageName: String,
            files: Selection,
        ): List<Uri> {
            val key = UUID.randomUUID().toString()
            synchronized(offered) {
                offered[key] = files
                while (offered.size > KEPT) offered.remove(offered.keys.first())
            }
            return files.paths.mapIndexed { index, path ->
                Uri
                    .Builder()
                    .scheme("content")
                    .authority("$packageName.carried")
                    .appendPath(key)
                    .appendPath("$index")
                    .appendPath(lastName(path))
                    .build()
            }
        }

        private fun held(uri: Uri): Selection? =
            synchronized(offered) { uri.pathSegments.firstOrNull()?.let(offered::get) }

        private fun path(uri: Uri): String? =
            uri.pathSegments
                .getOrNull(1)
                ?.toIntOrNull()
                ?.let { held(uri)?.paths?.getOrNull(it) }

        fun typeOf(path: String): String =
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(
                lastName(path).substringAfterLast('.', "").lowercase(),
            ) ?: "application/octet-stream"
    }
}
