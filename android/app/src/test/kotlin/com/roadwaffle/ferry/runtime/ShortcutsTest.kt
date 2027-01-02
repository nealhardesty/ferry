package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/** The shortcuts on Ferry's icon: one file for each build, since Android reads no reference as the package. */
class ShortcutsTest {
    private fun intents(build: String): List<Map<String, String>> {
        val file = File("src/$build/res/xml/shortcuts.xml")
        val found =
            DocumentBuilderFactory
                .newInstance()
                .newDocumentBuilder()
                .parse(file)
                .getElementsByTagName("intent")
        return (0 until found.length).map { at ->
            val attributes = found.item(at).attributes
            (0 until attributes.length).associate { attributes.item(it).nodeName to attributes.item(it).nodeValue }
        }
    }

    @Test
    fun `each names its build's package, written out`() {
        for ((build, name) in listOf("main" to "com.roadwaffle.ferry", "debug" to "com.roadwaffle.ferry.debug")) {
            val all = intents(build)
            assertEquals(3, all.size)
            all.forEach { assertEquals(name, it["android:targetPackage"]) }
        }
    }

    @Test
    fun `the two builds have the same shortcuts`() {
        fun lines(build: String) =
            File("src/$build/res/xml/shortcuts.xml")
                .readText()
                .replace(Regex("<!--.*?-->", RegexOption.DOT_MATCHES_ALL), "")
                .replace("com.roadwaffle.ferry.debug\"", "com.roadwaffle.ferry\"")
        assertEquals(lines("main"), lines("debug"))
    }
}
