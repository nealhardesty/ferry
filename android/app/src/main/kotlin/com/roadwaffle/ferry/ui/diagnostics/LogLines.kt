package com.roadwaffle.ferry.ui.diagnostics

import java.io.BufferedReader

/** One line of the core's log: "2027-01-15T08:00:00.123Z info sync: run 14 …" (SPEC §14.6). */
data class LogLine(
    val time: String,
    val level: String,
    val text: String,
) {
    val isProblem: Boolean get() = level == "warn" || level == "error"
}

/** What of the log is shown: the newest of the lines that fit, and how many fit in all. */
data class LogPage(
    val lines: List<LogLine>,
    val found: Int,
) {
    companion object {
        /** More than anybody reads; the whole log can be 20 MB. */
        const val MOST = 1000
        private val LEVELS = setOf("error", "warn", "info", "debug")

        private fun line(text: String): LogLine? {
            val (time, level, rest) = text.split(' ', limit = 3).takeIf { it.size == 3 } ?: return null
            return if (level in LEVELS && time.endsWith("Z")) LogLine(time, level, rest.trimStart()) else null
        }

        /** Reads a log oldest first and gives it newest first. */
        fun read(
            log: BufferedReader,
            onlyProblems: Boolean,
            search: String,
        ): LogPage {
            val words = search.trim()
            val last = ArrayDeque<LogLine>()
            var found = 0
            log.forEachLine { text ->
                val line = line(text) ?: return@forEachLine
                if (onlyProblems && !line.isProblem) return@forEachLine
                if (words.isNotEmpty() && !text.contains(words, ignoreCase = true)) return@forEachLine
                found += 1
                last.addLast(line)
                if (last.size > MOST) last.removeFirst()
            }
            return LogPage(last.reversed(), found)
        }
    }
}
