package com.roadwaffle.ferry.ui.vaults

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.connections.PasswordField
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.places.LocationRoute
import com.roadwaffle.ferry.ui.places.RemovalDialog
import com.roadwaffle.ferry.ui.settings.VAULT_LOCK_AFTER
import com.roadwaffle.ferry.ui.syncs.vaultOpener
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.vaultProblem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.VaultSettings
import uniffi.ferry_ffi.vaultNotices

/** One vault: when it locks, whether its password is kept and for whom, and what it is made of (SPEC §10.5). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun VaultSettingsScreen(
    ferry: Ferry,
    vaultId: Long,
    onBack: () -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val status = places.vaults.firstOrNull { it.vault.id == vaultId }
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<Problem?>(null) }
    var standard by remember { mutableStateOf<Long?>(null) }
    var asksWhen by remember { mutableStateOf(false) }
    var asksPassword by remember { mutableStateOf(false) }
    var renames by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<Removing?>(null) }
    val nav = LocalNavigator.current
    val unlock = vaultOpener()
    LaunchedEffect(Unit) { quietly { standard = ferry.core.settingInt(VAULT_LOCK_AFTER) } }

    fun save(
        settings: VaultSettings,
        password: String? = null,
    ) {
        scope.launch {
            runCatching {
                ferry.core.updateVault(
                    vaultId,
                    settings,
                    password,
                )
            }.onFailure { problem = it.vaultProblem() }
            ferry.places.reload()
        }
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(status?.vault?.name.orEmpty(), maxLines = 1) },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        if (status == null) {
            if (places.loaded) EmptyState(R.drawable.ic_lock, stringResource(R.string.place_removed), null)
            return@Scaffold
        }
        val vault = status.vault
        val storage = places.location(vault.storageLocationId)
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("vault-settings"),
        ) {
            VaultState(ferry, status, { nav.show(Place.Folder(it, "")) }) { unlock(status, null) }
            Row(
                title = stringResource(R.string.rename),
                icon = R.drawable.ic_edit,
                detail = vault.name,
                onClick = { renames = true },
            )
            SectionTitle(R.string.vault_locking)
            Row(
                title = stringResource(R.string.lock_after),
                icon = R.drawable.ic_schedule,
                detail = lockWords(vault.lockAfterSecs?.toLong(), standard),
                onClick = { asksWhen = true },
            )
            KeepPassword(
                ferry,
                vault.keepPassword,
                vault.unattended,
                onKeep = { keep ->
                    if (keep) asksPassword = true else save(vault.settings(keep = false, unattended = false))
                },
                onUnattended = { save(vault.settings(unattended = it)) },
            )
            Note(stringResource(R.string.vault_locking_note))
            SectionTitle(R.string.vault_about)
            Row(
                title = stringResource(R.string.vault_encrypted_files),
                icon = R.drawable.ic_folder,
                detail = places.name(vault.storageLocationId),
                onClick = { nav.navigate(LocationRoute(storage?.parentLocationId ?: vault.storageLocationId)) },
            )
            places.connections[storage?.connectionId]?.let { connection ->
                Row(
                    title = stringResource(R.string.location_on),
                    icon = R.drawable.ic_dns,
                    detail = connection.name,
                    onClick = { nav.navigate(ConnectionRoute(connection.id)) },
                )
            }
            Row(
                title = stringResource(R.string.vault_format),
                icon = R.drawable.ic_info,
                detail =
                    listOfNotNull(
                        stringResource(R.string.vault_format_8),
                        status.cipher?.let { stringResource(it.title) },
                    ).joinToString(" · "),
            )
            status.vaultUuid?.let { uuid ->
                SelectionContainer {
                    Row(title = stringResource(R.string.vault_identifier), icon = R.drawable.ic_info, detail = uuid)
                }
            }
            SectionTitle(R.string.vault_to_know)
            vaultNotices().forEach { Note(it.title + ". " + it.text) }
            Note(stringResource(R.string.vault_format_note))
            HelpLink(HelpTopic.VAULTS)
            OutlinedButton(
                { removing = Removing.Vault(vaultId) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("vault-remove"),
            ) { Text(stringResource(R.string.removal_vault_ask), color = MaterialTheme.colorScheme.error) }
            Note(stringResource(R.string.vault_removal_note))
        }
        if (asksWhen) {
            LockAfterDialog(vault.lockAfterSecs, standard, { asksWhen = false }) { after ->
                save(vault.settings().copy(lockAfterSecs = after))
            }
        }
        if (renames) {
            NameDialog(
                stringResource(R.string.location_rename_title),
                stringResource(R.string.save),
                vault.name,
                onDismiss = { renames = false },
            ) { name -> save(vault.settings(name = name)) }
        }
        if (asksPassword) {
            var typed by remember { mutableStateOf("") }
            AlertDialog(
                onDismissRequest = { asksPassword = false },
                confirmButton = {
                    TextButton({
                        asksPassword = false
                        save(vault.settings(keep = true), typed)
                    }, enabled = typed.isNotEmpty()) { Text(stringResource(R.string.vault_keep_go)) }
                },
                dismissButton = {
                    TextButton({ asksPassword = false }) { Text(stringResource(R.string.cancel)) }
                },
                title = { Text(stringResource(R.string.vault_keep)) },
                text = {
                    Column {
                        Text(stringResource(R.string.vault_keep_ask))
                        PasswordField(R.string.form_password, typed) { typed = it }
                    }
                },
            )
        }
    }
    RemovalDialog(ferry, removing, { removing = null }, onRemoved = onBack)
    ProblemDialog(problem, { problem = null })
}
