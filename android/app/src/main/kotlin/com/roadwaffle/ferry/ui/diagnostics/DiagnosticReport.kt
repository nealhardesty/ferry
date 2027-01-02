package com.roadwaffle.ferry.ui.diagnostics

import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.os.Debug
import android.os.Environment
import com.roadwaffle.ferry.BuildConfig
import com.roadwaffle.ferry.runtime.Allowance
import com.roadwaffle.ferry.runtime.Notices
import com.roadwaffle.ferry.runtime.ProcessExit
import com.roadwaffle.ferry.runtime.WakeEntry
import com.roadwaffle.ferry.words.asFerry
import uniffi.ferry_ffi.BuildInfo
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DatabaseReport
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.RepoRecord
import uniffi.ferry_ffi.SelfTestStep
import uniffi.ferry_ffi.StartReport
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultStatus
import uniffi.ferry_ffi.buildInfo
import java.time.Instant
import java.time.temporal.ChronoUnit
import java.util.Locale

/** What the report says of the phone and of this copy of Ferry on it, without the phone's own name. */
data class PhoneFacts(
    val model: String,
    val system: String,
    val language: String,
    val memoryKb: Long,
    val network: String,
    val filesAllowed: Boolean,
    val noticesAllowed: Boolean,
    val allowance: Allowance,
    val exits: List<ProcessExit>,
    val wakes: List<WakeEntry>,
    val isDebug: Boolean,
) {
    companion object {
        fun now(
            context: Context,
            network: String,
            wakes: List<WakeEntry>,
        ) = PhoneFacts(
            model = "${Build.MANUFACTURER} ${Build.MODEL}",
            system = "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})",
            language = Locale.getDefault().toLanguageTag(),
            memoryKb = Debug.getPss(),
            network = network,
            filesAllowed = Environment.isExternalStorageManager(),
            noticesAllowed = Notices.isAllowed(context),
            allowance = Allowance.now(context),
            exits = Allowance.exits(context),
            wakes = wakes,
            isDebug = BuildConfig.DEBUG,
        )
    }
}

/**
 * The page a person can send when something keeps going wrong (SPEC §16.2, §22.4). **It names nothing of theirs:**
 * no location, connection, vault, sync or repository by name, no path, no address, no user name, no file. Only how
 * many there are, of which kind and in which state, and the codes of what failed. In English whatever the phone
 * speaks: it is read by whoever is asked for help.
 */
object DiagnosticReport {
    const val PROMISE = "No names, paths, addresses or file contents are in this report."

    /** What cannot be read is said by its code, and the rest is still written. */
    suspend fun write(
        core: CoreInterface,
        phone: PhoneFacts,
        tests: Collection<SelfTestStep>,
        now: Instant = Instant.now(),
    ): String {
        val gaps = mutableListOf<String>()

        suspend fun <T> read(
            what: String,
            ask: suspend () -> List<T>,
        ): List<T> =
            try {
                ask()
            } catch (error: Exception) {
                gaps += "$what: ${code(error.asFerry().detail().code)}"
                emptyList()
            }

        val locations = read("locations") { core.locations() }
        val connections = read("connections") { core.connections() }
        val vaults = read("vaults") { core.vaults() }
        val syncs = read("syncs") { core.syncs() }
        val repositories = read("repositories") { core.repos() }
        val database = read("database") { listOf(core.databaseReport(false)) }.flatMap(::lines)
        val start = read("last start") { listOf(core.startReport()) }.flatMap(::lines)
        val log =
            read(
                "log",
            ) { listOf(core.logInfo()) }.map { "${it.files} files, ${it.bytes / KB.toULong()} KB, ${code(it.detail)}" }

        return buildString {
            fun section(
                title: String,
                rows: List<String>,
                none: String = "none",
            ) {
                appendLine(title)
                rows.ifEmpty { listOf(none) }.forEach { appendLine("  $it") }
                appendLine()
            }
            appendLine("Ferry diagnostic report")
            appendLine()
            section("App", app(buildInfo(), phone) + "written: ${now.truncatedTo(ChronoUnit.SECONDS)}")
            section("Device", listOf("model: ${phone.model}", "system: ${phone.system}", "language: ${phone.language}"))
            section("Now", now(phone))
            section("In the background", background(phone, now.toEpochMilli()))
            section(
                "Ferry ended before",
                phone.exits.map {
                    "${Instant.ofEpochMilli(it.atMs).truncatedTo(ChronoUnit.SECONDS)}: ${exitCode(it.reason)}"
                },
            )
            section("Database", database, "not read")
            section("Last start", start, "not read")
            section("Log", log, "not read")
            section("Self-test", tests.map(::line), "not run in this session")
            section("Locations (${locations.size})", locations.map(::line))
            section("Connections (${connections.size})", connections.map(::line))
            section("Vaults (${vaults.size})", vaults.map(::line))
            section("Syncs (${syncs.size})", syncs.map(::line))
            section("Repositories (${repositories.size})", repositories.map(::line))
            if (gaps.isNotEmpty()) section("Could not be read", gaps)
            appendLine(PROMISE)
        }
    }

    private fun app(
        build: BuildInfo,
        phone: PhoneFacts,
    ) = listOf(
        "version: ${build.version}" + build.build?.let { " ($it)" }.orEmpty() + if (phone.isDebug) ", debug" else "",
        "commit: ${build.commit ?: "unknown"}",
    )

    private fun now(phone: PhoneFacts) =
        listOf(
            "core: running",
            "memory in use: ${phone.memoryKb / KB} MB",
            "network: ${phone.network}",
            "files on this phone: ${allowed(phone.filesAllowed)}",
            "notifications: ${allowed(phone.noticesAllowed)}",
        )

