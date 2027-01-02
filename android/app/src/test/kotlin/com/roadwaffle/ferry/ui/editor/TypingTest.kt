package com.roadwaffle.ferry.ui.editor

import com.roadwaffle.ferry.ui.editor.Typing.Key
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TypingTest {
    private fun key(
        typed: String,
        before: Char? = null,
        after: Char? = null,
        selected: Boolean = false,
    ) = Typing.key(typed, before, after, selected)

    @Test(timeout = 30_000)
    fun `an opening bracket brings its other half where there is room for it`() {
        assertEquals(Key.Pair("(", ")"), key("("))
        assertEquals(Key.Pair("[", "]"), key("[", after = ')'))
        assertEquals(Key.Pair("{", "}"), key("{", before = 'x', after = '\n'))
        assertEquals("before a word it stands alone", Key.Plain, key("(", after = 'w'))
        assertEquals("round what is selected", Key.Pair("(", ")"), key("(", after = 'w', selected = true))
        assertEquals("pasted text is left alone", Key.Plain, key("(("))
    }

    @Test(timeout = 30_000)
    fun `a quote is a pair, but not in a word`() {
        assertEquals(Key.Pair("\"", "\""), key("\"", before = ' '))
        assertEquals(Key.StepOver, key("\"", before = 'a', after = '"'))
        assertEquals(Key.Plain, key("\"", before = 'a'))
        assertEquals(Key.Plain, key("\"", before = '\\', after = '"'))
        assertEquals("an apostrophe never", Key.Plain, key("'"))
    }

    @Test(timeout = 30_000)
    fun `a closing bracket that is there already is stepped over`() {
        assertEquals(Key.StepOver, key(")", after = ')'))
        assertEquals(Key.Plain, key(")", after = ']'))
        assertEquals(Key.Plain, key(")", after = ')', selected = true))
        assertTrue(Typing.isEmptyPair('{', '}'))
        assertTrue(Typing.isEmptyPair('"', '"'))
        assertFalse(Typing.isEmptyPair('(', ']'))
        assertFalse(Typing.isEmptyPair(null, ')'))
    }

    @Test(timeout = 30_000)
    fun `a new line keeps the indent, and goes one step further after a bracket`() {
        assertEquals(Typing.NewLine("\n", 0), Typing.newLine("word", null))
        assertEquals(Typing.NewLine("\n  ", 0), Typing.newLine("  word", null))
        assertEquals(Typing.NewLine("\n      ", 0), Typing.newLine("  f {", null))
        assertEquals(Typing.NewLine("\n\t\t\n\t", 2), Typing.newLine("\tf {", '}'))
        assertEquals("    ", Typing.step("  x"))
        assertEquals("\t", Typing.step("\tx"))
    }

    @Test(timeout = 30_000)
    fun `a line is taken back by one step at most`() {
        assertEquals(4, Typing.outdent("      x"))
        assertEquals(2, Typing.outdent("  x"))
        assertEquals(1, Typing.outdent("\t\tx"))
        assertEquals(0, Typing.outdent("x"))
    }

    @Test(timeout = 30_000)
    fun `the matching bracket counts those between`() {
        val text = "a(b(c)[d])e"
        assertEquals(1 to 9, BracketMatch.at(text, 1))
        assertEquals("the one before the cursor comes first", 1 to 9, BracketMatch.at(text, 10))
        assertEquals(6 to 8, BracketMatch.at(text, 7))
        assertNull(BracketMatch.at(text, 0))
        assertNull(BracketMatch.at("(", 1))
    }

    @Test(timeout = 30_000)
    fun `a bracket further away than is looked is not found`() {
        val near = "(" + "x".repeat(BracketMatch.REACH - 1) + ")"
        assertEquals(0 to near.length - 1, BracketMatch.at(near, 1))
        assertNull(BracketMatch.at("(x" + near.drop(1), 1))
    }

    @Test(timeout = 30_000)
    fun `a keyboard that has to compose is known by its language`() {
        for (language in listOf("ja", "ja-JP", "zh_CN", "zh-Hant-TW", "ko", "vi", "hi-IN")) {
            assertTrue(language, Typing.isComposed(language))
        }
        // One without a language is an English one of old.
        for (language in listOf("", "en-US", "de", "fr_CA", "ru", "el", "ar")) {
            assertFalse(language, Typing.isComposed(language))
        }
    }
}
