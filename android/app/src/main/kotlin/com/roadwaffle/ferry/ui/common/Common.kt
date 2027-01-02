package com.roadwaffle.ferry.ui.common

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.aboveFold
import com.roadwaffle.ferry.words.Problem

@Composable
fun Symbol(
    @DrawableRes icon: Int,
    modifier: Modifier = Modifier,
    description: String? = null,
    tint: Color = LocalContentColor.current,
) = Icon(painterResource(icon), description, modifier, tint)

@Composable
fun SymbolButton(
    @DrawableRes icon: Int,
    @StringRes description: Int,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) = IconButton(onClick, modifier) { Symbol(icon, description = stringResource(description)) }

/** What a screen's bar begins with: Back, or beside a sidebar and in a card whatever stands there instead. */
@Composable
fun BackButton(
    onBack: () -> Unit,
    /** A step inside a screen, which always leads back to it. */
    inner: Boolean = false,
) = BarButtons(onBack, inner)

/** The heading over a group of rows. */
@Composable
fun SectionTitle(
    @StringRes text: Int,
    modifier: Modifier = Modifier,
) = Heading(stringResource(text), modifier)

/** The same, of a group that is named by what is in it. */
@Composable
fun Heading(
    text: String,
    modifier: Modifier = Modifier,
) = Text(
    text,
    modifier
        .fillMaxWidth()
        .padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 4.dp)
        .semantics { heading() },
    color = MaterialTheme.colorScheme.primary,
    style = MaterialTheme.typography.titleSmall,
)

/** A sentence under a group. */
@Composable
fun Note(
    text: String,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.onSurfaceVariant,
) = Text(
    text,
    modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
    color = color,
    style = MaterialTheme.typography.bodySmall,
)

/** For a row that is a switch as a whole: it is read aloud as one, with whether it is on. */
internal fun Modifier.switched(on: Boolean): Modifier =
    semantics {
        role = Role.Switch
        toggleableState = ToggleableState(on)
    }

/** One row: a symbol, a name, a line under it, and what can be done at its end. */
@Composable
fun Row(
    title: String,
    @DrawableRes icon: Int,
    modifier: Modifier = Modifier,
    detail: String? = null,
    tint: Color = MaterialTheme.colorScheme.onSurfaceVariant,
    detailColor: Color = MaterialTheme.colorScheme.onSurfaceVariant,
    onLongClick: (() -> Unit)? = null,
    onClick: (() -> Unit)? = null,
    lines: Int = 2,
    /** In the symbol's place, such as a picture of what the row is. */
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    /** In heavier letters, for the one that was looked for. */
    strong: Boolean = false,
) = ListItem(
    modifier =
        if (onClick == null) {
            modifier
        } else {
            modifier
                .then(if (onLongClick == null) Modifier else Modifier.rightClick(onMenu = onLongClick))
                .combinedClickable(onLongClick = onLongClick, onClick = onClick)
        },
    supportingContent = detail?.let { { Text(it, color = detailColor) } },
    leadingContent = leading ?: { Symbol(icon, tint = tint) },
    trailingContent = trailing,
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
) {
    Text(
        title,
        fontWeight = FontWeight.Bold.takeIf { strong },
        maxLines = lines,
        overflow = TextOverflow.Ellipsis,
    )
}

/** What an empty list says, with the one button that fills it. */
@Composable
fun EmptyState(
    @DrawableRes icon: Int,
    title: String,
    detail: String?,
    modifier: Modifier = Modifier,
    action: String? = null,
    /** Under the button, such as the way to its page in Help. */
    below: (@Composable () -> Unit)? = null,
    /** Last, so that a block after the call is what the button does, and never something that is drawn. */
    onAction: () -> Unit = {},
) = Empty({ EmptySymbol(icon) }, title, detail, modifier, action, below, onAction)

/** With a drawing in the symbol's place where there is room, never where something is wrong (SPEC §22.6). */
@Composable
internal fun EmptyState(
    drawing: Drawing,
    @DrawableRes icon: Int,
    title: String,
    detail: String?,
    modifier: Modifier = Modifier,
    action: String? = null,
    below: (@Composable () -> Unit)? = null,
    onAction: () -> Unit = {},
) = Empty(
    { if (hasRoomForDrawing()) Scene(drawing) else EmptySymbol(icon) },
    title,
    detail,
    modifier,
    action,
    below,
    onAction,
)

