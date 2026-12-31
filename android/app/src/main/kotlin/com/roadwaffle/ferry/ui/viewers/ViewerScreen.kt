package com.roadwaffle.ferry.ui.viewers

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.rememberFetch
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.browse.show
import com.roadwaffle.ferry.ui.browse.symbolOf
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.PanesButton
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.ItemPlace

/** One file, shown by Ferry, and a swipe to the next one in its folder (SPEC §16.2). */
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
    // Where the last swipe led to: a phone that is turned stays there.
    var at by rememberSaveable { mutableStateOf(path) }
    val files by produceState<List<String>?>(null) { value = ferry.around(locationId, at) }
    val here = listOf(ItemPlace(locationId, at))
    Scaffold(topBar = {
        TopAppBar(
            title = {
                Column {
                    Text(lastName(at), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    files?.takeIf { it.size > 1 }?.let { all ->
                        Text(
                            stringResource(R.string.viewer_position, all.indexOf(at) + 1, all.size),
                            Modifier.testTag("position"),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.labelMedium,
                        )
                    }
                }
            },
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
        val all = files ?: return@Scaffold Waiting(space)
        val pager = rememberPagerState(all.indexOf(at).coerceAtLeast(0)) { all.size }
        LaunchedEffect(pager, all) { snapshotFlow { pager.settledPage }.collect { at = all[it] } }
        HorizontalPager(pager, space, key = { all[it] }, pageSpacing = 16.dp) { page ->
            // What plays begins when its page has come to rest, and only one plays.
            val rests = page == pager.settledPage
            Page(ferry, locationId, all[page], rests) { open(listOf(ItemPlace(locationId, all[page]))) }
        }
    }
    LaunchedEffect(at) { quietly { ferry.core.noteRecent(locationId, at, isFolder = false) } }
}

@Composable
private fun Page(
    ferry: Ferry,
    locationId: Long,
    path: String,
    rests: Boolean,
    onOther: () -> Unit,
) {
    var problem by remember { mutableStateOf<Problem?>(null) }
    val viewer = Viewer.of(path)
    val space = Modifier.fillMaxSize()
    val failed = problem
    when {
        failed != null || viewer == null -> {
            // Whatever Ferry cannot show can still go to another app.
            EmptyState(
                R.drawable.ic_error,
                failed?.let { stringResource(it.headline) } ?: stringResource(R.string.viewer_cannot),
                failed?.let { stringResource(it.advice) },
                space,
                stringResource(R.string.viewer_other_app),
                onOther,
            )
        }

        viewer == Viewer.MEDIA && !rests -> {
            Box(space, Alignment.Center) { Symbol(symbolOf(path), Modifier.size(64.dp)) }
        }

        else -> {
            viewer.content(Viewed(ferry, locationId, path) { problem = it }, space)
        }
    }
}
