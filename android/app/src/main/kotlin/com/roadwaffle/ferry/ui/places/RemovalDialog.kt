package com.roadwaffle.ferry.ui.places

import android.content.Context
import android.icu.text.ListFormatter
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.RemovalPlan
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionKind

/**
 * The one question before something leaves Ferry: it names everything that goes along, and its button says so too
 * (SPEC §16.2). Nothing that was asked for ends in a refusal.
 */
@Composable
fun RemovalDialog(
    ferry: Ferry,
    what: Removing?,
    onDismiss: () -> Unit,
    onRemoved: () -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var plan by remember { mutableStateOf<RemovalPlan?>(null) }
    var stopped by remember { mutableStateOf<RemovalPlan.Stopped?>(null) }
    var again by remember { mutableStateOf<Removing?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(what, tries) {
        plan = null
        val asked = what ?: again ?: return@LaunchedEffect
        try {
            plan = RemovalPlan.make(ferry.core, asked)
            if (plan == null) onDismiss()
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            problem = error.problem()
            onDismiss()
        }
    }
    val comesBack = stringResource(R.string.removal_comes_back)
    plan?.let { shown ->
        Question(
            stringResource(R.string.removal_title, shown.name),
            lines(context, shown) + listOfNotNull(comesBack.takeIf { shown.comesBack(ferry) }),
            action(context, shown),
            onDismiss = {
                plan = null
                again = null
                onDismiss()
            },
        ) {
            scope.launch {
                try {
                    ferry.places.leave(shown.locations.map { it.id })
                    shown.carryOut(ferry.core) { ferry.removeConnection(it) }
                    onRemoved()
                } catch (part: RemovalPlan.Stopped) {
                    again = shown.what
                    stopped = part
                } finally {
                    ferry.places.reload()
                    ferry.syncs.reload()
                }
            }
            plan = null
            onDismiss()
        }
    }
    stopped?.let { part ->
        val why = part.cause?.problem()
        Question(
            stringResource(R.string.removal_stopped_title),
            listOfNotNull(
                why?.let { stringResource(it.headline) },
                part.removed
                    .ifEmpty { null }
                    ?.let { stringResource(R.string.removal_went, list(it.map { step -> words(context, step) })) },
                stringResource(R.string.removal_left, list(part.left.map { words(context, it) })),
                stringResource(R.string.removal_untouched),
                why?.let { stringResource(R.string.details, it.code) },
            ),
            stringResource(R.string.try_again),
            onDismiss = {
                stopped = null
                again = null
            },
        ) {
            stopped = null
            tries += 1
        }
    }
    ProblemDialog(problem, { problem = null })
}

/** Ferry adds this phone and every card by itself, and keeps them away once they were removed. */
private fun RemovalPlan.comesBack(ferry: Ferry): Boolean =
    what is Removing.Location &&
        ferry.places.state.value
            .location(what.id)
            ?.let(ferry.places::comesBack) == true

@Composable
private fun Question(
    title: String,
    lines: List<String>,
    confirm: String,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    modifier = Modifier.testTag("removal"),
    confirmButton = {
        TextButton(onConfirm, Modifier.testTag("removal-confirm")) {
            Text(confirm, color = MaterialTheme.colorScheme.error)
        }
    },
    dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    title = {
        AwayFromFold()
        Text(title)
    },
    text = { Text(lines.joinToString("\n\n"), Modifier.verticalScroll(rememberScrollState())) },
)

private fun list(parts: List<String>): String = ListFormatter.getInstance().format(parts)

/** The button that does it: "Remove Location and 2 Syncs". */
private fun action(
    context: Context,
    plan: RemovalPlan,
): String {
    val what =
        when (plan.what) {
            is Removing.Location -> R.string.removal_location
            is Removing.Connection -> R.string.removal_connection
            is Removing.Vault -> R.string.removal_vault
        }
    val counts =
        listOf(R.plurals.removal_syncs to plan.syncs.size, R.plurals.removal_vaults to plan.vaults.size)
            .filter { it.second > 0 }
            .map { (words, count) -> context.resources.getQuantityString(words, count, count) }
    return list(listOf(context.getString(what)) + counts)
}

private fun lines(
    context: Context,
    plan: RemovalPlan,
): List<String> {
    fun several(
        words: Int,
        items: List<RemovalPlan.Named>,
    ): String? {
        if (items.isEmpty()) return null
        val shown = items.take(MOST).map { context.getString(R.string.removal_named, it.name) }
        val more = items.size - shown.size
        val rest =
            if (more >
                0
            ) {
                listOf(context.resources.getQuantityString(R.plurals.removal_more, more, more))
            } else {
                emptyList()
            }
        return context.resources.getQuantityString(words, items.size, items.size, list(shown + rest))
    }

    fun each(
        words: Int,
        items: List<RemovalPlan.Named>,
    ) = items.take(MOST).map { context.getString(words, it.name) }
    val others =
        listOfNotNull(
            several(R.plurals.removal_on_it, plan.otherLocations),
            several(R.plurals.removal_sync_uses, plan.syncs),
            several(R.plurals.removal_running, plan.running),
        ) + each(R.string.removal_vault_line, plan.vaults) +
            each(R.string.removal_repository_line, plan.repositories)
    val ends =
        if (plan.what is Removing.Vault) {
            listOf(R.string.removal_vault_end)
        } else {
            listOfNotNull(
                R.string.removal_no_file,
                R.string.removal_trash.takeIf { plan.syncs.isNotEmpty() },
                when {
                    plan.connection?.kind == ConnectionKind.GOOGLE_DRIVE -> R.string.removal_drive
                    plan.connection?.hasSecret == true -> R.string.removal_password
                    else -> null
                },
            )
        }
    return others + ends.map(context::getString)
}

private const val MOST = 4

private fun words(
    context: Context,
    step: RemovalPlan.Step,
): String =
    context.getString(
        when (step.kind) {
            RemovalPlan.Kind.SYNC -> R.string.removal_step_sync
            RemovalPlan.Kind.VAULT -> R.string.removal_step_vault
            RemovalPlan.Kind.LOCATION -> R.string.removal_step_location
            RemovalPlan.Kind.CONNECTION -> R.string.removal_step_connection
        },
        step.name,
    )
