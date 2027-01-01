package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.viewers.pdf.ReadingCaches
import com.roadwaffle.ferry.ui.viewers.pdf.percent
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.ReadingUnderWay

/** A document under way: the page it was left at, and how far that is (SPEC §22.10). */
@Composable
internal fun ReadingRow(
    ferry: Ferry,
    one: ReadingUnderWay,
    location: String,
    onLongClick: () -> Unit,
    onClick: () -> Unit,
) {
    val news by ferry.readingCaches.news.collectAsStateWithLifecycle()
    val picture by produceState<ImageBitmap?>(null, one, news) {
        value = ferry.readingCaches.picture(ItemPlace(one.locationId, one.path))?.asImageBitmap()
    }
    val page = one.page.toInt()
    val pages = one.pages.toInt()
    val far = stringResource(R.string.reading_percent, percent(page, pages))
    ListItem(
        modifier = Modifier.combinedClickable(onLongClick = onLongClick, onClick = onClick).testTag("reading-item"),
        leadingContent = {
            Box(Modifier.size(52.dp, 70.dp), Alignment.Center) {
                val there = picture
                if (there == null) {
                    Symbol(symbolOf(one.path), Modifier.size(32.dp))
                } else {
                    Image(
                        there,
                        null,
                        Modifier.border(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        contentScale = ContentScale.Fit,
                    )
                }
            }
        },
        supportingContent = {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(stringResource(R.string.viewer_page, page + 1, pages))
                LinearProgressIndicator(
                    { (page + 1f) / pages.coerceAtLeast(1) },
                    Modifier.fillMaxWidth().padding(vertical = 2.dp).clearAndSetSemantics { contentDescription = far },
                    drawStopIndicator = {},
                )
                Text(location, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        },
        colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surface),
    ) { Text(lastName(one.path), maxLines = 2, overflow = TextOverflow.Ellipsis) }
}

/** Whether documents under way are listed in Recents. It only hides them: what is remembered of each stays. */
@Composable
internal fun ContinueReadingSwitch(
    ferry: Ferry,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    var on by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) {
        quietly { on = ferry.core.settingBool(ReadingCaches.CONTINUE) }
        // It may stand in two places, and another one have changed it.
        ferry.events.collect {
            if (it is Event.SettingChanged && it.key == ReadingCaches.CONTINUE) {
                quietly { on = ferry.core.settingBool(ReadingCaches.CONTINUE) }
            }
        }
    }
    ListItem(
        modifier =
            modifier.toggleable(on, role = Role.Switch) { wanted ->
                on = wanted
                scope.launch { quietly { ferry.core.setSettingBool(ReadingCaches.CONTINUE, wanted) } }
            },
        trailingContent = { Switch(on, onCheckedChange = null) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    ) { Text(stringResource(R.string.reading_continue)) }
}
