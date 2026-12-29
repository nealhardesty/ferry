package com.roadwaffle.ferry.words

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ending
import com.roadwaffle.ferry.runtime.RepositoriesState
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.RepoAutoSync
import uniffi.ferry_ffi.RepoChangeKind
import uniffi.ferry_ffi.RepoRecord
import uniffi.ferry_ffi.RepoSituation
import uniffi.ferry_ffi.RepoStatus
import java.net.URI
import java.net.URISyntaxException
import java.time.LocalDate

/** The git screens' sentences, in one place (SPEC §11). The same as on the iPhone. */
object GitWords {
    private const val REWRITTEN = "git.remote.rewritten"

    /** Both sides have something the other does not: there is one way out. */
    fun isConflict(code: String?): Boolean =
        code == "git.conflict" || code == "git.conflict.merges" || code == REWRITTEN

    fun isSignIn(code: String?): Boolean =
        code != null &&
            (
                code == "git.auth" || code.startsWith("store.auth") || code == "github.token.refused" ||
                    code == "github.account.missing"
            )

    /** Under its name in Browse: the branch, and what is wrong with it if anything is. */
    fun place(
        context: Context,
        repository: RepoRecord,
        state: RepositoriesState,
    ): String {
        val branch = state.statuses[repository.id]?.branch ?: repository.branch
        val wrong = repository.attention != null || state.statuses[repository.id]?.situation?.unusual() != null
        return if (wrong) "$branch · ${standing(context, repository, state)}" else branch
    }

    /** How a repository stands, in one line: "3 changes · 1 to push". */
    fun standing(
        context: Context,
        repository: RepoRecord,
        state: RepositoriesState,
    ): String {
        val status = state.statuses[repository.id]
        status?.situation?.unusual()?.let { return context.getString(it) }
        repository.attention?.let { return context.getString(attention(it)) }
        if (state.isBusy(repository.id)) return context.getString(R.string.git_syncing)
        status ?: return context.getString(R.string.git_unread)
        val parts = parts(context, status)
        return when {
            parts.isNotEmpty() -> parts.joinToString(" · ")
            repository.remoteUrl == null -> context.getString(R.string.git_only_here)
            status.upstream == null -> context.getString(R.string.git_not_pushed)
            else -> context.getString(R.string.git_no_changes)
        }
    }

    private fun parts(
        context: Context,
        status: RepoStatus,
    ): List<String> {
        val plurals = context.resources
        return buildList {
            val conflicted = status.conflicted.toInt()
            if (conflicted > 0) add(plurals.getQuantityString(R.plurals.conflicts, conflicted, conflicted))
            val changed = status.changed.toInt()
            if (changed > 0) add(plurals.getQuantityString(R.plurals.git_changes, changed, changed))
            if (status.ahead > 0u) add(context.getString(R.string.git_to_push, status.ahead.toInt()))
            if (status.behind > 0u) add(context.getString(R.string.git_to_pull, status.behind.toInt()))
        }
    }

    @StringRes
    fun attention(code: String): Int =
        when {
            code == REWRITTEN -> R.string.git_attention_replaced
            isConflict(code) -> R.string.git_attention_both
            isSignIn(code) -> R.string.git_attention_sign_in
            else -> R.string.git_attention_failed
        }

    /** What a repository is in the middle of, when the Sync button cannot help. */
    @StringRes
    fun RepoSituation.unusual(): Int? =
        when (this) {
            RepoSituation.NORMAL, RepoSituation.NO_COMMITS -> null
            RepoSituation.DETACHED -> R.string.git_state_detached
            RepoSituation.MERGE -> R.string.git_state_merge
            RepoSituation.REBASE -> R.string.git_state_rebase
            RepoSituation.OTHER -> R.string.git_state_other
        }

    fun ending(
        context: Context,
        ending: Ending,
    ): String {
        if (ending is Ending.Pushed) return context.getString(R.string.git_pushed_to, ending.branch)
        if (ending is Ending.Committed) return context.getString(R.string.git_committed)
        if (ending !is Ending.Synced) return context.getString(R.string.git_stopped)
        val plurals = context.resources

        fun part(
            words: Int,
            count: UInt,
        ) = count.toInt().takeIf { it > 0 }?.let { plurals.getQuantityString(words, it, it) }
        return listOfNotNull(
            part(R.plurals.git_ended_committed, ending.report.committedFiles),
            part(R.plurals.git_ended_pulled, ending.report.pulled),
            part(R.plurals.git_ended_pushed, ending.report.pushed),
        ).joinToString(" · ").ifEmpty { context.getString(R.string.git_up_to_date) }
    }

