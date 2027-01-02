package com.roadwaffle.ferry.ui.vaults

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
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
import com.roadwaffle.ferry.runtime.OwnerAnswer
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.connections.PasswordField
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.NoticeLevel
import uniffi.ferry_ffi.VaultStatus
import uniffi.ferry_ffi.vaultNotices

/** New Vault: a name, where its encrypted files go, and a password twice (SPEC §10.7). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewVaultScreen(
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
    LaunchedEffect(places.loaded) {
        // On this phone, in Ferry's own folder, unless another place is chosen.
        if (where == null && places.storageAllowed) {
            quietly {
                where = ferry.places.phone().id
                folder = OWN_FOLDER
            }
        }
    }
    if (chooses) {
        ChooseDestination(
            ferry,
            title = stringResource(R.string.vault_where),
            confirm = stringResource(R.string.picker_use),
            onCancel = { chooses = false },
        ) { location, path ->
            where = location
            folder = path
            chooses = false
        }
        return
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.vault_new)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .padding(bottom = 24.dp),
        ) {
            Note(stringResource(R.string.vault_new_note))
            Column(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp)) {
                OutlinedTextField(
                    state.name,
                    { text -> model.edit { it.copy(name = text) } },
                    Modifier.fillMaxWidth().testTag("vault-name"),
                    label = { Text(stringResource(R.string.form_name)) },
                    singleLine = true,
                )
            }
            Row(
                title = stringResource(R.string.vault_where),
                icon = R.drawable.ic_folder,
                detail =
                    where?.let { places.name(it) + if (folder.isEmpty()) "" else " › $folder" }
                        ?: stringResource(R.string.vault_choose),
                onClick = { chooses = true },
            )
            PasswordField(R.string.form_password, state.password) { text -> model.edit { it.copy(password = text) } }
            PasswordField(R.string.vault_again, state.again) { text -> model.edit { it.copy(again = text) } }
            Keeping(ferry, state, model)
            Note(stringResource(R.string.vault_forgotten), color = MaterialTheme.colorScheme.onSurface)
            vaultNotices().filter { it.level == NoticeLevel.CAUTION }.forEach { notice ->
                Note(notice.title + ". " + notice.text)
            }
            state.problem?.let { ProblemRow(it) }
            val missing = state.missing()
            Button(
                { where?.let { model.create(it, folder, onOpen) } },
                Modifier.fillMaxWidth().padding(16.dp).testTag("vault-create"),
                enabled = missing == null && where != null && !state.working,
            ) {
                Text(stringResource(if (state.working) R.string.vault_making else R.string.vault_make))
            }
            if (missing != null) Note(stringResource(missing))
            HelpLink(HelpTopic.VAULTS)
        }
    }
}

/** Asks for a vault's password. Also adds the vault first, when it is only a folder so far. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun UnlockVaultScreen(
    ferry: Ferry,
    /** The vault, when Ferry has it already. */
    vault: VaultStatus?,
    location: Long,
    folder: String,
    onBack: () -> Unit,
    /** Whether the finger is asked for at once. */
    asksFinger: Boolean = true,
    onOpen: (Long) -> Unit,
) {
    val model = viewModel { VaultsModel(ferry.core, ferry.places) }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val name = vault?.vault?.name ?: if (folder.isEmpty()) places.name(location) else lastName(folder)
    val kept = vault?.vault?.keepPassword == true
    // The kept password is for the finger or the face that is enrolled here, and for nobody else who holds the phone.
    val finger = kept && remember { ferry.lock.owner.hasBiometrics() }
    val scope = rememberCoroutineScope()

    fun withFinger() {
        val id = vault?.vault?.id ?: return
        scope.launch {
            if (ferry.lock.owner.ask(R.string.vault_confirm, passcode = false) ==
                OwnerAnswer.YES
            ) {
                model.unlock(id, onOpen)
            }
        }
    }
    LaunchedEffect(finger) { if (finger && asksFinger) withFinger() }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.vault_unlock_title, name), maxLines = 1) },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        Column(Modifier.padding(padding).verticalScroll(rememberScrollState()).padding(readable())) {
            Note(
                stringResource(
                    when {
                        finger -> R.string.vault_kept_note
                        kept -> R.string.vault_kept_no_finger
                        else -> R.string.vault_unlock_note
                    },
                ),
            )
            if (finger) {
                OutlinedButton(
                    ::withFinger,
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("vault-finger"),
                    enabled = !state.working,
                ) {
                    Symbol(R.drawable.ic_fingerprint, Modifier.padding(end = 8.dp))
                    Text(stringResource(R.string.lock_with_finger))
                }
            }
            PasswordField(R.string.form_password, state.password) { text -> model.edit { it.copy(password = text) } }
            if (!kept) Keeping(ferry, state, model)
            state.problem?.let { ProblemRow(it) }
            Button(
                {
                    if (vault == null) {
                        model.openHere(location, folder, name, onOpen)
                    } else {
                        model.unlock(vault.vault.id, onOpen)
                    }
                },
                Modifier.fillMaxWidth().padding(16.dp).testTag("vault-unlock"),
                enabled = state.password.isNotEmpty() && !state.working,
            ) { Text(stringResource(if (state.working) R.string.vault_opening else R.string.vault_unlock)) }
        }
    }
}

