package com.roadwaffle.ferry.runtime

import android.net.Uri
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.asFerry
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.AccountKind
import uniffi.ferry_ffi.AccountRecord
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DriveRedirect
import uniffi.ferry_ffi.DriveSettings
import uniffi.ferry_ffi.DriveSignIn
import uniffi.ferry_ffi.DriveSignInDraft
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.SecretStore
import kotlin.time.Duration.Companion.minutes

/** How far a sign-in to Google has got. */
enum class DriveStage {
    IDLE,

    /** Google's page is in front. */
    WAITING,

    /** Google answered, and the answer is being exchanged. */
    SIGNING_IN,

    /** Signed in; the connection and the location are being made. */
    ADDING,

    /** Drive is a location; its top folder is being listed as a test. */
    LISTING,
    CONNECTED,
}

data class DriveState(
    val stage: DriveStage = DriveStage.IDLE,
    /** How many things are at the top of the Drive, once it was listed. */
    val items: Int = 0,
    /** The location made by a new sign-in. */
    val location: Long? = null,
    val problem: Problem? = null,
    val fault: DriveFault? = null,
    /** The person came back with no answer: Google may have said something only they saw. */
    val closed: Boolean = false,
) {
    val busy: Boolean
        get() = stage == DriveStage.SIGNING_IN || stage == DriveStage.ADDING || stage == DriveStage.LISTING
}

/**
 * Signing in to Google Drive (SPEC §8.5, D-10), from a client ID to a
 * location that can be browsed. It belongs to the process and not to a
 * screen: Android may take the screen away while the browser is in front.
 * It may end the whole process too, and then the core still has the sign-in, for
 * ten minutes, in the Keystore store.
 *
 * One sign-in at a time. Only the answer that names its state value counts.
 */
