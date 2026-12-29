package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.git.Changes
import com.roadwaffle.ferry.ui.git.allBranches
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.DueRequest
import uniffi.ferry_ffi.RepoAutoSync
import uniffi.ferry_ffi.RepoChangeKind
import uniffi.ferry_ffi.RepoHistoryRequest
import uniffi.ferry_ffi.RepoMark
import uniffi.ferry_ffi.RepoSettings
import uniffi.ferry_ffi.WakeKind
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** A git repository in a folder of the phone, made by git itself, over the real core. */
class RepositoriesTest : CoreFixture() {
    private lateinit var work: File
    private val asked = mutableListOf<RepositoryPage>()
    private val repositories by lazy {
        Repositories(core, events, scope) { _, page -> asked += page }.also { it.begin() }
    }

    private fun git(vararg words: String): String {
        val own = arrayOf("git", "-c", "user.name=Sam", "-c", "user.email=sam@example.invalid")
        val process = ProcessBuilder(*own, *words).directory(work).redirectErrorStream(true)
        // No setting of the computer the test runs on may change what it does.
        process.environment() += mapOf("GIT_CONFIG_GLOBAL" to "/dev/null", "GIT_CONFIG_SYSTEM" to "/dev/null")
        val run = process.start()
        val said = run.inputStream.bufferedReader().readText()
        assertEquals("git ${words.joinToString(" ")}: $said", 0, run.waitFor())
        return said.trim()
    }

    /** A repository with one commit, which Ferry has. */
    private suspend fun added(): Long {
        work = File(storage.root, "Notes").apply { mkdirs() }
        git("init", "-q", "-b", "main")
        File(work, "kept.txt").writeText("one\ntwo\n")
        File(work, "gone.txt").writeText("bye\n")
        git("add", ".")
        git("commit", "-q", "-m", "First")
        val id = repositories.add(places.phone().id, "Notes").id
        withTimeout(30.seconds) { repositories.state.first { it.statuses[id] != null } }
        return id
    }

    @Test
    fun `a repository inside another place is a place of its own, and a sync's folder is not`() =
        runBlocking {
            val id = added()
            places.newVisibleFolder("Photos")
            places.reload()
            val state = places.state.value
            val repository = repositories.state.value.repository(id)!!
            assertEquals(setOf(places.phone().name, "Notes"), state.listed.map { it.name }.toSet())
            assertEquals("Notes", state.name(repository.locationId))
        }

    @Test
    fun `what changed is listed, staged, taken back and marked in Browse`() =
        runBlocking {
            val id = added()
            File(work, "kept.txt").writeText("one\nthree\n")
            File(work, "gone.txt").delete()
            File(work, "new.txt").writeText("new\n")
            val before = Changes.read(core, id)
            assertEquals(emptyList<Any>(), before.staged)
            assertEquals(
                mapOf(
                    "kept.txt" to RepoChangeKind.MODIFIED,
                    "gone.txt" to RepoChangeKind.DELETED,
                    "new.txt" to RepoChangeKind.ADDED,
                ),
                before.unstaged.associate { it.path to it.kind },
            )
            core.repoStage(id, listOf("kept.txt"))
            // Changed once more after it was staged: it is in both lists.
            File(work, "kept.txt").writeText("one\nfour\n")
            val staged = Changes.read(core, id)
            assertEquals(listOf("kept.txt"), staged.staged.map { it.path })
            assertTrue("kept.txt" in staged.unstaged.map { it.path })
            core.repoUnstage(id, listOf("kept.txt"))
            assertEquals(emptyList<Any>(), Changes.read(core, id).staged)
            assertEquals("one\nfour\n", File(work, "kept.txt").readText())

            val marks = core.repoMarks(places.phone().id, "Notes")!!.marks.associate { it.name to it.mark }
            assertEquals(RepoMark.CHANGED, marks["kept.txt"])
            assertEquals(RepoMark.NEW, marks["new.txt"])
        }

