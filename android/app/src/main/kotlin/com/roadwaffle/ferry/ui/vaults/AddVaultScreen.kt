package com.roadwaffle.ferry.ui.vaults

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.holds
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.connections.PasswordField
import com.roadwaffle.ferry.ui.syncs.vaultOpener
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.wide.readable

/**
 * Add Existing Vault (SPEC §16.2): its folder, which is looked at before anything is asked, and its password. It is
 * added once the password opens it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddVaultScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onOpen: (Long) -> Unit,
) {
    val model = viewModel { VaultsModel(ferry.core, ferry.places) }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    var where by rememberSaveable { mutableStateOf<Long?>(null) }
    var folder by rememberSaveable { mutableStateOf("") }
    var chooses by rememberSaveable { mutableStateOf(false) }
    val location = where
    val known = location?.let { id -> places.vaults.firstOrNull { places.holds(it.vault, id, folder) } }
    LaunchedEffect(where, folder) { if (location != null && known == null) model.look(location, folder) }
    if (chooses) {
        ChooseDestination(
            ferry,
            title = stringResource(R.string.vault_folder),
            confirm = stringResource(R.string.picker_use),
            onCancel = { chooses = false },
        ) { chosen, path ->
            where = chosen
            folder = path
            chooses = false
        }
        return
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.vault_add)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .padding(bottom = 24.dp)
                .testTag("add-vault"),
        ) {
            Row(
                title = stringResource(R.string.vault_folder),
                icon = R.drawable.ic_folder,
                detail =
                    location?.let { places.name(it) + if (folder.isEmpty()) "" else " › $folder" }
                        ?: stringResource(R.string.vault_choose),
                onClick = { chooses = true }.takeIf { !state.working },
            )
            if (known != null) {
                val unlock = vaultOpener()
                Row(
                    title = stringResource(R.string.vault_known),
                    icon = R.drawable.ic_lock,
                    detail = known.vault.name,
                )
                Button(
                    {
                        known.vault.locationId
                            ?.takeIf { known.unlocked }
                            ?.let(onOpen) ?: unlock(known, null)
                    },
                    Modifier.fillMaxWidth().padding(16.dp),
                ) { Text(stringResource(if (known.unlocked) R.string.vault_open else R.string.vault_unlock)) }
                return@Column
            }
            when (state.found) {
                null -> {
                    Note(stringResource(if (state.looking) R.string.vault_looking else R.string.vault_folder_note))
                    state.problem?.let { ProblemRow(it) }
                }

                true -> {
                    Row(
                        title = stringResource(R.string.vault_found),
                        icon = R.drawable.ic_check_circle,
                        tint = MaterialTheme.colorScheme.primary,
                        detail = stringResource(R.string.vault_found_note),
                        lines = 3,
                    )
                    OutlinedTextField(
                        state.name,
                        { text -> model.edit { it.copy(name = text) } },
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("vault-name"),
                        label = { Text(stringResource(R.string.form_name)) },
                        singleLine = true,
                    )
                    PasswordField(R.string.form_password, state.password) { text ->
                        model.edit { it.copy(password = text) }
                    }
                    Keeping(ferry, state, model)
                    VaultProblem(ferry, state, location)
                    Button(
                        { location?.let { model.openHere(it, folder, state.name.trim(), onOpen) } },
                        Modifier.fillMaxWidth().padding(16.dp).testTag("vault-add"),
                        enabled = state.password.isNotEmpty() && state.name.isNotBlank() && !state.working,
                    ) {
                        Text(stringResource(if (state.working) R.string.vault_opening else R.string.vault_add_go))
                    }
                }

                false -> {
                    state.problem?.let { ProblemRow(it) }
                }
            }
        }
    }
}
