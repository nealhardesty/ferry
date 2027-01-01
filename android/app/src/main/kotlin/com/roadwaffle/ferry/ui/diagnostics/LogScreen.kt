package com.roadwaffle.ferry.ui.diagnostics

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.File
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

/** The log as the core exports it, which strips it once more, to read before it is shared (SPEC §14.6). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LogScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    var file by remember { mutableStateOf<File?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    LaunchedEffect(Unit) {
        try {
            val name = "ferry-log-${LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyyMMdd-HHmm"))}.txt"
            val to = withContext(Dispatchers.IO) { shared(ferry, name) }
            ferry.core.exportLog(to.path)
            file = to
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            problem = error.problem()
        }
    }
    var onlyProblems by rememberSaveable { mutableStateOf(false) }
    var search by rememberSaveable { mutableStateOf("") }
    val page by produceState<LogPage?>(null, file, onlyProblems, search) {
        val from = file ?: return@produceState
        // Not for every letter that is typed.
        if (value != null) delay(TYPING_MS)
        value = withContext(Dispatchers.IO) { from.bufferedReader().use { LogPage.read(it, onlyProblems, search) } }
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.log)) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                file?.let {
                    SymbolButton(
                        R.drawable.ic_share,
                        R.string.share,
                    ) { context.share(listOf(it), listOf(it.name)) }
                }
            },
        )
    }) { padding ->
        problem?.let { return@Scaffold ProblemRow(it, Modifier.padding(padding)) }
        val shown = page ?: return@Scaffold Waiting(Modifier.padding(padding))
        LazyColumn(Modifier.padding(padding).testTag("log"), contentPadding = readable()) {
            item { Filter(search, { search = it }, onlyProblems) { onlyProblems = it } }
            if (shown.lines.isEmpty()) {
                item {
                    val seeks = search.isNotBlank()
                    EmptyState(
                        if (seeks) R.drawable.ic_search else R.drawable.ic_check_circle,
                        stringResource(
                            when {
                                seeks -> R.string.log_none
                                onlyProblems -> R.string.log_no_problems
                                else -> R.string.log_nothing
                            },
                        ),
                        if (seeks) stringResource(R.string.log_none_advice) else null,
                    )
                }
            } else {
                item {
                    Note(
                        if (shown.found > shown.lines.size) {
                            stringResource(R.string.log_shown, shown.lines.size, shown.found)
                        } else {
                            pluralStringResource(R.plurals.log_lines, shown.found, shown.found)
                        },
                    )
                }
            }
            items(shown.lines) { LineOfLog(it) }
        }
    }
}

private const val TYPING_MS = 200L

@Composable
private fun Filter(
    search: String,
    onSearch: (String) -> Unit,
    onlyProblems: Boolean,
    onProblems: (Boolean) -> Unit,
) = Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(4.dp)) {
    val focus = LocalFocusManager.current
    OutlinedTextField(
        search,
        onSearch,
        Modifier.fillMaxWidth().testTag("log-search"),
        label = { Text(stringResource(R.string.log_search)) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
        trailingIcon =
            if (search.isEmpty()) {
                null
            } else {
                (
                    {
                        SymbolButton(
                            R.drawable.ic_close,
                            R.string.log_clear_search,
                        ) { onSearch("") }
                    }
                )
            },
    )
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(!onlyProblems, { onProblems(false) }, { Text(stringResource(R.string.log_all)) })
        FilterChip(onlyProblems, { onProblems(true) }, { Text(stringResource(R.string.log_problems)) })
    }
}

@Composable
private fun LineOfLog(line: LogLine) =
    SelectionContainer(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
        Column(Modifier.semantics(mergeDescendants = true) {}) {
            Text(
                "${line.time.replace('T', ' ').removeSuffix("Z")} UTC · ${line.level}",
                color = with(MaterialTheme.colorScheme) { if (line.isProblem) error else onSurfaceVariant },
                style = MaterialTheme.typography.labelSmall,
            )
            Text(line.text, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
        }
    }
