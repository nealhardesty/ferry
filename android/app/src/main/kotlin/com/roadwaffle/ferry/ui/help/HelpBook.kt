package com.roadwaffle.ferry.ui.help

import android.content.res.AssetManager
import androidx.annotation.DrawableRes
import com.roadwaffle.ferry.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.text.Normalizer

/**
 * The pages of Help (SPEC §22.5), in the order of the list. A page is `assets/help/<id>.md`. They are Android's own
 * reading of the iPhone's, under the same ids where both have the page: what is true of one is often not of the other.
 */
enum class HelpTopic(
    val id: String,
    @param:DrawableRes val icon: Int,
) {
    CONNECTIONS("connections", R.drawable.ic_dns),
    PHONE("phone", R.drawable.ic_smartphone),
    TAILSCALE("tailscale", R.drawable.ic_lan),
    BROWSE("browse", R.drawable.ic_folder),
    READING("reading", R.drawable.ic_menu_book),
    SYNC("sync", R.drawable.ic_sync),
    STATUS("marks", R.drawable.ic_check_circle),
    NOT_SYNCED("leaving-out", R.drawable.ic_visibility_off),
    NIGHTLY("nightly", R.drawable.ic_bedtime),
    BACKGROUND("background", R.drawable.ic_schedule),
    NOTIFICATIONS("notifications", R.drawable.ic_notifications),
    CONFLICTS("conflicts", R.drawable.ic_content_copy),
    VAULTS("vaults", R.drawable.ic_lock),
    GIT("git", R.drawable.ic_fork_right),
    MOVING("moving", R.drawable.ic_devices),
    APP_LOCK("app-lock", R.drawable.ic_fingerprint),
    TROUBLES("troubles", R.drawable.ic_warning),
    IPHONE("iphone", R.drawable.ic_info),
    ;

    companion object {
        fun of(id: String): HelpTopic? = entries.firstOrNull { it.id == id }
    }
}

/** One page: `# Title`, one sentence in italics that says what it covers, and the rest. */
data class HelpPage(
    val topic: HelpTopic,
    val title: String,
    val summary: String,
    val blocks: List<HelpBlock>,
) {
    /** Where a link or a search result leads on this page; `null` for the top. */
    fun blockAt(
        anchor: String,
        find: String,
    ): Int? =
        if (find.isNotBlank()) {
            best(HelpSearch.parts(find))
        } else {
            blocks.indexOfFirst { it is HelpBlock.Heading && it.anchor == anchor }.takeIf { it >= 0 }
        }

    /** The first block with the most of what was looked for. */
    internal fun best(parts: List<String>): Int? {
        val counts =
            blocks.map { block ->
                val text = HelpSearch.fold(block.words.joinToString("\n") { it.text })
                parts.count { it in text }
            }
        val most = counts.maxOrNull() ?: 0
        return if (most == 0) null else counts.indexOf(most)
    }

    companion object {
        fun of(
            topic: HelpTopic,
            markdown: String,
        ): HelpPage {
            val lines = markdown.lines().filter(String::isNotBlank)
            val title = lines[0]
            val summary = lines[1]
            require(title.startsWith("# ") && summary.startsWith("*") && summary.endsWith("*")) { topic.id }
            return HelpPage(
                topic,
                title.removePrefix("# "),
                summary.trim('*'),
                HelpBlock.of(markdown.substringAfter(summary)),
            )
        }
    }
}

/** A page that has everything that was looked for, and the words round the best of it. */
data class HelpHit(
    val page: HelpPage,
    val line: String,
)

object HelpSearch {
    private const val BEFORE = 40
    private const val LENGTH = 160
    private val MARKS = Regex("\\p{Mn}+")
    private val GAP = Regex("\\s+")

    /** As it is compared: capitals and accents make no difference. Never longer or shorter than [text]. */
    fun fold(text: String): String =
        buildString(text.length) {
            for (letter in text) {
                append(
                    when {
                        letter == '’' || letter == '‘' -> '\''
                        letter == '“' || letter == '”' -> '"'
                        letter.code < ASCII -> letter.lowercaseChar()
                        else -> plain(letter)
                    },
                )
            }
        }

    private fun plain(letter: Char): Char =
        Normalizer
            .normalize(letter.toString(), Normalizer.Form.NFD)
            .replace(MARKS, "")
            .firstOrNull()
            ?.lowercaseChar() ?: letter

    fun parts(query: String): List<String> =
        fold(query)
            .split(GAP)
            .map { it.trim('"') }
            .filter(String::isNotEmpty)
            .distinct()

    /** Every place in [text] where one of [parts] stands, in order and never over each other. */
    fun places(
        text: String,
        parts: List<String>,
    ): List<IntRange> {
        val folded = fold(text)
        val found =
            parts
                .flatMap { part ->
                    generateSequence(folded.indexOf(part)) { folded.indexOf(part, it + part.length) }
                        .takeWhile { it >= 0 }
                        .map { it until it + part.length }
                        .toList()
                }.sortedBy { it.first }
        return found.fold(emptyList()) { all, next ->
            val last = all.lastOrNull()
            when {
                last == null || next.first > last.last -> all + listOf(next)
                next.last > last.last -> all.dropLast(1) + listOf(last.first..next.last)
                else -> all
            }
        }
    }

    /** The pages with every word of [query]: those that have it in their title first, then in the order of Help. */
    fun find(
        pages: List<HelpPage>,
        query: String,
    ): List<HelpHit> {
        val parts = parts(query)
        if (parts.isEmpty()) return emptyList()
        return pages
            .filter { page ->
                val all =
                    fold(
                        "${page.title}\n${page.summary}\n" +
                            page.blocks.flatMap { it.words }.joinToString(
                                "\n",
                            ) { it.text },
                    )
                parts.all { it in all }
            }.sortedByDescending { page -> parts.count { it in fold(page.title) } }
            .map { HelpHit(it, line(it, parts)) }
    }

    private fun line(
        page: HelpPage,
        parts: List<String>,
    ): String {
        val block = page.best(parts)?.let { page.blocks[it] } ?: return page.summary
        val text = block.words.maxBy { words -> parts.count { it in fold(words.text) } }.text
        val first = places(text, parts).firstOrNull()?.first ?: 0
        // From a whole word on.
        val start =
            if (first <=
                BEFORE
            ) {
                0
            } else {
                text.indexOf(' ', first - BEFORE).let { if (it in 0..<first) it + 1 else first }
            }
        val end =
            if (text.length - start <=
                LENGTH
            ) {
                text.length
            } else {
                text.lastIndexOf(' ', start + LENGTH).coerceAtLeast(first)
            }
        return (if (start > 0) "…" else "") + text.substring(start, end) + if (end < text.length) "…" else ""
    }

    private const val ASCII = 128
}

/** All the pages, read once: they come with the app and cannot change while it runs. */
object HelpBook {
    private var read: List<HelpPage>? = null

    suspend fun pages(assets: AssetManager): List<HelpPage> =
        read ?: withContext(Dispatchers.IO) {
            HelpTopic.entries.map { topic ->
                HelpPage.of(topic, assets.open("help/${topic.id}.md").use { it.readBytes().decodeToString() })
            }
        }.also { read = it }
}