    private fun allowed(yes: Boolean) = if (yes) "allowed" else "not allowed"

    private fun background(
        phone: PhoneFacts,
        now: Long,
    ): List<String> {
        val week = phone.wakes.filter { it.startedMs >= now - WEEK_MS }
        val lines =
            mutableListOf(
                "while the phone sleeps: ${allowed(phone.allowance.asleep)}",
                "background use: ${allowed(!phone.allowance.restricted)}",
                "standby bucket: ${phone.allowance.bucket}",
                "Battery Saver: ${if (phone.allowance.batterySaver) "on" else "off"}",
                "Data Saver: ${if (phone.allowance.dataSaver) "on" else "off"}",
                "started in the last 7 days: ${week.size}, ran a sync: ${week.count { it.ran.isNotEmpty() }}, " +
                    "cut off: ${week.count { it.cutOff || it.stop != null || it.exit != null }}",
            )
        counted(week.mapNotNull { it.stop?.toString() })?.let { lines += "stopped by Android, by reason: $it" }
        counted(week.mapNotNull { it.exit?.let(::exitCode) })?.let { lines += "ended in the middle: $it" }
        counted(week.flatMap { it.ran }.mapNotNull { it.errorCode?.let(::code) })?.let { lines += "failed: $it" }
        counted(week.flatMap { it.waiting }.map { code(it.reason) })?.let { lines += "waited: $it" }
        return lines
    }

    /** "offline 3, locked 1". */
    private fun counted(codes: List<String>): String? =
        codes
            .groupingBy { it }
            .eachCount()
            .entries
            .sortedByDescending { it.value }
            .joinToString(", ") { "${it.key} ${it.value}" }
            .ifEmpty { null }

    private fun lines(database: DatabaseReport) =
        listOf(
            "integrity: " + if (database.sound) "sound" else "DAMAGED (${database.problems.size} problems)",
            "schema: ${database.schemaVersion}",
            "sqlite: ${database.sqliteVersion}, ${database.journalMode}",
            "size: ${(database.fileBytes + database.walBytes) / KB.toULong()} KB",
            "rows: " + database.tables.joinToString(", ") { "${it.name} ${it.rows}" },
        )

    private fun lines(start: StartReport) =
        listOf(
            when {
                start.databaseCreated -> {
                    "database: created"
                }

                start.schemaBefore != start.schemaNow -> {
                    "database: upgraded, ${start.schemaBefore} to ${start.schemaNow}"
                }

                else -> {
                    "database: opened"
                }
            },
            "interrupted runs: ${start.interruptedRuns}, transfers: ${start.interruptedTransfers}",
            "migration backups: ${start.migrationBackups.size}, rows pruned: ${start.prunedRows}",
        )

    private fun line(step: SelfTestStep): String {
        val how = step.failure?.let { "FAILED (${code(it.detail().code)})" } ?: "passed"
        return "${step.check.name.lowercase()}: $how"
    }

    private fun line(location: LocationRecord) =
        listOfNotNull(
            "#${location.id}",
            location.kind.name.lowercase(),
            "through a connection".takeIf { location.connectionId != null },
            "inside of a vault".takeIf { location.vaultId != null },
            "kept out of the list".takeIf { location.hidden },
            "not yet probed".takeIf { location.abilities == null },
        ).joinToString(", ")

    private fun line(connection: ConnectionRecord) =
        listOfNotNull(
            "#${connection.id}",
            connection.kind.name.lowercase(),
            connection.state.name.lowercase(),
            connection.stateCode?.let(::code),
            "kind not in this build".takeIf { !connection.backendBuilt },
        ).joinToString(", ")

    private fun line(vault: VaultStatus) =
        listOfNotNull(
            "#${vault.vault.id}",
            if (vault.unlocked) "unlocked" else "locked",
            "skipping damaged files".takeIf { vault.skippingUnreadable },
            vault.cipher?.name?.lowercase(),
            "password kept".takeIf { vault.vault.keepPassword },
        ).joinToString(", ")

    private fun line(sync: SyncOverview): String {
        val last = sync.lastRun
        return listOfNotNull(
            "#${sync.sync.id}",
            sync.sync.settings.mode.name
                .lowercase(),
            if (sync.sync.settings.enabled) "on" else "off",
            "${sync.targets.size} other folder(s)",
            "running".takeIf { sync.running },
            if (last == null) "never run" else "last run: ${last.result?.name?.lowercase() ?: "unfinished"}",
            last?.errorCode?.let(::code),
            "${sync.openConflicts} open conflict(s)".takeIf { sync.openConflicts > 0u },
            "${sync.issues} issue(s)".takeIf { sync.issues > 0u },
            "a vault is skipping damaged files".takeIf { sync.skippingUnreadable },
        ).joinToString(", ")
    }

    private fun line(repository: RepoRecord) =
        "#${repository.id}, " + if (repository.lastSyncMs == null) "never synced" else "synced"

    /** A code of Ferry's own and nothing that stands behind it. What does not look like one is not written. */
    internal fun code(text: String): String =
        text.substringBefore(':').takeIf { it.length <= LONGEST && CODE.matches(it) } ?: "other"

    private val CODE = Regex("[a-z0-9_.-]+")
    private const val LONGEST = 64
    private const val KB = 1024L
    private const val WEEK_MS = 7 * 86_400_000L

    private fun exitCode(reason: Int): String =
        when (reason) {
            ApplicationExitInfo.REASON_LOW_MEMORY -> "low memory"
            ApplicationExitInfo.REASON_CRASH -> "crash"
            ApplicationExitInfo.REASON_CRASH_NATIVE -> "native crash"
            ApplicationExitInfo.REASON_ANR -> "did not answer"
            else -> "reason $reason"
        }
}
