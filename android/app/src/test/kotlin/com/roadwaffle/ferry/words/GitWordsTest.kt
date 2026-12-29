package com.roadwaffle.ferry.words

import com.roadwaffle.ferry.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ErrorKind
import java.time.LocalDate

class GitWordsTest {
    @Test
    fun `an address is taken as https, and nothing else is`() {
        assertEquals("https://example.com/a/b.git", GitAddress.normalized(" example.com/a/b.git "))
        assertEquals("https://example.com:3000/b", GitAddress.normalized("https://example.com:3000/b"))
        for (typed in listOf(
            "",
            "example.com",
            "http://example.com/a",
            "https://me:secret@example.com/a",
            "git@example.com:a/b.git",
            "https://example.com/a b",
        )) {
            assertNull(typed, GitAddress.normalized(typed))
        }
        assertTrue(GitAddress.isSsh("git@github.com:a/b.git"))
        assertTrue(GitAddress.isSsh("ssh://git@github.com/a/b.git"))
        assertFalse(GitAddress.isSsh("https://github.com/a/b.git"))
        assertEquals("b", GitAddress.folderName("https://example.com/a/b.git"))
        assertEquals("b", GitAddress.folderName("https://example.com/a/b/"))
        assertTrue(GitAddress.isGitHub("https://GitHub.com/a/b"))
        assertFalse(GitAddress.isGitHub("https://github.com.example.com/a/b"))
    }

    @Test
    fun `Android is asked for the local network only where the address is on it`() {
        for (host in listOf("10.0.2.2", "192.168.1.4:3000", "172.20.0.1", "nas", "git.local", "[::1]")) {
            assertTrue(host, GitAddress.isLocal("https://$host/a"))
        }
        for (host in listOf("github.com", "172.32.0.1", "8.8.8.8", "git.example.com")) {
            assertFalse(host, GitAddress.isLocal("https://$host/a"))
        }
    }

    @Test
    fun `the branch offered for a conflict is one git takes and nobody has`() {
        val day = LocalDate.of(2026, 12, 29)
        assertEquals("pixel-9-pro-2026-12-29", GitWords.exitBranch("Pixel 9 Pro", day, emptySet()))
        assertEquals("ferry-2026-12-29", GitWords.exitBranch("手机", day, emptySet()))
        // The phone's storage does not tell the two apart.
        val taken = setOf("Pixel-9-2026-12-29", "pixel-9-2026-12-29-2")
        assertEquals("pixel-9-2026-12-29-3", GitWords.exitBranch("Pixel 9", day, taken))
    }

    @Test
    fun `a branch's name follows git's rules`() {
        for (name in listOf(
            "work",
            "feature/one",
            "v1.2",
            "a-b_c",
        )) {
            assertNull(name, GitWords.refusal(name, emptySet()))
        }
        for (name in listOf(
            "a b",
            "a..b",
            "a~1",
            "-a",
            ".a",
            "a/",
            "a//b",
            "a.lock",
            "a/.b",
            "a:b",
            "a\\b",
            "a@{b",
            "a[b",
        )) {
            assertEquals(name, R.string.git_branch_rules, GitWords.refusal(name, emptySet()))
        }
        assertEquals(R.string.git_branch_taken, GitWords.refusal("Work", setOf("work")))
    }

    @Test
    fun `every git failure has words of its own, never the general ones about folders`() {
        val general = problemFor(ErrorDetail("other", false, null, null), ErrorKind.AUTH)
        val unknown = problemFor(ErrorDetail("git.something-new", false, null, null), ErrorKind.AUTH)
        assertNotEquals(general.headline, unknown.headline)
        val unfinished = problemFor(ErrorDetail("git.state.cherry-pick", false, null, null), ErrorKind.CONFLICT)
        assertEquals(R.string.error_git_state_unfinished, unfinished.headline)
        assertTrue(GitWords.isSignIn("github.token.refused"))
        assertTrue(GitWords.isConflict("git.remote.rewritten"))
        assertEquals(R.string.git_attention_replaced, GitWords.attention("git.remote.rewritten"))
        assertEquals(R.string.git_attention_failed, GitWords.attention("git.push.rejected"))
    }
}