    @StringRes
    fun RepoChangeKind.words(): Int =
        when (this) {
            RepoChangeKind.ADDED -> R.string.git_kind_new
            RepoChangeKind.MODIFIED, RepoChangeKind.TYPE_CHANGED -> R.string.git_kind_changed
            RepoChangeKind.DELETED -> R.string.git_kind_deleted
            RepoChangeKind.RENAMED -> R.string.git_kind_renamed
            RepoChangeKind.CONFLICTED -> R.string.git_kind_conflict
        }

    @DrawableRes
    fun RepoChangeKind.icon(): Int =
        when (this) {
            RepoChangeKind.ADDED -> R.drawable.ic_add_circle
            RepoChangeKind.MODIFIED, RepoChangeKind.TYPE_CHANGED -> R.drawable.ic_edit
            RepoChangeKind.DELETED -> R.drawable.ic_do_not_disturb_on
            RepoChangeKind.RENAMED -> R.drawable.ic_arrow_circle_right
            RepoChangeKind.CONFLICTED -> R.drawable.ic_warning
        }

    /** What a sync that found both sides changed says: what happened. */
    @StringRes
    fun conflictTitle(code: String?): Int =
        when (code) {
            REWRITTEN -> R.string.error_git_remote_rewritten
            "git.conflict.merges" -> R.string.error_git_conflict_merges
            else -> R.string.git_conflict_title
        }

    fun autoSync(
        context: Context,
        setting: RepoAutoSync,
    ): String =
        when (setting) {
            is RepoAutoSync.Off -> {
                context.getString(R.string.when_never)
            }

            is RepoAutoSync.OnChange -> {
                context.getString(R.string.git_auto_changes)
            }

            is RepoAutoSync.Every -> {
                val minutes = setting.minutes.toInt()
                if (minutes % MINUTES == 0) {
                    context.resources.getQuantityString(R.plurals.every_hours, minutes / MINUTES, minutes / MINUTES)
                } else {
                    context.resources.getQuantityString(R.plurals.every_minutes, minutes, minutes)
                }
            }

            is RepoAutoSync.Daily -> {
                context.getString(R.string.when_daily)
            }
        }

    private const val MINUTES = 60

    /** The branch a conflict's work is offered: "pixel-9-2026-12-29", and with a number when that is taken. */
    fun exitBranch(
        device: String,
        day: LocalDate,
        taken: Set<String>,
    ): String {
        val plain =
            device
                .lowercase()
                .map { if (it in 'a'..'z' || it in '0'..'9') it else '-' }
                .joinToString("")
                .split('-')
                .filter { it.isNotEmpty() }
                .joinToString("-")
        val base = "${plain.ifEmpty { "ferry" }}-$day"
        return (sequenceOf(base) + generateSequence(2) { it + 1 }.map { "$base-$it" }).first { !isTaken(it, taken) }
    }

    /** Git keeps a branch as a file, and this phone does not tell `Notes` from `notes`. */
    private fun isTaken(
        name: String,
        taken: Set<String>,
    ) = taken.any { it.equals(name, ignoreCase = true) }

    private val refusedInNames = Regex("""[ ~^:?*\[\\\p{Cntrl}]|\.\.|@\{|//|^[/.-]|/\.|[/.]$|\.lock$""")

    /** Why a branch cannot have this name, or `null`: git's own rules, the ones a person can run into. */
    @StringRes
    fun refusal(
        name: String,
        taken: Set<String>,
    ): Int? =
        when {
            name.isEmpty() -> null
            isTaken(name, taken) -> R.string.git_branch_taken
            refusedInNames.containsMatchIn(name) -> R.string.git_branch_rules
            else -> null
        }
}

/** An address somebody typed or pasted for a repository. */
object GitAddress {
    /** As git wants it, with https added when it was left off. `null`: not one Ferry can use (SPEC §11.1). */
    fun normalized(typed: String): String? {
        val text = typed.trim()
        if (text.isEmpty() || text.any { it.isWhitespace() }) return null
        val whole = if ("://" in text) text else "https://$text"
        val uri = uri(whole) ?: return null
        val isPlain = uri.scheme.equals("https", ignoreCase = true) && uri.rawUserInfo == null
        return whole.takeIf { isPlain && !uri.host.isNullOrEmpty() && uri.path.orEmpty().length > 1 }
    }

    /** Whether it is an address for SSH, which has an answer of its own. */
    fun isSsh(typed: String): Boolean {
        val text = typed.trim().lowercase()
        return text.startsWith("ssh://") || ("@" in text && "://" !in text)
    }