class DriveSignIns(
    private val core: CoreInterface,
    private val secrets: SecretStore,
    private val scope: CoroutineScope,
    packageName: String,
) {
    /** The manifest's address for [DriveReturnActivity]: fixed when Ferry is built, unlike a client ID. */
    private val redirect = "$packageName:/oauth2redirect"
    private val mutableState = MutableStateFlow(DriveState())
    val state: StateFlow<DriveState> = mutableState.asStateFlow()

    /** Google answered: a screen that shows how it goes is opened if none is there. Whoever opens it clears this. */
    val answered = MutableStateFlow(false)
    private val one = Mutex()
    private var waiting: DriveSignIn? = null
    private val badId = Problem(R.string.drive_bad_id, R.string.drive_bad_id_advice, "app.drive.client-id")

    fun begin() {
        scope.launch { quietly { one.withLock { resume() } } }
    }

    /** What the process before this one began, unless it is too old: the core then removes it. */
    private suspend fun resume(): DriveSignIn? {
        if (waiting == null) core.resumeDriveSignIn()?.let(::await)
        return waiting
    }

    private fun await(begun: DriveSignIn) {
        waiting = begun
        scope.launch {
            delay(LIFE)
            one.withLock { if (waiting === begun) drop() }
        }
    }

    private fun drop() {
        waiting?.let { core.cancelDriveSignIn(it.id) }
        waiting = null
        mutableState.update { if (it.stage == DriveStage.WAITING) it.copy(stage = DriveStage.IDLE) else it }
    }

    /**
     * Begins a sign-in and returns the page to open, or `null` when it could
     * not begin. With an account, it signs in again with the client it has.
     */
    suspend fun start(
        clientId: String,
        account: Long? = null,
    ): String? =
        one.withLock {
            if (state.value.busy) return null
            drop()
            if (account == null && GoogleClientId.find(clientId)?.value != clientId) {
                mutableState.value = DriveState(problem = badId)
                return null
            }
            mutableState.value = DriveState(stage = DriveStage.WAITING)
            try {
                core
                    .beginDriveSignIn(
                        DriveSignInDraft(
                            clientId = clientId,
                            clientSecret = null,
                            redirect = DriveRedirect.Custom(redirect),
                            accountId = account,
                            loginHint = null,
                            keep = true,
                        ),
                    ).also(::await)
                    .url
            } catch (stopped: CancellationException) {
                drop()
                throw stopped
            } catch (error: Exception) {
                failed(error)
                null
            }
        }

    /** No app on this phone could show Google's page. */
    suspend fun noBrowser() =
        one.withLock {
            drop()
            mutableState.update {
                it.copy(
                    stage = DriveStage.IDLE,
                    problem = Problem(R.string.drive_no_browser, R.string.drive_no_browser_advice, "app.no-app"),
                )
            }
        }

    /**
     * Ferry is in front again and Google has not answered. The sign-in stays
     * open: the browser may be an app of its own, with the page still in it.
     */
    fun cameBack() =
        mutableState.update {
            if (it.stage == DriveStage.WAITING) it.copy(stage = DriveStage.IDLE, closed = true) else it
        }

    /** The person left the screen: the sign-in is over. One that Google has answered goes on. */
    fun cancel() {
        scope.launch { one.withLock { drop() } }
        mutableState.update { if (it.busy) it else DriveState() }
    }

    /** Whether an address the browser came back to answers the sign-in under way. If so, it is finished from here. */
    suspend fun receive(address: String): Boolean =
        one.withLock {
            val begun = runCatching { resume() }.getOrNull() ?: return false
            if (!answers(address, begun)) return false
            waiting = null
            mutableState.value = DriveState(stage = DriveStage.SIGNING_IN)
            answered.value = true
            scope.launch { finish(begun, address) }
            true
        }

    private fun answers(
        address: String,
        begun: DriveSignIn,
    ): Boolean {
        val state = stateOf(begun.url) ?: return false
        return address.startsWith("$redirect?") && stateOf(address) == state
    }

    private fun stateOf(address: String) =
        address
            .substringAfter('?', "")
            .substringBefore('#')
            .split('&')
            .firstOrNull { it.startsWith("state=") }
            ?.removePrefix("state=")
            ?.ifEmpty { null }

    private suspend fun finish(
        begun: DriveSignIn,
        address: String,
    ) {
        try {
            val account = core.completeDriveSignIn(begun.id, address)
            // From here the core has the client ID with the account.
            quietly { keep(null) }
            if (connection(account) == null) {
                add(account)
            } else {
                mutableState.update { it.copy(stage = DriveStage.IDLE) }
            }
        } catch (error: Exception) {
            failed(error)
        }
    }

    /** Adds the Drive of an account that is signed in and has no connection yet. */
    fun use(account: AccountRecord) {
        if (state.value.busy) return
        scope.launch { add(account) }
    }

    /** The connection of an account and the location at the top of its Drive, then the proof that it works. */
    private suspend fun add(account: AccountRecord) {
        mutableState.value = DriveState(stage = DriveStage.ADDING)
        try {
            val name = name(account)
            val settings = ConnectionSettings.GoogleDrive(DriveSettings(rootFolderId = null))
            val connection = core.addConnection(ConnectionDraft(name, settings, null, account.id))
            val location =
                try {
                    core.addLocation(LocationDraft(name, connection.id, "", null, createFolder = false, probe = true))
                } catch (error: Exception) {
                    // A connection with no location would be nowhere to be seen.
                    quietly { core.removeConnection(connection.id) }
                    throw error
                }
            mutableState.update { it.copy(location = location.id) }
        } catch (error: Exception) {
            val fault = DriveFault.of(error)
            mutableState.update {
                it.copy(
                    stage = DriveStage.IDLE,
                    fault = fault,
                    problem =
                        fault?.problem(error) ?: said(R.string.drive_not_added, R.string.drive_not_added_advice, error),
                )
            }
            return
        }
        test()
    }

    /**
     * Lists the top of the new location, from Google: the proof that the client, the sign-in and the Drive API
     * all work, and the one place where a project without the Drive API is found out.
     */
    suspend fun test() {
        val location = state.value.location ?: return
        mutableState.update { it.copy(stage = DriveStage.LISTING, problem = null, fault = null) }
        try {
            val page =
                core.browse(BrowseRequest(location, "", null, null, BrowseMode.REFRESH, offset = 0u, limit = PAGE))
            mutableState.update { it.copy(stage = DriveStage.CONNECTED, items = page.total.toInt()) }
        } catch (error: Exception) {
            val fault = DriveFault.of(error)
            mutableState.update {
                it.copy(
                    stage = DriveStage.IDLE,
                    fault = fault,
                    problem =
                        fault?.problem(error)
                            ?: said(R.string.drive_not_listed, R.string.drive_not_listed_advice, error),
                )
            }
        }
    }

    fun testAgain() {
        if (!state.value.busy) scope.launch { test() }
    }

    private fun failed(error: Exception) {
        val detail = error.asFerry().detail()
        val fault = DriveFault.of(error)
        val problem =
            when {
                error.isCancelled() -> {
                    said(R.string.drive_declined, R.string.drive_declined_advice, error)
                }

                fault != null -> {
                    fault.problem(error)
                }

                // An account kept without its client: it needs the ID once more.
                detail.code == "drive.client.missing" -> {
                    badId
                }

                error.asFerry().kind() == ErrorKind.AUTH -> {
                    said(R.string.drive_refused, R.string.drive_refused_advice, error)
                }

                else -> {
                    error.problem()
                }
            }
        mutableState.update { it.copy(stage = DriveStage.IDLE, problem = problem, fault = fault) }
    }

    private fun said(
        headline: Int,
        advice: Int,
        error: Exception,
    ) = Problem(headline, advice, error.asFerry().detail().code)

    // ----- Accounts -----

    suspend fun accounts(): List<AccountRecord> = core.accounts().filter { it.kind == AccountKind.GOOGLE }

    suspend fun connection(account: AccountRecord): ConnectionRecord? =
        core.connections().firstOrNull { it.kind == ConnectionKind.GOOGLE_DRIVE && it.accountId == account.id }

    /** "Google Drive", or with the address when there is more than one. */
    private suspend fun name(account: AccountRecord): String {
        val taken = core.connections().any { it.kind == ConnectionKind.GOOGLE_DRIVE && it.accountId != account.id }
        return if (taken && account.login != null) "$NAME (${account.login})" else NAME
    }

    /** Takes any connection out of Ferry, a Drive with its sign-in. */
    suspend fun remove(connection: ConnectionRecord) =
        when (connection.kind) {
            ConnectionKind.GOOGLE_DRIVE -> disconnect(connection)
            else -> core.removeConnection(connection.id)
        }

    /**
     * Takes a Drive out of Ferry: its locations, its connection, and the sign-in with its client.
     * All or nothing: while a sync or a vault uses any of it, nothing is removed, and once begun it is
     * finished, also when the screen that asked is closed. Half of it would leave the sign-in behind.
     */
    suspend fun disconnect(connection: ConnectionRecord) = withContext(NonCancellable) { takeOut(connection) }

    private suspend fun takeOut(connection: ConnectionRecord) {
        val locations = core.locations().filter { it.connectionId == connection.id && !it.hidden }
        if (locations.any { !core.locationUse(it.id).removable }) {
            throw FerryException.Conflict(ErrorDetail("location.in-use", false, null, null))
        }
        locations.forEach { core.removeLocation(it.id) }
        core.removeConnection(connection.id)
        val account = connection.accountId ?: return
        if (core.connections().any { it.accountId == account }) return
        // Google is told when it can be; without it the sign-in is removed from here all the same.
        quietly { core.driveSignOut(account) }
        core.removeAccount(account)
    }

    // ----- The client ID before there is an account -----

    /** Keeps an ID for the next visit, sealed like a password. After a sign-in the core has it with the account. */
    suspend fun keep(id: GoogleClientId?) = if (id == null) secrets.delete(SECRET) else secrets.set(SECRET, id.value)

    suspend fun kept(): GoogleClientId? = secrets.get(SECRET)?.let(GoogleClientId::find)

    companion object {
        private const val SECRET = "app.google-client"
        private const val NAME = "Google Drive"
        private const val PAGE = 200u
        private val LIFE = 10.minutes

        /** The page that opens an item of Drive that has no content of its own: a Google document. */
        fun page(id: String): Uri =
            Uri
                .Builder()
                .scheme("https")
                .authority("drive.google.com")
                .path("open")
                .appendQueryParameter("id", id)
                .build()
    }
}
