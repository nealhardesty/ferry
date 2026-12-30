package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.GitAddress
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.asFerry
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive
import uniffi.ferry_ffi.AccountKind
import uniffi.ferry_ffi.AccountRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Definition
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RepoAutoSync
import uniffi.ferry_ffi.RepoCloneRequest
import uniffi.ferry_ffi.RepoCloneRun
import uniffi.ferry_ffi.RepoGivenBack
import uniffi.ferry_ffi.RepoProgress
import uniffi.ferry_ffi.RepoRecord
import uniffi.ferry_ffi.RepoRun
import uniffi.ferry_ffi.RepoRunReport
import uniffi.ferry_ffi.RepoRunResult
import uniffi.ferry_ffi.RepoSignIn
import uniffi.ferry_ffi.RepoStatus
import uniffi.ferry_ffi.ServerCertificate
import java.util.concurrent.ConcurrentHashMap

/** A line about how something ended, for the few seconds after it did. */
sealed interface Ending {
    data class Synced(
        val report: RepoRunReport,
    ) : Ending

    data object Stopped : Ending

    data object Committed : Ending

    data class Pushed(
        val branch: String,
    ) : Ending
}

/** The screens of a repository beside its own. */
@androidx.annotation.Keep
enum class RepositoryPage { HOME, CHANGES, HISTORY, BRANCHES, CONFLICT, REQUESTS, NEW_REQUEST, SETTINGS }

/** Git takes neither a name nor an email alone. What waits for them goes on afterwards. */
class IdentityAsk(
    val goOn: suspend () -> Unit,
)

/** The certificate no authority has signed, and what waits for the answer (SPEC §8.7). */
class CertificateAsk(
    val host: String,
    val certificate: ServerCertificate,
    val answer: suspend (Boolean) -> Unit,
)

data class Cloning(
    val name: String,
    val progress: RepoProgress? = null,
)

data class RepositoriesState(
    val loaded: Boolean = false,
    val all: List<RepoRecord> = emptyList(),
    val statuses: Map<Long, RepoStatus> = emptyMap(),
    /** Those whose Sync button is at work. */
    val syncing: Set<Long> = emptySet(),
    val endings: Map<Long, Ending> = emptyMap(),
    /** The files both sides changed, as the last sync said. */
    val conflictFiles: Map<Long, List<String>> = emptyMap(),
    /** The GitHub account, when there is one. */
    val account: AccountRecord? = null,
    /** What failed that has no place of its own on a screen. */
    val problem: Problem? = null,
    val identityAsk: IdentityAsk? = null,
    /** A server that vouches for itself, waiting for the person to look at its certificate. */
    val certificateAsk: CertificateAsk? = null,
    /** A clone under way: the background work keeps Ferry going for it. */
    val cloning: Cloning? = null,
) {
    fun repository(id: Long): RepoRecord? = all.firstOrNull { it.id == id }

    fun atLocation(id: Long): RepoRecord? = all.firstOrNull { it.locationId == id }

    fun isBusy(id: Long): Boolean = id in syncing || statuses[id]?.running == true

    /** Every repository something runs on, whoever began it. */
    val working: Set<Long> get() = syncing + statuses.filterValues { it.running }.keys
}