    @Test
    fun `a commit asks for a name once, and then goes on by itself`() =
        runBlocking {
            val id = added()
            File(work, "new.txt").writeText("new\n")
            repositories.messages[id] = "Add a file"
            repositories.commit(id, listOf("new.txt"), "Add a file")
            val ask = repositories.state.value.identityAsk!!
            assertEquals("the message is kept until it is used", "Add a file", repositories.messages[id])
            repositories.answer(ask, "Kim", "kim@example.invalid")
            withTimeout(30.seconds) { repositories.state.first { it.endings[id] is Ending.Committed } }
            assertEquals("Kim <kim@example.invalid> Add a file", git("log", "-1", "--format=%an <%ae> %s"))
            assertEquals("", git("status", "--porcelain"))
            assertNull(repositories.messages[id])

            File(work, "new.txt").writeText("newer\n")
            repositories.commit(id, listOf("new.txt"), "Again")
            assertNull("asked once only", repositories.state.value.identityAsk)
            val history = core.repoHistory(id, RepoHistoryRequest())
            assertEquals(listOf("Again", "Add a file", "First"), history.commits.map { it.summary })
        }

    @Test
    fun `what is discarded can be put back`() =
        runBlocking {
            val id = added()
            File(work, "kept.txt").writeText("mine\n")
            File(work, "new.txt").writeText("new\n")
            val preview = core.repoDiscardPreview(id, listOf("kept.txt", "new.txt"))
            assertEquals(listOf("kept.txt"), preview.changed)
            assertEquals(listOf("new.txt"), preview.newFiles)
            core.repoDiscard(id, listOf("kept.txt", "new.txt"))
            assertEquals("one\ntwo\n", File(work, "kept.txt").readText())
            assertFalse(File(work, "new.txt").exists())
            val kept = Changes.read(core, id).discarded.single()
            core.repoRestoreDiscarded(id, kept.id)
            assertEquals("mine\n", File(work, "kept.txt").readText())
            assertEquals("new\n", File(work, "new.txt").readText())
        }

    @Test
    fun `a new branch takes the changes along, and switching never loses one`() =
        runBlocking {
            val id = added()
            File(work, "kept.txt").writeText("on the branch\n")
            core.repoCreateBranch(id, "work", null, true)
            assertEquals("on the branch\n", File(work, "kept.txt").readText())
            repositories.askWho {}
            repositories.answer(repositories.state.value.identityAsk!!, "Kim", "kim@example.invalid")
            withTimeout(30.seconds) {
                while (core.settingText(Repositories.AUTHOR_EMAIL).isNullOrEmpty()) kotlinx.coroutines.delay(20)
            }
            repositories.commit(id, listOf("kept.txt"), "On the branch")
            core.repoSwitchBranch(id, "main")
            assertEquals("one\ntwo\n", File(work, "kept.txt").readText())
            File(work, "kept.txt").writeText("not committed\n")
            val refused = runCatching { core.repoSwitchBranch(id, "work") }
            assertTrue("a switch that would overwrite a change is refused", refused.isFailure)
            assertEquals("not committed\n", File(work, "kept.txt").readText())
            assertEquals(listOf("main"), allBranches(core, id).filter { it.isCurrent }.map { it.name })
        }

    @Test
    fun `a repository that syncs by itself asks Android for time, and removing it touches no file`() =
        runBlocking {
            val id = added()
            git("remote", "add", "origin", "https://git.invalid/notes.git")
            core.setRepoRemote(id, "https://git.invalid/notes.git")
            val wake = DueRequest(WakeKind.BACKGROUND_PROCESSING, null, null, inBackground = true)
            assertNull(core.dueReport(wake).nextWakeMs)
            core.updateRepo(id, RepoSettings("Notes", RepoAutoSync.Every(15u), null, null, null))
            assertTrue("a time is asked for", core.dueReport(wake).nextWakeMs != null)
            assertTrue(core.repo(id).isAutomatic)
            core.removeRepo(id)
            withTimeout(30.seconds) { repositories.state.first { it.all.isEmpty() } }
            assertTrue(File(work, ".git/HEAD").exists())
            assertEquals("one\ntwo\n", File(work, "kept.txt").readText())
        }

    @Test
    fun `what git writes for itself is no change of a repository's files`() {
        val folder = temporary.newFolder("trace")
        File(folder, ".git").mkdirs()
        File(folder, "a.txt").writeText("a")
        val without = setOf(".sync-trash", ".git")
        val before = folderTrace(folder, 10, without)
        File(folder, ".git/index").writeText("index")
        assertEquals(before, folderTrace(folder, 10, without))
        assertTrue("a sync of the folder does carry it", folderTrace(folder, 10) != before)
        File(folder, "a.txt").writeText("more")
        assertTrue(folderTrace(folder, 10, without) != before)
    }
}
