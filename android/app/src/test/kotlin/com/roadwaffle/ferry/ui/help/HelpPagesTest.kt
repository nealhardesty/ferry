package com.roadwaffle.ferry.ui.help

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/**
 * Holds the pages to the app: every link leads somewhere, and every name in bold is on a screen. When one of these
 * fails after a button was renamed, the page is what has to change.
 */
class HelpPagesTest {
    private val folder = File("src/main/assets/help")
    private val pages = HelpTopic.entries.map { HelpPage.of(it, File(folder, "${it.id}.md").readText()) }

    /** Every text of the app, with Android's escapes undone. */
    private val strings: List<String> =
        File("src/main/res/values")
            .listFiles { file -> file.name.startsWith("strings") }!!
            .flatMap { file ->
                val root =
                    DocumentBuilderFactory
                        .newInstance()
                        .newDocumentBuilder()
                        .parse(file)
                        .documentElement
                listOf("string", "item").flatMap { tag ->
                    val found = root.getElementsByTagName(tag)
                    (0 until found.length).map {
                        (
                            found.item(
                                it,
                            ) as Element
                        ).textContent.replace(Regex("\\\\(['\"@?])"), "$1")
                    }
                }
            }

    private val words = strings.toSet()

    /** "Sync to %1$s" as what it can look like on the screen. What is only a place for a value would match anything. */
    private val shapes =
        strings
            .filter { VALUE.containsMatchIn(it) && it.replace(VALUE, "").count(Char::isLetter) >= LETTERS }
            .map { text -> Regex(text.split(VALUE).joinToString(".+") { Regex.escape(it.replace("%%", "%")) }) }

    private fun isOnAScreen(name: String) = name in words || shapes.any { it.matches(name) }

    private fun allWords() = pages.flatMap { page -> page.blocks.flatMap { it.words }.map { page to it } }

    @Test
    fun everyPageIsInTheListAndOpens() {
        assertEquals(
            folder.list()!!.toSet(),
            HelpTopic.entries.map { "${it.id}.md" }.toSet(),
        )
        for (page in pages) {
            val id = page.topic.id
            assertTrue(id, page.title.isNotBlank() && page.summary.endsWith("."))
            assertTrue(id, page.blocks.size > 3)
            assertTrue(
                "$id has text that was not read as Markdown",
                page.blocks.flatMap { it.words }.none {
                    "**" in
                        it.text
                },
            )
            for (table in page.blocks.filterIsInstance<HelpBlock.Table>()) {
                assertTrue("$id: a row has as many cells as its table", table.rows.all { it.size == table.head.size })
            }
            val anchors = page.blocks.filterIsInstance<HelpBlock.Heading>().map { it.anchor }
            assertEquals("$id: no two headings are the same", anchors.toSet().size, anchors.size)
        }
        assertEquals(
            pages.size,
            pages
                .map { it.title }
                .toSet()
                .size,
        )
    }

    @Test
    fun everyLinkLeadsSomewhere() {
        for ((page, text) in allWords()) {
            for (link in text.links()) {
                val route = HelpLinks.route(link)
                assertNotNull("${page.topic.id}: $link", route)
                if (route is HelpPageRoute && route.at.isNotEmpty()) {
                    val to = pages.single { it.topic.id == route.id }
                    assertNotNull("${page.topic.id}: $link", to.blockAt(route.at, ""))
                }
            }
        }
        assertTrue(allWords().any { it.second.links().isNotEmpty() })
    }

    /** What the screens ask for by a heading, read from where they ask. */
    @Test
    fun everyScreensLinkLeadsToAHeading() {
        val topic =
            Regex(
                "HelpLink\\(\\s*HelpTopic\\.(\\w+)(.*?)\\n\\s*\\)|HelpLink\\(HelpTopic\\.(\\w+)([^\\n]*)\\)",
                RegexOption.DOT_MATCHES_ALL,
            )
        val asked =
            File("src/main/kotlin")
                .walk()
                .filter { it.extension == "kt" && it.name != "HelpLinks.kt" }
                .flatMap { file -> topic.findAll(file.readText()) }
                .flatMap { found ->
                    val name = found.groupValues[1] + found.groupValues[3]
                    Regex("\"([^\"]+)\"").findAll(found.groupValues[2] + found.groupValues[4]).map {
                        name to
                            it.groupValues[1]
                    }
                }.toList()
        assertTrue("$asked", asked.size >= 5)
        for ((name, at) in asked) {
            assertNotNull("$name: $at", pages.single { it.topic.name == name }.blockAt(at, ""))
        }
    }

    @Test
    fun everyNameInAPageIsOnAScreen() {
        val unknown =
            allWords()
                .flatMap { (page, text) -> text.names().map { page.topic.id to it } }
                .filterNot { (_, name) -> isOnAScreen(name) || name in ELSEWHERE || name in COMING }
        assertEquals(emptyList<Pair<String, String>>(), unknown)
    }

    private companion object {
        val VALUE = Regex("%\\d\\\$[sd]")
        const val LETTERS = 4

        /** Not Ferry's: what Android and Google call it on their own pages. */
        val ELSEWHERE = setOf("Force stop", "Enable custom URI scheme")

        /** In Help already, and being built: the PDF reader's second part and the screen of one conflict. */
        val COMING =
            setOf(
                "Reading Options",
                "Paper",
                "White",
                "Sepia",
                "Gray",
                "Black",
                "Automatic",
                "Tap the Edges to Turn",
                "Scroll by Itself",
                "Show as Text",
                "Read Aloud",
                "Save or Print Pages",
                "Look at Both Versions",
            )
    }
}