@Composable
private fun EmptySymbol(
    @DrawableRes icon: Int,
) = Symbol(icon, modifier = Modifier.size(48.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
private fun Empty(
    mark: @Composable () -> Unit,
    title: String,
    detail: String?,
    modifier: Modifier,
    action: String?,
    below: (@Composable () -> Unit)?,
    onAction: () -> Unit,
) = BoxWithConstraints(modifier.fillMaxSize().aboveFold()) {
    // Higher than its place, as with the largest letters, it scrolls; inside a list the list does that.
    val scrolls = if (constraints.hasBoundedHeight) Modifier.verticalScroll(rememberScrollState()) else Modifier
    Column(
        Modifier.fillMaxSize().then(scrolls).padding(32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        mark()
        Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        if (detail != null) {
            Text(
                detail,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
            )
        }
        if (action != null) Button(onAction) { Text(action, textAlign = TextAlign.Center) }
        below?.invoke()
    }
}

@Composable
fun Waiting(
    modifier: Modifier = Modifier,
    @StringRes words: Int? = null,
) = Column(
    modifier.fillMaxSize(),
    verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
    horizontalAlignment = Alignment.CenterHorizontally,
) {
    CircularProgressIndicator()
    if (words != null) Text(stringResource(words), color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** What to do about it, with the names it is about. */
@Composable
internal fun Problem.adviceWords(): String =
    if (names.isEmpty()) stringResource(advice) else stringResource(advice, *names.toTypedArray())

/** A failure where the thing that failed is: what happened, what to do, and the code. */
@Composable
fun ProblemRow(
    problem: Problem,
    modifier: Modifier = Modifier,
) = ListItem(
    modifier = modifier.testTag("problem"),
    supportingContent = {
        Column {
            Text(problem.adviceWords())
            Text(stringResource(R.string.details, problem.code), style = MaterialTheme.typography.labelSmall)
        }
    },
    leadingContent = { Symbol(R.drawable.ic_error, tint = MaterialTheme.colorScheme.error) },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
) { Text(stringResource(problem.headline)) }

/** A failure with nowhere of its own on the screen (SPEC §22.4). */
@Composable
fun ProblemDialog(
    problem: Problem?,
    onDismiss: () -> Unit,
    onRetry: (() -> Unit)? = null,
) {
    if (problem == null) return
    val retries = problem.retryable && onRetry != null
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton({
                onDismiss()
                if (retries) onRetry()
            }) { Text(stringResource(if (retries) R.string.try_again else R.string.ok)) }
        },
        dismissButton =
            if (retries) {
                { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } }
            } else {
                null
            },
        title = {
            AwayFromFold()
            Text(stringResource(problem.headline))
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(problem.adviceWords())
                Text(stringResource(R.string.details, problem.code), style = MaterialTheme.typography.labelSmall)
            }
        },
    )
}

/** One question before something that cannot be taken back. */
@Composable
fun ConfirmDialog(
    title: String,
    body: String,
    confirm: String,
    destructive: Boolean = false,
    dismiss: String = stringResource(R.string.cancel),
    onDismiss: () -> Unit,
    /** The button that says no. Going back or tapping beside the question only closes it. */
    onRefuse: () -> Unit = onDismiss,
    onConfirm: () -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    confirmButton = {
        TextButton({
            onDismiss()
            onConfirm()
        }) { Text(confirm, color = if (destructive) MaterialTheme.colorScheme.error else Color.Unspecified) }
    },
    dismissButton = { TextButton(onRefuse) { Text(dismiss) } },
    title = {
        AwayFromFold()
        Text(title)
    },
    text = { Text(body) },
)

/** Asks for one name. The part before the extension is not guessed at: the whole name is there to edit. */
@Composable
fun NameDialog(
    title: String,
    confirm: String,
    initial: String = "",
    onDismiss: () -> Unit,
    @StringRes label: Int = R.string.folder_name,
    onName: (String) -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(initial) }
    val focus = remember { FocusRequester() }
    val done = {
        if (name.isNotBlank()) {
            onDismiss()
            onName(name.trim())
        }
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(done, enabled = name.isNotBlank()) { Text(confirm) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = {
            AwayFromFold()
            Text(title)
        },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("name"),
                label = { Text(stringResource(label)) },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { done() }),
                singleLine = true,
            )
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}
