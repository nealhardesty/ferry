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
import java.io.Closeable
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.util.UUID

/**
 * Pages taken out of a PDF (SPEC §22.10). They are made in Ferry's own cache, where no other app can look, and go
 * from there as soon as they were saved or printed; out of a vault or into one they are made in memory, and no file
 * of them is ever written in the clear (SPEC §10.5). A picture that was copied has to stay until it is pasted.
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

    /** A document of these pages, for whoever closes it. */
    internal suspend fun make(
        from: PdfFile,
        pages: List<Int>,
        isPrivate: Boolean,
    ): MadePages = if (isPrivate) MadePages.InMemory(inMemory(from, pages)) else MadePages.InFile(inFile(from, pages))

    private suspend fun inFile(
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

    /** Written twice, the first time only to know how large it is: growing step by step would take twice the room. */
    private suspend fun inMemory(
        from: PdfFile,
        pages: List<Int>,
    ): ByteArray =
        runInterruptible(Dispatchers.IO) {
            val size = Counter().also { from.extract(pages, it) }.count
            if (size > LARGEST) throw TooManyPages()
            try {
                Filled(size.toInt()).also { from.extract(pages, it) }.bytes
            } catch (_: OutOfMemoryError) {
                throw TooManyPages()
            }
        }

    /** Refused where the name is taken: nothing is written over. */
    internal suspend fun save(
        from: PdfFile,
        pages: List<Int>,
        location: Long,
        path: String,
        name: String,
        /** Whether the document, or the folder it goes to, is in a vault. */
        isPrivate: Boolean,
    ) {
        if (isPrivate) {
            val made = inMemory(from, pages)
            try {
                core.newFile(location, path, name, made)
            } catch (_: OutOfMemoryError) {
                throw TooManyPages()
            }
            return
        }
        val made = inFile(from, pages)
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

        /** What the core takes as the content of a new file. */
        const val LARGEST = 256L * 1024 * 1024
    }

    private class Counter : OutputStream() {
        var count = 0L
            private set

        override fun write(byte: Int) {
            count++
        }

        override fun write(
            from: ByteArray,
            offset: Int,
            length: Int,
        ) {
            count += length
        }
    }

    private class Filled(
        size: Int,
    ) : OutputStream() {
        val bytes = ByteArray(size)
        private var at = 0

        override fun write(byte: Int) {
            bytes[at++] = byte.toByte()
        }

        override fun write(
            from: ByteArray,
            offset: Int,
            length: Int,
        ) {
            from.copyInto(bytes, at, offset, offset + length)
            at += length
        }
    }
}

/** More than fits in memory, which is where pages of a vault are made. */
internal class TooManyPages : IOException()

/** A document made of pages, until it was used. */
internal sealed interface MadePages : Closeable {
    fun writeTo(into: OutputStream)

    class InFile(
        private val file: File,
    ) : MadePages {
        override fun writeTo(into: OutputStream) {
            file.inputStream().use { it.copyTo(into) }
        }

        override fun close() {
            file.delete()
        }
    }

    class InMemory(
        private var bytes: ByteArray?,
    ) : MadePages {
        override fun writeTo(into: OutputStream) = into.write(bytes ?: throw IOException("the vault is locked"))

        override fun close() {
            bytes = null
        }
    }
}
