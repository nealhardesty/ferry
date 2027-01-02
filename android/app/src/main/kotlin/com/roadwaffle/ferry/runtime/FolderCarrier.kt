package com.roadwaffle.ferry.runtime

import java.io.DataInputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files

/**
 * Takes a folder from one storage to another, where no rename can. Every step can be cut off and done again: a file
 * has its name in the new place only when it is whole, and leaves the old place only once the same bytes are read
 * back from the new one. Nothing that is there is ever replaced.
 */
internal class FolderCarrier(
    private val from: File,
    private val to: File,
    /** Marks the unfinished copies, so that only those are cleared away. */
    private val id: String,
) {
    /** How much there is, and after each file how much of it is done. */
    var onDone: (Long) -> Unit = {}
    private var done = 0L

    fun size(): Long = files().sumOf { it.length() }

    /** Copies what is not in the new place yet. */
    fun copy() {
        clearUnfinished()
        done = 0
        if (!to.isDirectory && !to.mkdirs()) throw IOException("cannot make the folder")
        // The empty folders too.
        from.walkTopDown().onFail(::fail).filter { it.isDirectory && !it.isLink() }.forEach { folder ->
            val place = placeOf(folder)
            if (!place.isDirectory && !place.mkdirs()) throw IOException("cannot make a folder in it")
        }
        files().forEach { file ->
            bring(file)
            done += file.length()
            onDone(done)
        }
    }

    /** Empties the old place, file by file, each once it is in the new one. What changed meanwhile goes along too. */
    fun settle() {
        if (!from.isDirectory) return
        files().forEach { file ->
            do {
                val before = file.length() to file.lastModified()
                bring(file)
            } while (file.length() to file.lastModified() != before)
            if (!file.delete()) throw IOException("cannot remove a file that was copied")
        }
        // Only a folder with nothing left in it goes.
        from.walkBottomUp().filter { it.isDirectory && !it.isLink() }.forEach { it.delete() }
    }

    /** Takes the copies back, each only while the same bytes are still in the old place. */
    fun undo() {
        clearUnfinished()
        files().forEach { file -> namesFor(file).takeWhile { it.exists() }.firstOrNull { isSame(file, it) }?.delete() }
        to.walkBottomUp().filter { it.isDirectory && !it.isLink() }.forEach { it.delete() }
    }

    private fun bring(file: File) {
        val place = namesFor(file).first { !it.exists() || isSame(file, it) }
        if (place.exists()) return
        val folder = place.parentFile ?: throw IOException("no folder")
        if (!folder.isDirectory && !folder.mkdirs()) throw IOException("cannot make a folder in it")
        val unfinished = File(folder, "." + file.name.take(SHORT) + ending)
        FileInputStream(file).use { input ->
            FileOutputStream(unfinished).use { output ->
                input.copyTo(output, BUFFER)
                // On the storage itself, before the one it came from may go.
                output.fd.sync()
            }
        }
        unfinished.setLastModified(file.lastModified())
        // Renaming replaces what has the name: only where nothing has it.
        if (place.exists() || !unfinished.renameTo(place)) throw IOException("cannot name the copy")
    }

    /** Its own name, and "Letter 2.txt" when another file has that in the new place. */
    private fun namesFor(file: File): Sequence<File> {
        val own = placeOf(file)
        val end = file.extension.let { if (it.isEmpty() || file.nameWithoutExtension.isEmpty()) "" else ".$it" }
        val stem = file.name.removeSuffix(end)
        return sequenceOf(own) + generateSequence(2) { it + 1 }.map { File(own.parentFile, "$stem $it$end") }
    }

    private fun placeOf(file: File) = if (file == from) to else File(to, file.relativeTo(from).path)

    /** Listed whole before anything is changed. A folder that cannot be read ends it. */
    private fun files(): List<File> =
        from
            .walkTopDown()
            .onFail(::fail)
            .filter { it.isFile && !it.isLink() }
            .toList()

    private fun clearUnfinished() =
        to
            .walkTopDown()
            .filter { it.isFile && it.name.endsWith(ending) }
            .toList()
            .forEach { it.delete() }

    private val ending = ".~tmp-$id"

    private fun fail(
        @Suppress("UNUSED_PARAMETER") folder: File,
        error: IOException,
    ): Unit = throw error

    private fun File.isLink() = Files.isSymbolicLink(toPath())

    private fun isSame(
        one: File,
        two: File,
    ): Boolean = two.isFile && one.length() == two.length() && sameBytes(one, two)

    private fun sameBytes(
        one: File,
        two: File,
    ): Boolean =
        DataInputStream(FileInputStream(one)).use { first ->
            DataInputStream(FileInputStream(two)).use { second ->
                val a = ByteArray(BUFFER)
                val b = ByteArray(BUFFER)
                var left = one.length()
                while (left > 0) {
                    val part = minOf(left, BUFFER.toLong()).toInt()
                    first.readFully(a, 0, part)
                    second.readFully(b, 0, part)
                    if (!a.contentEquals(b)) return false
                    left -= part
                }
                // One that grew meanwhile is not the same any more.
                first.read() == -1 && second.read() == -1
            }
        }

    private companion object {
        const val BUFFER = 1 shl 20
        const val SHORT = 40
    }
}
