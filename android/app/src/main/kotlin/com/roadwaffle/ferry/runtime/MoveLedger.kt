package com.roadwaffle.ferry.runtime

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.Closeable
import java.io.File
import java.io.FileOutputStream

/** What tells a file that was written since from one that was not. */
@Serializable
internal data class Stamp(
    val size: Long,
    val time: Long,
)

/** One file or folder that a move brought: what it was when it was read, and what the copy was when it was put there. */
@Serializable
internal data class Trace(
    val path: String,
    /** Where the copy is; another name than [path] only when somebody else's file has that. */
    val place: String,
    val source: Stamp? = null,
    val copy: Stamp? = null,
    /** The copy this one takes the place of: still there when the move is cut off right between the two. */
    val before: Stamp? = null,
    val isGone: Boolean = false,
) {
    fun isOurs(now: Stamp?) = now != null && (now == copy || now == before)
}

/**
 * What a move has brought so far, kept in Ferry's own storage until it is over. A line is written before the thing it
 * tells of is done. One that is missing or cut short only makes the move more careful: it then knows less to be its
 * own, and keeps both files.
 */
internal class MoveLedger(
    private val file: File,
) : Closeable {
    private val traces = LinkedHashMap<String, Trace>()
    private val output: FileOutputStream

    /** The old place is being emptied: what is missing there from now on is missing because of the move. */
    var isSettling = false
        private set

    init {
        if (file.exists()) {
            file.forEachLine { line ->
                if (line == SETTLING) isSettling = true
                runCatching { Json.decodeFromString<Trace>(line) }.onSuccess(::keep)
            }
        }
        file.parentFile?.mkdirs()
        output = FileOutputStream(file, true)
        // The last line may have been cut short.
        output.write('\n'.code)
    }

    operator fun get(path: String): Trace? = traces[path]

    val all: List<Trace> get() = traces.values.toList()

    fun write(trace: Trace) {
        keep(trace)
        output.write((Json.encodeToString(trace) + "\n").toByteArray())
    }

    fun forget(path: String) = write(Trace(path, path, isGone = true))

    fun settling() {
        if (isSettling) return
        isSettling = true
        output.write("$SETTLING\n".toByteArray())
        output.fd.sync()
    }

    private fun keep(trace: Trace) {
        if (trace.isGone) traces.remove(trace.path) else traces[trace.path] = trace
    }

    override fun close() = output.close()

    private companion object {
        const val SETTLING = "settling"
    }
}
