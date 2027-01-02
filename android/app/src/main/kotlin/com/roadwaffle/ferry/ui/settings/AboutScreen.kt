package com.roadwaffle.ferry.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.lock.Mark
import kotlinx.serialization.Serializable
import uniffi.ferry_ffi.buildInfo

@Serializable data object AboutRoute

/** The version, build and commit, as the core says them, so that the app and a report always agree (SPEC §24.1). */
@Composable
fun AboutScreen(
    onBack: () -> Unit,
    onAcknowledgements: () -> Unit,
) = SettingsPage(R.string.about_title, "about", onBack) {
    val build = remember { buildInfo() }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 24.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterHorizontally,
    ) {
        Mark(88.dp)
        Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineSmall)
        Text(
            stringResource(R.string.about_line),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
    }
    SelectionContainer {
        Row(
            title = stringResource(R.string.settings_version),
            icon = R.drawable.ic_info,
            modifier = Modifier.testTag("about-version"),
            detail = build.summary(),
        )
    }
    Note(stringResource(R.string.about_version_note))
    if (build.isPrerelease()) Row(stringResource(R.string.about_test), R.drawable.ic_monitoring)
    Row(stringResource(R.string.about_vaults), R.drawable.ic_lock, lines = Int.MAX_VALUE)
    Row(
        title = stringResource(R.string.licences_title),
        icon = R.drawable.ic_description,
        detail = stringResource(R.string.licences_detail),
        onClick = onAcknowledgements,
    )
}
