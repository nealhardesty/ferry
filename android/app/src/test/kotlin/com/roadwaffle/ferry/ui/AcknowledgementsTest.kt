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
                // libgit2 alone, for its authors' permission to link it into any program.
                assertTrue(library.title, "GPL" !in library.licence || library.name == "libgit2")
            }
        }
    }

    @Test
    fun whatAndroidLinksIsNamed() {
        val core = list(Acknowledgements.CORE).crates.map { it.name }
        assertTrue("tokio" in core)
        val libgit2 =
            list(Acknowledgements.CORE).let { all ->
                all.paragraphs(all.crates.single { it.name == "libgit2" }.title)
            }
        for (part in listOf("LINKING EXCEPTION", "GNU GENERAL PUBLIC LICENSE", "PCRE", "llhttp")) {
            assertTrue(part, libgit2.any { part in it })
        }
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
