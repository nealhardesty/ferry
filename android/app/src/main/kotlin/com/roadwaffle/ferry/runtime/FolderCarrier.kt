package com.roadwaffle.ferry.runtime

import java.io.DataInputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files

/** Why a folder is not moved, where there is more to say than that it failed. */
internal sealed class MoveRefusal : Exception() {
    /** The old folder is not there, or cannot be read. */
    class Gone : MoveRefusal()

    /** Something keeps writing into it. */
    class Busy : MoveRefusal()

    class NoRoom : MoveRefusal()

    /** Two names that are one where the folder goes. */
    class Clash(
        val one: String,
        val two: String,
    ) : MoveRefusal()

    /** A name that cannot be there. */
    class Name(
        val name: String,
    ) : MoveRefusal()
}

/**
 * Takes a folder from one storage to another, where no rename can. Every step can be cut off and done again: a file
 * has its name in the new place only when it is whole, and leaves the old place only once the same bytes are read
 * back from the new one. The old place may be written to all the while: what changes there is brought again, and only
 * a copy that this move made and nobody touched since is ever replaced or taken away.
 */
internal class FolderCarrier(
    private val from: File,
    private val to: File,
    /** Marks the unfinished copies, so that only those are cleared away. */
    id: String,
    private val ledger: MoveLedger,
    /** The new place takes "A.txt" and "a.txt" for one, and does not take every name. */
    private val isParticular: Boolean = false,
) {
    /** How much is done, after each file. */
    var onDone: (Long) -> Unit = {}

    /** Called before each file is brought, for tests: the old place as others write to it. */
    internal var onFile: (File) -> Unit = {}
    private var done = 0L
    private var number = 0
    private val ending = ".~tmp-$id"
    private val accepted = mutableSetOf<String>()

    fun size(): Long = listed().files.sumOf { it.length() }

    /** Ends the move unless the old folder is there and can be read: nothing in it must not be taken for no files. */
    fun check() {
        if (!from.isDirectory || from.list() == null) throw MoveRefusal.Gone()
    }

    /** Copies until a whole look at the old place finds nothing new in it. */
    fun copy() {
        check()
        // Before the first file: nothing is half done when a name is refused.
        if (isParticular) names(listed())
        clearUnfinished()
        if (!to.isDirectory && !to.mkdirs()) throw IOException("cannot make the folder")
        repeat(LOOKS) { if (!look()) return }
        throw MoveRefusal.Busy()
    }

    /** One look at all of it; whether anything had changed. */
    private fun look(): Boolean {
        check()
        val there = listed()
        if (isParticular) names(there)
        var changed = forgetGone()
        for (folder in there.folders) {
            val path = pathOf(folder)
            if (path.isEmpty() || (ledger[path] != null && placeOf(folder).isDirectory)) continue
            if (!placeOf(folder).isDirectory &&
                !placeOf(folder).mkdirs()
            ) {
                throw IOException("cannot make a folder in it")
            }
            ledger.write(Trace(path, path))
            changed = true
        }
        done = 0
        for (file in there.files) {
            onFile(file)
            val trace = ledger[pathOf(file)]
            if (!isCurrent(file, trace)) {
                bring(file, trace)
                changed = true
            }
            done += file.length()
            onDone(done)
        }
        check()
        return changed
    }

    /** What was taken out of the old place meanwhile goes from the new one too, unless somebody wrote to it there. */
    private fun forgetGone(): Boolean {
        val gone =
            ledger.all.filter { trace ->
                val path = File(from, trace.path).toPath()
                // Only where it is certain: what cannot be looked at is not gone.
                val isOther = if (trace.copy == null) Files.isRegularFile(path) else Files.isDirectory(path)
                isOther || Files.notExists(path)
            }
        if (gone.isEmpty()) return false
        check()
        // What is in a folder before the folder itself, which goes only when it is empty.
        for (trace in gone.sortedByDescending { it.path }) {
            val copy = File(to, trace.place)
            if (trace.copy == null || trace.isOurs(stampOf(copy))) copy.delete()
            ledger.forget(trace.path)
        }
        return true
    }

    /** Empties the old place, file by file, each once it is in the new one. What changed meanwhile goes along too. */
    fun settle() {
        if (!from.isDirectory) return
        ledger.settling()
        clearUnfinished()
        repeat(LOOKS) {
            val there = listed()
            val files = there.files
            // One that was made since; not one that was taken out of the new place.
            there.folders.filter { it != from && ledger[pathOf(it)] == null }.forEach { placeOf(it).mkdirs() }
            if (files.isEmpty()) {
                // Only a folder with nothing left in it goes.
                from.walkBottomUp().filter { it.isDirectory && !it.isLink() }.forEach { it.delete() }
                return
            }
            files.forEach(::hand)
        }
        throw MoveRefusal.Busy()
    }

    /** Takes one file out of the old place, once the new one has the same bytes. */
    private fun hand(file: File) {
        onFile(file)
        placeOf(file.parentFile ?: from).mkdirs()
        repeat(LOOKS) {
            val now = stampOf(file) ?: return
            val trace = ledger[pathOf(file)]
            if (!isCurrent(file, trace)) bring(file, trace)
            val copy = ledger[pathOf(file)]?.let { File(to, it.place) }
            when {
                copy == null -> {}

                !isSame(file, copy) -> {
                    bring(file, ledger[pathOf(file)])
                }

                stampOf(file) == now -> {
                    if (!file.delete() && file.exists()) throw IOException("cannot remove a file that was copied")
                    return
                }
            }
        }
        throw MoveRefusal.Busy()
    }

    /**
     * Takes the copies back; the old place has the same or something newer. Where the old place itself is gone they
     * are all there is, and stay. Returns whether anything did.
     */
    fun undo(): Boolean {
        clearUnfinished()
        if (from.isDirectory) {
            val there = listed()
            for (trace in ledger.all) {
                val copy = File(to, trace.place)
                // One whose file is gone from the old place may be the last there is.
                if (trace.isOurs(stampOf(copy)) && File(from, trace.path).isFile) copy.delete()
            }
            there.files.forEach { file ->
                namesFor(file).takeWhile { it.exists() }.firstOrNull { isSame(file, it) }?.delete()
            }
        }
        to.walkBottomUp().filter { it.isDirectory && !it.isLink() }.forEach { it.delete() }
        return to.exists()
    }

    private fun isCurrent(
        file: File,
        trace: Trace?,
    ) = trace?.copy != null && trace.source == stampOf(file) && trace.copy == stampOf(File(to, trace.place))

    /** Puts the file as it is now into the new place. One that is gone or changes meanwhile is left for the next look. */
    private fun bring(
        file: File,
        trace: Trace?,
    ) {
        val path = pathOf(file)
        val source = stampOf(file) ?: return
        val last = trace?.takeIf { it.copy != null }?.let { File(to, it.place) }
        val replaces = last != null && trace.isOurs(stampOf(last))
        if (!replaces) {
            clash(file)
            val same = namesFor(file).takeWhile { it.exists() }.firstOrNull { isSame(file, it) }
            if (same != null) {
                if (stampOf(file) == source) ledger.write(Trace(path, same.relativeTo(to).path, source, stampOf(same)))
                return
            }
        }
        val place = if (replaces) checkNotNull(last) else placeOf(file)
        val folder = place.parentFile ?: throw IOException("no folder")
        if (!folder.isDirectory && !folder.mkdirs()) throw IOException("cannot make a folder in it")
        val unfinished = File(folder, ".${number++}$ending")
        try {
            write(file, unfinished)
        } catch (error: FileNotFoundException) {
            unfinished.delete()
            if (Files.notExists(file.toPath())) return
            throw error
        }
        unfinished.setLastModified(source.time)
        if (stampOf(file) != source) {
            unfinished.delete()
            return
        }
        val target = if (replaces) place else free(file, unfinished)
        ledger.write(Trace(path, target.relativeTo(to).path, source, stampOf(unfinished), trace?.copy))
        // Renaming replaces what has the name: only where nothing has it, or what this move put there.
        val mayHave = if (replaces) trace.isOurs(stampOf(target)) else !target.exists()
        if (!mayHave || !unfinished.renameTo(target)) throw IOException("cannot name the copy")
    }

    /** The name for a copy where somebody's own file has it: the newer of the two keeps it, the other is beside it. */
    private fun free(
        file: File,
        copy: File,
    ): File {
        val own = placeOf(file)
        if (!own.exists()) return own
        val beside = namesFor(file).first { !it.exists() }
        if (!own.isFile || own.lastModified() >= copy.lastModified()) return beside
        if (!own.renameTo(beside)) throw IOException("cannot put a file beside")
        return own
    }

    /** The name is taken by the copy of another file: one that came into the old place since the names were looked at. */
    private fun clash(file: File) {
        val own = placeOf(file)
        if (!isParticular || ledger.isSettling || !own.exists()) return
        val other =
            ledger.all.firstOrNull { it.path != pathOf(file) && File(to, it.place).let { at -> isOne(at, own) } }
                ?: return
        throw MoveRefusal.Clash(file.name, other.path.substringAfterLast('/'))
    }

    private fun isOne(
        one: File,
        two: File,
    ) = one.parentFile == two.parentFile && one.exists() && Files.isSameFile(one.toPath(), two.toPath())

    private fun write(
        file: File,
        unfinished: File,
    ) = FileInputStream(file).use { input ->
        FileOutputStream(unfinished).use { output ->
            input.copyTo(output, BUFFER)
            // On the storage itself, before the one it came from may go.
            output.fd.sync()
        }
    }

    /** Refuses two names in one folder that are one in the new place, and a name that cannot be there. */
    private fun names(there: Listed) {
        for (all in (there.folders + there.files).filter { it != from }.groupBy { it.parentFile }.values) {
            val seen = HashMap<String, String>()
            for (each in all) {
                MoveNames.keys(each.name).forEach { key ->
                    val other = seen.put(key, each.name)
                    if (other != null && other != each.name) throw MoveRefusal.Clash(other, each.name)
                }
            }
            all.map { it.name }.filter { MoveNames.isDoubtful(it) && it !in accepted }.forEach(::probe)
        }
    }

    /** Asks the storage itself: which names it takes is not the same on every phone. */
    private fun probe(name: String) {
        val above = generateSequence(to.parentFile) { it.parentFile }.first { it.isDirectory }
        val room = File(above, ".probe$ending")
        room.mkdirs()
        try {
            val kept = runCatching { File(room, name).createNewFile() && room.list().orEmpty().contains(name) }
            if (kept.getOrDefault(false)) accepted += name else throw MoveRefusal.Name(name)
        } finally {
            room.deleteRecursively()
        }
    }

    /** Its own name, and "Letter 2.txt" when another file has that in the new place. */
    private fun namesFor(file: File): Sequence<File> {
        val own = placeOf(file)
        val end = file.extension.let { if (it.isEmpty() || file.nameWithoutExtension.isEmpty()) "" else ".$it" }
        val stem = file.name.removeSuffix(end)
        val numbered = generateSequence(2) { it + 1 }.map { "$stem $it$end" }
        // Not one that another file of the old place has: it is for that one.
        return sequenceOf(own) +
            numbered.filter { !File(file.parentFile, it).exists() }.map { File(own.parentFile, it) }
    }

    private fun pathOf(file: File) = file.relativeTo(from).path

    private fun placeOf(file: File) = if (file == from) to else File(to, pathOf(file))

    private class Listed(
        val folders: List<File>,
        val files: List<File>,
    )

    /** Listed whole before anything is changed. A folder that is there and cannot be read ends it. */
    private fun listed(): Listed {
        val all =
            from
                .walkTopDown()
                .onFail { folder, error -> if (!Files.notExists(folder.toPath())) throw error }
                .filter { !it.isLink() }
                .toList()
        return Listed(all.filter { it.isDirectory }, all.filter { it.isFile })
    }

    private fun clearUnfinished() =
        to
            .walkTopDown()
            .filter { it.isFile && it.name.endsWith(ending) }
            .toList()
            .forEach { it.delete() }

    private fun File.isLink() = Files.isSymbolicLink(toPath())

    private fun stampOf(file: File): Stamp? = if (file.isFile) Stamp(file.length(), file.lastModified()) else null

    private fun isSame(
        one: File,
        two: File,
    ): Boolean =
        try {
            two.isFile && one.length() == two.length() && sameBytes(one, two)
        } catch (_: IOException) {
            // One that got shorter or went while it was read is not the same.
            false
        }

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

        /** How often something may still be changing before the move gives up. */
        const val LOOKS = 12
    }
}