    /** The folder's name git would give it. */
    fun folderName(address: String): String {
        val last = address.trimEnd('/').substringAfterLast('/')
        return if (last.endsWith(".git", ignoreCase = true)) last.dropLast(".git".length) else last
    }

    fun host(address: String): String? = uri(address)?.host

    fun isGitHub(address: String): Boolean = uri(address)?.host.equals("github.com", ignoreCase = true)

    /** Whether it is on this network, which Android 17 asks about: a private number, or a name no public server has. */
    fun isLocal(address: String): Boolean {
        val host = uri(address)?.host?.trim('[', ']')?.lowercase() ?: return false
        val parts = host.split('.').map { it.toIntOrNull() }
        if (parts.size == IPV4_PARTS && null !in parts) {
            val (first, second) = parts.filterNotNull()
            return first in listOf(10, 127) || (first == 192 && second == 168) || (first == 172 && second in 16..31) ||
                (first == 169 && second == 254)
        }
        if (':' in
            host
        ) {
            return host == "::1" || host.startsWith("fe8") || host.startsWith("fc") || host.startsWith("fd")
        }
        return '.' !in host || LOCAL_ENDS.any { host.endsWith(it) }
    }

    private const val IPV4_PARTS = 4
    private val LOCAL_ENDS = listOf(".local", ".lan", ".home", ".internal", ".home.arpa")

    private fun uri(text: String): URI? =
        try {
            URI(text)
        } catch (_: URISyntaxException) {
            null
        }
}

/** The words for what can go wrong with a repository and with GitHub (SPEC §22.4), by the core's codes. */
internal fun gitError(
    code: String,
    kind: ErrorKind,
): Pair<Int, Int>? {
    if (!code.startsWith("git.") && !code.startsWith("github.")) return null
    return gitCodes[code]
        ?: (R.string.error_git_state_unfinished to R.string.error_git_state_unfinished_advice)
            .takeIf { code.startsWith("git.state.") }
        // The general advice speaks of folders, which would mislead here.
        ?: gitKinds[kind]
}

private val gitKinds: Map<ErrorKind, Pair<Int, Int>> =
    mapOf(
        ErrorKind.AUTH to (R.string.error_git_auth to R.string.error_git_auth_advice),
        ErrorKind.UNREACHABLE to (R.string.error_git_unreachable to R.string.error_git_unreachable_advice),
        ErrorKind.NOT_FOUND to (R.string.error_git_gone to R.string.error_git_gone_advice),
        ErrorKind.PERMISSION to (R.string.error_git_not_allowed to R.string.error_git_not_allowed_advice),
        ErrorKind.CONFLICT to (R.string.error_git_changed to R.string.error_git_changed_advice),
        ErrorKind.UNSUPPORTED to (R.string.error_git_cannot to R.string.error_git_cannot_advice),
    )

