package com.roadwaffle.ferry.ui.git

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.ferry_ffi.PullRequestDraft
import uniffi.ferry_ffi.RepoBranch
import uniffi.ferry_ffi.RepoChangeKind

class GitListsTest {
    private fun branch(
        name: String,
        isRemote: Boolean,
    ) = RepoBranch(name, isRemote, false, null, 0u, 0u, "0".repeat(40), "", 0)

    @Test
    fun `a pull request goes into a branch that the server has`() {
        val draft = PullRequestDraft("Title", "", "fix", "main", false)
        val branches =
            listOf(
                branch("fix", false),
                branch("only-here", false),
                branch("origin/next", true),
                branch("origin/main", true),
                branch("origin/fix", true),
                branch("origin/HEAD", true),
                branch("origin/a/b", true),
            )
        assertEquals(listOf("main", "a/b", "next"), NewRequest.basesOf(branches, draft))
        assertEquals(listOf("main"), NewRequest.basesOf(emptyList(), draft))
    }

    @Test
    fun `a file with a new name is discarded under both`() {
        val files =
            listOf(
                FileChange("new.txt", "old.txt", RepoChangeKind.RENAMED),
                FileChange("a.txt", null, RepoChangeKind.MODIFIED),
            )
        assertEquals(listOf("new.txt", "old.txt", "a.txt"), files.discardPaths())
    }
}
