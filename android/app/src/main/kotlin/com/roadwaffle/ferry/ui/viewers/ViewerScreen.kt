package com.roadwaffle.ferry.ui.viewers

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.rememberFetch
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.browse.show
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.PanesButton
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.ItemPlace

/** One file, shown by Ferry. Whatever it cannot show can still go to another app. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ViewerScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val open = rememberFetch(ferry) { files, paths -> context.show(files.single(), paths.single()) }
    val share = rememberFetch(ferry) { files, paths -> context.share(files, paths) }
    val here = listOf(ItemPlace(locationId, path))
    var problem by remember { mutableStateOf<Problem?>(null) }
    val viewer = Viewer.of(path)
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(lastName(path), maxLines = 1) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                val shell = LocalShell.current
                // The list stays at hand beside what is looked at.
                if (!shell.two) PanesButton(shell)
                SymbolButton(R.drawable.ic_share, R.string.share) { share(here) }
                SymbolButton(R.drawable.ic_open_in_new, R.string.viewer_other_app) { open(here) }
            },
        )
    }) { padding ->
        val space = Modifier.padding(padding).fillMaxSize().testTag("viewer")
        val failed = problem
        if (failed != null || viewer == null) {
            EmptyState(
                R.drawable.ic_error,
                failed?.let { stringResource(it.headline) } ?: stringResource(R.string.viewer_cannot),
                failed?.let { stringResource(it.advice) },
                space,
                stringResource(R.string.viewer_other_app),
            ) { open(here) }
        } else {
            viewer.content(Viewed(ferry, locationId, path) { problem = it }, space)
        }
    }
    LaunchedEffect(path) { quietly { ferry.core.noteRecent(locationId, path, isFolder = false) } }
}