@Composable
private fun Keeping(
    ferry: Ferry,
    state: VaultFormState,
    model: VaultsModel,
) = KeepPassword(
    ferry,
    state.keep,
    state.unattended,
    onKeep = { keep -> model.edit { it.copy(keep = keep) } },
    onUnattended = { may -> model.edit { it.copy(unattended = may) } },
)

/** Two questions, since they are two trades (SPEC §10.5): a finger instead of the password, and syncs with nobody there. */
@Composable
internal fun KeepPassword(
    ferry: Ferry,
    keep: Boolean,
    unattended: Boolean,
    onKeep: (Boolean) -> Unit,
    onUnattended: (Boolean) -> Unit,
) {
    val finger = remember { ferry.lock.owner.hasBiometrics() }
    Row(
        title = stringResource(R.string.vault_keep),
        icon = if (finger) R.drawable.ic_fingerprint else R.drawable.ic_lock,
        detail = stringResource(if (finger) R.string.vault_keep_note else R.string.vault_keep_no_finger),
        modifier = Modifier.switched(keep),
        onClick = { onKeep(!keep) },
        trailing = { Switch(keep, null, Modifier.testTag("vault-keep")) },
    )
    if (keep) {
        Row(
            title = stringResource(R.string.vault_unattended),
            icon = R.drawable.ic_sync,
            detail = stringResource(R.string.vault_unattended_note),
            modifier = Modifier.switched(unattended),
            onClick = { onUnattended(!unattended) },
            trailing = { Switch(unattended, null, Modifier.testTag("vault-unattended")) },
        )
    }
}

/** What a folder's listing says about a vault in it (SPEC §10.3): read from what is on screen, with no request. */
enum class VaultSigns {
    VAULT,
    LEGACY,
    INCOMPLETE,
    ;

    companion object {
        fun of(items: List<BrowseItem>): VaultSigns? {
            fun file(name: String) = items.any { it.name == name && it.kind == ItemKind.FILE }
            val settings = file("vault.cryptomator")
            val key = file("masterkey.cryptomator")
            val data = items.any { it.name == "d" && it.kind == ItemKind.FOLDER }
            return when {
                settings && key && data -> VAULT
                !settings && key && data -> LEGACY
                settings && (key || data) -> INCOMPLETE
                else -> null
            }
        }
    }
}

/** "This folder is a vault": at the top of a folder that holds the encrypted files of one. */
@Composable
fun VaultHere(
    signs: VaultSigns,
    onUnlock: () -> Unit,
) = Card(Modifier.fillMaxWidth().padding(16.dp).testTag("vault-here")) {
    Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp)) {
        androidx.compose.foundation.layout.Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Symbol(R.drawable.ic_lock)
            Text(
                stringResource(
                    when (signs) {
                        VaultSigns.VAULT -> R.string.vault_here
                        VaultSigns.LEGACY -> R.string.vault_here_old
                        VaultSigns.INCOMPLETE -> R.string.vault_here_part
                    },
                ),
                style = MaterialTheme.typography.titleMedium,
            )
        }
        Text(
            stringResource(
                when (signs) {
                    VaultSigns.VAULT -> R.string.vault_here_note
                    VaultSigns.LEGACY -> R.string.vault_here_old_note
                    VaultSigns.INCOMPLETE -> R.string.vault_here_part_note
                },
            ),
            style = MaterialTheme.typography.bodyMedium,
        )
        if (signs == VaultSigns.VAULT) Button(onUnlock) { Text(stringResource(R.string.vault_unlock)) }
    }
}

private const val OWN_FOLDER = "Ferry"