private val gitCodes: Map<String, Pair<Int, Int>> =
    mapOf(
        "git.auth" to (R.string.error_git_auth to R.string.error_git_auth_advice),
        "git.busy" to (R.string.error_git_busy to R.string.error_git_busy_advice),
        "git.remote.missing" to (R.string.error_git_remote_missing to R.string.error_git_remote_missing_advice),
        "git.remote.other" to (R.string.error_git_remote_other to R.string.error_git_remote_other_advice),
        "git.remote.emptied" to (R.string.error_git_remote_emptied to R.string.error_git_remote_emptied_advice),
        "git.names.same" to (R.string.error_git_names_same to R.string.error_git_names_same_advice),
        "git.remote.ssh" to (R.string.error_git_remote_ssh to R.string.error_git_remote_ssh_advice),
        "git.remote.invalid" to (R.string.error_git_remote_invalid to R.string.error_git_remote_invalid_advice),
        "git.remote.not-found" to (R.string.error_git_remote_not_found to R.string.error_git_remote_not_found_advice),
        "github.not-found" to (R.string.error_git_remote_not_found to R.string.error_git_remote_not_found_advice),
        "git.remote.refused" to (R.string.error_git_remote_refused to R.string.error_git_remote_refused_advice),
        "git.remote.rewritten" to (R.string.error_git_remote_rewritten to R.string.error_git_remote_rewritten_advice),
        "git.remote.odd-answer" to
            (R.string.error_git_remote_odd_answer to R.string.error_git_remote_odd_answer_advice),
        "git.redirect" to (R.string.error_git_redirect to R.string.error_git_redirect_advice),
        "git.clone.exists" to (R.string.error_git_clone_exists to R.string.error_git_clone_exists_advice),
        "git.clone.name" to (R.string.error_git_clone_name to R.string.error_git_clone_name_advice),
        "git.place" to (R.string.error_git_place to R.string.error_git_place_advice),
        "git.repo.exists" to (R.string.error_git_repo_exists to R.string.error_git_repo_exists_advice),
        "git.repo.missing" to (R.string.error_git_repo_missing to R.string.error_git_repo_missing_advice),
        "git.open.not-a-repository" to
            (R.string.error_git_open_not_a_repository to R.string.error_git_open_not_a_repository_advice),
        "git.open.unsupported" to (R.string.error_git_open_unsupported to R.string.error_git_open_unsupported_advice),
        "git.state.detached" to (R.string.error_git_state_detached to R.string.error_git_state_detached_advice),
        "git.state.conflicts" to (R.string.error_git_state_conflicts to R.string.error_git_state_conflicts_advice),
        "git.conflict" to (R.string.error_git_conflict to R.string.error_git_conflict_advice),
        "git.conflict.merges" to (R.string.error_git_conflict_merges to R.string.error_git_conflict_merges_advice),
        "git.switch.changes" to (R.string.error_git_switch_changes to R.string.error_git_switch_changes_advice),
        "git.pull.changes" to (R.string.error_git_pull_changes to R.string.error_git_pull_changes_advice),
        "git.pull.diverged" to (R.string.error_git_pull_diverged to R.string.error_git_pull_diverged_advice),
        "git.push.behind" to (R.string.error_git_pull_diverged to R.string.error_git_pull_diverged_advice),
        "git.push.rejected" to (R.string.error_git_push_rejected to R.string.error_git_push_rejected_advice),
        "git.push.workflow" to (R.string.error_git_push_workflow to R.string.error_git_push_workflow_advice),
        "git.upstream.gone" to (R.string.error_git_upstream_gone to R.string.error_git_upstream_gone_advice),
        "git.branch.exists" to (R.string.error_git_branch_exists to R.string.error_git_branch_exists_advice),
        "git.branch.invalid" to (R.string.error_git_branch_invalid to R.string.error_git_branch_invalid_advice),
        "git.branch.missing" to (R.string.error_git_branch_missing to R.string.error_git_branch_missing_advice),
        "git.commit.nothing" to (R.string.error_git_commit_nothing to R.string.error_git_commit_nothing_advice),
        "git.commit.message" to (R.string.error_git_commit_message to R.string.error_git_commit_message_advice),
        "git.commit.lfs" to (R.string.error_git_commit_lfs to R.string.error_git_commit_lfs_advice),
        "git.commit.unreadable" to
            (R.string.error_git_commit_unreadable to R.string.error_git_commit_unreadable_advice),
        "git.identity.missing" to (R.string.error_git_identity_missing to R.string.error_git_identity_missing_advice),
        "git.discard.nothing" to (R.string.error_git_discard_nothing to R.string.error_git_discard_nothing_advice),
        "git.discard.missing" to (R.string.error_git_discard_missing to R.string.error_git_discard_missing_advice),
        "git.corrupt" to (R.string.error_git_corrupt to R.string.error_git_corrupt_advice),
        "github.client.missing" to
            (R.string.error_github_client_missing to R.string.error_github_client_missing_advice),
        "github.sign-in.unavailable" to
            (R.string.error_github_sign_in_unavailable to R.string.error_github_sign_in_unavailable_advice),
        "git.commit.too-large" to (R.string.error_git_commit_too_large to R.string.error_git_commit_too_large_advice),
        "github.sign-in.denied" to
            (R.string.error_github_sign_in_denied to R.string.error_github_sign_in_denied_advice),
        "github.sign-in.expired" to
            (R.string.error_github_sign_in_expired to R.string.error_github_sign_in_expired_advice),
        "github.token.refused" to (R.string.error_github_token_refused to R.string.error_github_token_refused_advice),
        "github.account.missing" to
            (R.string.error_github_account_missing to R.string.error_github_account_missing_advice),
        "github.not-github" to (R.string.error_github_not_github to R.string.error_github_not_github_advice),
        "github.permission" to (R.string.error_github_permission to R.string.error_github_permission_advice),
        "github.rate-limited" to (R.string.error_github_rate_limited to R.string.error_github_rate_limited_advice),
        "github.pull-request.refused" to
            (R.string.error_github_pull_request_refused to R.string.error_github_pull_request_refused_advice),
        "github.pull-request.exists" to
            (R.string.error_github_pull_request_exists to R.string.error_github_pull_request_exists_advice),
        "github.pull-request.nothing" to
            (R.string.error_github_pull_request_nothing to R.string.error_github_pull_request_nothing_advice),
        "github.unavailable" to (R.string.error_github_unavailable to R.string.error_github_unavailable_advice),
    )
