package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.viewers.pdf.file.PdfFile
import com.roadwaffle.ferry.words.childPath
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import uniffi.ferry_ffi.CoreInterface
import java.io.File
import java.util.UUID

/**
 * Pages taken out of a PDF (SPEC §22.10). They are made in Ferry's own cache, where no other app can look, and go
 * from there as soon as they were saved or printed. A picture that was copied has to stay until it is pasted.
 */
class TakenPages(
    private val core: CoreInterface,
    /** Inside the folder whose files can be handed to another app, one at a time. */
    private val folder: File,
    private val scope: CoroutineScope,
) {
    /** What is left from before Ferry was ended goes, but for a copied picture that need not be hidden. */
    fun begin() {
        scope.launch(Dispatchers.IO) { folder.listFiles()?.filter { it.name != PICTURE }?.forEach(File::delete) }
    }

    /** A document of these pages, for whoever deletes it. */
    internal suspend fun make(
        from: PdfFile,
        pages: List<Int>,
    ): File {
        val made = File(folder, "${UUID.randomUUID()}.pdf")
        try {
            runInterruptible(Dispatchers.IO) {
                folder.mkdirs()
                made.outputStream().buffered().use { from.extract(pages, it) }
            }
        } catch (error: Exception) {
            made.delete()
            throw error
        }
        return made
    }

    /** Refused where the name is taken: nothing is written over. */
    internal suspend fun save(
        from: PdfFile,
        pages: List<Int>,
        location: Long,
        path: String,
        name: String,
    ) {
        val made = make(from, pages)
        try {
            val job = core.upload(made.path, location, childPath(path, name), false)
            try {
                job.wait()
            } catch (stopped: CancellationException) {
                job.cancel()
                throw stopped
            }
        } finally {
            made.delete()
        }
    }

    /** A picture for the clipboard, in place of the last one. One out of a vault goes after a while. */
    internal suspend fun picture(
        isPrivate: Boolean,
        write: (File) -> Unit,
    ): File {
        val file = File(folder, if (isPrivate) PRIVATE_PICTURE else PICTURE)
        runInterruptible(Dispatchers.IO) {
            folder.mkdirs()
            listOf(PICTURE, PRIVATE_PICTURE).forEach { File(folder, it).delete() }
            write(file)
        }
        if (isPrivate) {
            val made = file.lastModified()
            scope.launch(Dispatchers.IO) {
                delay(PASTED_MS)
                if (file.lastModified() == made) file.delete()
            }
        }
        return file
    }

    private companion object {
        const val PICTURE = "page.png"
        const val PRIVATE_PICTURE = "private.png"
        const val PASTED_MS = 600_000L
    }
}
