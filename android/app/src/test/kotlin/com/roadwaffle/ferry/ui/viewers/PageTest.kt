package com.roadwaffle.ferry.ui.viewers

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageTest {
    @Test
    fun `the blocks of a document`() {
        assertEquals(
            "<h1>Title</h1>\n<p>one two</p>\n<ul><li>a</li><li>b</li></ul>\n<ol><li>c</li></ol>\n<hr>\n" +
                "<blockquote><p>said</p></blockquote>\n<pre><code>  x &lt; y</code></pre>",
            MarkdownPage.body("# Title\none\ntwo\n\n- a\n* b\n1. c\n---\n> said\n\n```\n  x < y\n```\n"),
        )
        assertEquals("<p>#hashtag</p>", MarkdownPage.body("#hashtag"))
        // A fence that nobody closed still shows what is in it.
        assertEquals("<pre><code>left open</code></pre>", MarkdownPage.body("```\nleft open"))
    }

    @Test
    fun `marks in a line`() {
        assertEquals(
            "<strong>b</strong> <em>i</em> <em>u</em> <code>c</code> snake_case_name",
            MarkdownPage.inline("**b** *i* _u_ `c` snake_case_name"),
        )
        assertEquals("<a href=\"https://example.org\">there</a>", MarkdownPage.inline("[there](https://example.org)"))
    }

    @Test
    fun `nothing in a file becomes markup or a script`() {
        val page = MarkdownPage.page("<script>alert(1)</script> [x](javascript:alert(1))", "<b>.md")
        assertFalse(page.contains("<script"))
        assertFalse(page.contains("href"))
        assertFalse(page.contains("<b>"))
    }

    @Test
    fun `a page loads nothing from outside until it may`() {
        for (scheme in listOf("http", "https", "ws", "file", "content", "ftp", null)) {
            assertFalse("$scheme", PageFence.mayLoad(scheme, internet = false))
        }
        assertTrue(PageFence.mayLoad("https", internet = true))
        assertFalse(PageFence.mayLoad("file", internet = true))
        assertFalse(PageFence.mayLoad("content", internet = true))
    }

    @Test
    fun `the rule stands after the type of the document`() {
        assertTrue(PageFence.sealed(" <!DOCTYPE html><html>").startsWith(" <!DOCTYPE html><meta http-equiv="))
        assertTrue(PageFence.sealed("<p>x</p>").startsWith("<meta http-equiv="))
    }

    @Test
    fun `a script never runs without the internet`() {
        val both = PageMay().withScripts(true)
        assertTrue(both.scripts && both.internet)
        assertEquals(PageMay(), both.withInternet(false))
        assertEquals(PageMay().withInternet(true), both.withScripts(false))
        assertTrue(!PageMay().withInternet(true).scripts)
    }
}
