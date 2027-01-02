package com.roadwaffle.ferry.ui.automation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ask
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.askable
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.wide.AwayFromFold

/** What an automation app can have done with one vault or one favorite folder. */
internal fun LazyListScope.vaultsAndFolders(
    places: PlacesState,
    onChoose: (Chosen) -> Unit,
    onSave: (favorite: Long) -> Unit,
) {
    vaults(places, Ask.LOCK_VAULT, R.string.automation_lock_one, null, R.string.automation_blurb_lock, onChoose)
    vaults(
        places,
        Ask.UNLOCK_VAULT,
        R.string.automation_unlock,
        R.string.automation_unlock_body,
        R.string.automation_blurb_unlock,
        onChoose,
    )
    val folders = places.askable
    item { SectionTitle(R.string.automation_open) }
    if (folders.isEmpty()) {
        item { Note(stringResource(R.string.automation_no_favorites)) }
        return
    }
    item { Note(stringResource(R.string.automation_open_body)) }
    items(folders, key = { "open-${it.id}" }) { folder ->
        val words = stringResource(R.string.automation_blurb_open, folder.id)
        Row(folder.name, R.drawable.ic_folder_open, detail = places.name(folder.locationId), onClick = {
            onChoose(Chosen(Ask.OPEN_FOLDER, words, "favorite" to folder.id))
        })
    }
    item {
        SectionTitle(R.string.automation_save)
        Note(stringResource(R.string.automation_save_body))
    }
    items(folders, key = { "save-${it.id}" }) { folder ->
        Row(folder.name, R.drawable.ic_folder, detail = places.name(folder.locationId), onClick = { onSave(folder.id) })
    }
}

private fun LazyListScope.vaults(
    places: PlacesState,
    action: String,
    title: Int,
    note: Int?,
    blurb: Int,
    onChoose: (Chosen) -> Unit,
) {
    if (places.vaults.isEmpty()) return
    item {
        SectionTitle(title)
        note?.let { Note(stringResource(it)) }
    }
    items(places.vaults, key = { "$action-${it.vault.id}" }) { vault ->
        val words = stringResource(blurb, vault.vault.id)
        val icon = if (action == Ask.LOCK_VAULT) R.drawable.ic_lock else R.drawable.ic_lock_open
        Row(vault.vault.name, icon, onClick = { onChoose(Chosen(action, words, "vault" to vault.vault.id)) })
    }
}

/** The path of the file to save, which the other app may fill in itself when the moment has come. */
@Composable
internal fun WhichFile(
    onDismiss: () -> Unit,
    onPath: (String) -> Unit,
) {
    var path by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton({
                onDismiss()
                onPath(path.trim())
            }, enabled = path.isNotBlank()) { Text(stringResource(R.string.automation_path_use)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = {
            AwayFromFold()
            Text(stringResource(R.string.automation_path_title))
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.automation_path_body))
                OutlinedTextField(
                    path,
                    { path = it },
                    Modifier.fillMaxWidth().testTag("automation-path"),
                    label = { Text(stringResource(R.string.automation_path)) },
                    singleLine = true,
                )
            }
        },
    )
}