/** Repositories, as the screens and the background work see them (SPEC §11). The core does the work. */
class Repositories(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
    /** Where a screen is wanted that nobody asked for by hand: both have changed, a sign-in is needed. */
    private val goTo: (Long, RepositoryPage) -> Unit,
) {
    private val mutableState = MutableStateFlow(RepositoriesState())
    val state: StateFlow<RepositoriesState> = mutableState.asStateFlow()

    /** Commit messages being written, by repository: looking at the history must not lose one. */
    val messages = ConcurrentHashMap<Long, String>()
    private val runs = ConcurrentHashMap<Long, RepoRun>()
    private val refreshes = ConcurrentHashMap<Long, Job>()

    fun begin() {
        scope.launch { events.collect(::hear) }
        scope.launch { reload() }
        scope.launch { readAccount() }
    }

    private suspend fun hear(event: Event) {
        when (event) {
            is Event.RepoChanged -> {
                soon(event.repoId)
            }

            is Event.DefinitionsChanged -> {
                if (event.what == Definition.REPOSITORIES || event.what == Definition.LOCATIONS) reload()
                if (event.what == Definition.ACCOUNTS) readAccount()
            }

            is Event.RepoProgress -> {
                if (event.job == clone?.id()) {
                    mutableState.update { it.copy(cloning = it.cloning?.copy(progress = event.progress)) }
                }
            }

            is Event.Missed -> {
                reload()
                readAccount()
            }

            is Event.FolderChanged -> {
                // Files were changed in a folder: the repository it is in may have a change more.
                quietly { core.repoAt(event.locationId, event.path)?.let { soon(it.repoId) } }
            }

            else -> {}
        }
    }

    suspend fun reload() =
        quietly {
            val all = core.repos()
            val ids = all.map { it.id }.toSet()
            mutableState.update { state ->
                state.copy(
                    loaded = true,
                    all = all,
                    statuses = state.statuses.filterKeys { it in ids },
                    conflictFiles = state.conflictFiles.filterKeys { it in ids },
                )
            }
            all.forEach { readStatus(it.id) }
        }

    suspend fun readAccount() =
        quietly {
            val account = core.accounts().firstOrNull { it.kind == AccountKind.GIT_HUB && it.hasToken }
            mutableState.update { it.copy(account = account) }
        }

    /** Several changes close together are read once. */
    private fun soon(id: Long) {
        refreshes
            .put(
                id,
                scope.launch {
                    delay(SETTLE_MS)
                    refresh(id)
                },
            )?.cancel()
    }

    suspend fun refresh(id: Long) {
        quietly {
            val record = core.repo(id)
            mutableState.update { state ->
                val others = state.all.filter { it.id != id }
                state.copy(all = (others + record).sortedBy { it.name.lowercase() })
            }
        }
        readStatus(id)
    }

    private suspend fun readStatus(id: Long) =
        quietly {
            val status = core.repoStatus(id)
            mutableState.update { it.copy(statuses = it.statuses + (id to status)) }
        }

    /** Whether the core is at work on one that syncs by itself, whoever began it. */
    suspend fun anyRunning(): Boolean =
        core.repos().filter { it.isAutomatic }.any { repository ->
            try {
                core.repoStatus(repository.id).running
            } catch (error: FerryException) {
                // It cannot be read now, or was removed: there is nothing to wait for.
                false
            }
        }

    // ---- The Sync button (SPEC §11.2) ----

    /** Goes on when the screen it was pressed on is left. */
    fun sync(id: Long) {
        scope.launch { quietly { syncNow(id) } }
    }

    suspend fun syncNow(id: Long) {
        if (id in state.value.syncing) return
        mutableState.update { it.copy(syncing = it.syncing + id, endings = it.endings - id) }
        try {
            val report = follow(id, core.repoSync(id, null))
            if (report.result == RepoRunResult.CONFLICT) {
                mutableState.update { it.copy(conflictFiles = it.conflictFiles + (id to report.conflictFiles)) }
                refresh(id)
                goTo(id, RepositoryPage.CONFLICT)
            } else {
                say(id, Ending.Synced(report))
            }
        } catch (error: Exception) {
            refresh(id)
            val ferry = error.asFerry()
            when {
                error.isCancelled() -> {
                    if (error is kotlinx.coroutines.CancellationException) throw error
                    say(id, Ending.Stopped)
                }

                ferry.kind() == ErrorKind.AUTH || ferry.detail().code.startsWith("git.state.") -> {
                    goTo(id, RepositoryPage.HOME)
                }

                ferry.detail().code == IDENTITY_MISSING -> {
                    askWho { syncNow(id) }
                }

                ferry.detail().code == UNTRUSTED && askCertificate(id) -> {}

                else -> {
                    tell(error.problem())
                }
            }
        } finally {
            mutableState.update { it.copy(syncing = it.syncing - id) }
            refresh(id)
        }
    }

    /** Waits for a run, which [stop] can find meanwhile. */
    suspend fun follow(
        id: Long,
        run: RepoRun,
    ): RepoRunReport {
        runs[id] = run
        try {
            return run.wait()
        } finally {
            runs.remove(id, run)
        }
    }

    fun stop(id: Long) = runs[id]?.cancel() ?: Unit

    fun stopAll() {
        runs.values.forEach { it.cancel() }
        stopCloning()
    }

    /** The person has read about these files that were given back; one that came since is still told (SPEC §11.2). */
    fun givenBackSeen(
        id: Long,
        files: List<RepoGivenBack>,
    ) {
        scope.launch {
            trying { core.repoGivenBackSeen(id, files) }
            readStatus(id)
        }
    }

    fun say(
        id: Long,
        ending: Ending,
    ) {
        mutableState.update { it.copy(endings = it.endings + (id to ending)) }
        scope.launch {
            delay(ENDING_MS)
            mutableState.update { if (it.endings[id] === ending) it.copy(endings = it.endings - id) else it }
        }
    }

    fun tell(problem: Problem) = mutableState.update { it.copy(problem = problem) }

    /** Does something the person asked for; what fails is told wherever they are by then. */
    suspend fun trying(work: suspend () -> Unit) {
        try {
            work()
        } catch (error: Exception) {
            if (error is kotlinx.coroutines.CancellationException) throw error
            if (!error.isCancelled()) tell(error.problem())
        }
    }

    fun problemSeen() = mutableState.update { it.copy(problem = null) }

    // ---- Who commits are made as (SPEC §11.1) ----

    fun askWho(goOn: suspend () -> Unit) = mutableState.update { it.copy(identityAsk = IdentityAsk(goOn)) }

    fun identityUnanswered() = mutableState.update { it.copy(identityAsk = null) }

    /** Keeps the name and email for every repository, as Settings does, and goes on with what waited. */
    fun answer(
        ask: IdentityAsk,
        name: String,
        email: String,
    ) {
        identityUnanswered()
        scope.launch {
            try {
                setText(core, AUTHOR_NAME, name)
                setText(core, AUTHOR_EMAIL, email)
                ask.goOn()
            } catch (error: Exception) {
                if (!error.isCancelled()) tell(error.problem())
            }
        }
    }

    /** Commits what is staged, after staging [first]. Without a name and email it asks, and then goes on. */
    suspend fun commit(
        id: Long,
        first: List<String>,
        message: String,
    ) {
        // An empty list would be every file to the core.
        if (first.isNotEmpty()) core.repoStage(id, first)
        try {
            core.repoCommit(id, message)
        } catch (error: FerryException) {
            if (error.detail().code != IDENTITY_MISSING) throw error
            askWho { commit(id, emptyList(), message) }
            return
        }
        messages.remove(id)
        say(id, Ending.Committed)
        refresh(id)
    }

    // ---- A server's own certificate (SPEC §8.7) ----

    /** Shows the certificate at an address and does [answer] with what the person says. Whether there is one to show. */
    suspend fun askCertificate(
        address: String,
        answer: suspend (Boolean, String) -> Unit,
    ): Boolean {
        val certificate =
            try {
                core.fetchCertificate(address)
            } catch (error: Exception) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                return false
            }
        val host = GitAddress.host(address) ?: return false
        val ask = CertificateAsk(host, certificate) { answer(it, certificate.fingerprint) }
        mutableState.update { it.copy(certificateAsk = ask) }
        return true
    }

    private suspend fun askCertificate(id: Long): Boolean {
        val address = state.value.repository(id)?.remoteUrl ?: return false
        return askCertificate(address) { trusts, fingerprint ->
            if (trusts) {
                core.setRepoCertificate(id, fingerprint)
                syncNow(id)
            } else {
                tell(refusedCertificate)
            }
        }
    }

    fun answer(
        ask: CertificateAsk,
        trusts: Boolean,
    ) {
        mutableState.update { it.copy(certificateAsk = null) }
        scope.launch {
            try {
                ask.answer(trusts)
            } catch (error: Exception) {
                if (!error.isCancelled()) tell(error.problem())
            }
        }
    }

    // ---- Cloning (SPEC §11.1) ----

    @Volatile private var clone: RepoCloneRun? = null

    /** Clones, and goes on when the screen is left. `null`: it was stopped, or waits for the certificate's answer. */
    fun clone(
        request: RepoCloneRequest,
        onProblem: (Problem) -> Unit,
        onDone: (RepoRecord) -> Unit,
    ) {
        if (state.value.cloning != null) return
        val name = request.name ?: GitAddress.folderName(request.url)
        mutableState.update { it.copy(cloning = Cloning(name)) }
        scope.launch {
            try {
                val run = core.cloneRepo(request)
                clone = run
                val made = run.wait()
                reload()
                onDone(made)
            } catch (error: Exception) {
                if (error.isCancelled()) return@launch
                val untrusted = error.asFerry().detail().code == UNTRUSTED && request.pinnedCertificate == null
                val asks =
                    untrusted &&
                        askCertificate(request.url) { trusts, fingerprint ->
                            if (trusts) {
                                clone(request.copy(pinnedCertificate = fingerprint), onProblem, onDone)
                            } else {
                                onProblem(refusedCertificate)
                            }
                        }
                if (!asks) onProblem(error.problem())
            } finally {
                clone = null
                mutableState.update { it.copy(cloning = null) }
            }
        }
    }

    fun stopCloning() = clone?.cancel() ?: Unit

    // ---- Adding ----

    /** Adds a working copy that is there already; one on GitHub signs in as the person already has. */
    suspend fun add(
        locationId: Long,
        path: String,
    ): RepoRecord {
        val made = core.addRepo(locationId, path, RepoSignIn.None)
        val account = state.value.account
        if (made.githubName != null && account != null) {
            quietly { core.setRepoSignIn(made.id, RepoSignIn.Account(account.id)) }
        }
        reload()
        return made
    }

    companion object {
        const val AUTHOR_NAME = "git.author_name"
        const val AUTHOR_EMAIL = "git.author_email"
        const val COMMIT_MESSAGE = "git.commit_message"
        const val IDENTITY_MISSING = "git.identity.missing"
        private const val UNTRUSTED = "store.tls.untrusted"
        private val refusedCertificate =
            Problem(R.string.error_git_certificate, R.string.error_git_certificate_advice, UNTRUSTED, false)
        private const val SETTLE_MS = 150L
        private const val ENDING_MS = 5_000L

        /** Writes a setting that may be empty; an empty text is no text. */
        suspend fun setText(
            core: CoreInterface,
            key: String,
            text: String,
        ) = core.setSettingJson(key, if (text.isBlank()) "null" else JsonPrimitive(text.trim()).toString())
    }
}

/** Whether a repository syncs by itself. */
val RepoRecord.isAutomatic: Boolean get() = autoSync != RepoAutoSync.Off
