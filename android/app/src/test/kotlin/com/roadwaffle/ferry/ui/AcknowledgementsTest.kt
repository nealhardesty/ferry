package com.roadwaffle.ferry.ui

import com.roadwaffle.ferry.ui.settings.Acknowledgements
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Reads the lists the build packs, as `scripts/android/notices.sh` made them. */
class AcknowledgementsTest {
    private fun list(name: String) = Acknowledgements.read(File("../build/notices/assets/notices/$name").readText())

    @Test
    fun everyLibraryHasItsLicenceAndItsSource() {
        for (name in listOf(Acknowledgements.CORE, Acknowledgements.LIBRARIES)) {
            val all = list(name)
            assertEquals(
                "a title opens one library",
                all.crates.size,
                all.crates
                    .map { it.title }
                    .toSet()
                    .size,
            )
            for (library in all.crates) {
                assertTrue(library.title, all.paragraphs(library.title).isNotEmpty())
                assertTrue(library.title, library.source.startsWith("http"))
                assertTrue(library.title, "GPL" !in library.licence)
            }
        }
    }

    @Test
    fun whatAndroidLinksIsNamed() {
        val core = list(Acknowledgements.CORE).crates.map { it.name }
        assertTrue("tokio" in core)
        val app = list(Acknowledgements.LIBRARIES).crates.map { it.name }
        val wanted =
            listOf(
                "net.java.dev.jna:jna",
                "libffi, part of JNA",
                "androidx.media3:media3-exoplayer",
                "androidx.work:work-runtime",
                "androidx.compose.material3:material3-android",
                "Material Symbols",
            )
        assertEquals(emptyList<String>(), wanted - app.toSet())
    }
}
