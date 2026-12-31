package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.viewers.closesWithVault
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ArchivePage
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemPlace
import java.io.File

/** Whether a file opens as a folder of what is in it. */
fun isZip(path: String) = path.endsWith(".zip", ignoreCase = true)

/**
 * A zip opened as a folder that can only be read (SPEC §9.1, §22.1). Only its index is fetched; a file in it is
 * unpacked alone when it is opened.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ArchiveScreen(
    ferry: Ferry,
    archive: ItemPlace,
    inner: String,
    onBack: () -> Unit,
    onFolder: (String) -> Unit,
    onView: (String) -> Unit,
    onTransfers: () -> Unit,
) {
    if (closesWithVault(ferry, archive.locationId, isFile = true, onBack)) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<Problem?>(null) }
    var failed by remember { mutableStateOf<Problem?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    var opening by remember { mutableStateOf(false) }
    val page by produceState<ArchivePage?>(null, inner, tries) {
        try {
            failed = null
            value = ferry.core.listArchive(archive, inner, null)
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            failed = error.problem()
        }
    }

    fun elsewhere(entry: String) {
        if (opening) return
        opening = true
        scope.launch {
            try {
                val file = File(ferry.core.openArchiveEntry(archive, entry))
                if (!context.show(file, entry)) problem = noApp
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.problem()
            } finally {
                opening = false
            }
        }
    }
    Scaffold(topBar = {
        TopAppBar(
            title = {
                Text(lastName(inner.ifEmpty { archive.path }), maxLines = 1, overflow = TextOverflow.Ellipsis)
            },
            navigationIcon = { BackButton(onBack) },
            actions = {
                TextButton({
                    scope.launch {
                        try {
                            ferry.transfers.extract(archive)
                            onTransfers()
                        } catch (error: Exception) {
                            if (error.isCancelled()) throw error
                            problem = error.problem()
                        }
                    }
                }, enabled = page != null) { Text(stringResource(R.string.archive_extract_all)) }
            },
        )
    }) { padding ->
        val space = Modifier.padding(padding).fillMaxSize()
        val shown = page
        val why = failed
        when {
            why != null -> {
                EmptyState(
                    R.drawable.ic_folder_zip,
                    stringResource(why.headline),
                    stringResource(why.advice),
                    space,
                    stringResource(R.string.try_again),
                ) { tries++ }
            }

            shown == null -> {
                Waiting(space)
            }

            shown.items.isEmpty() && shown.refused == 0u -> {
                EmptyState(R.drawable.ic_folder_zip, stringResource(R.string.archive_empty), null, space)
            }

            else -> {
                LazyColumn(space.testTag("archive")) {
                    items(shown.items, key = { it.path }) { item ->
                        val folder = item.kind == ItemKind.FOLDER
                        Row(
                            title = item.name,
                            icon = item.icon(),
                            detail = item.size?.takeUnless { folder }?.let { bytes(context, it) },
                            onClick = {
                                when {
                                    folder -> onFolder(item.path)
                                    Viewer.of(item.path) != null -> onView(item.path)
                                    else -> elsewhere(item.path)
                                }
                            },
                        )
                    }
                    item {
                        Note(stringResource(R.string.archive_note))
                        val refused = shown.refused.toInt()
                        if (refused > 0) Note(pluralStringResource(R.plurals.archive_refused, refused, refused))
                    }
                }
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}
