package com.roadwaffle.ferry.ui.vaults

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.connections.PasswordField
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.settings.VAULT_DELAYS
import com.roadwaffle.ferry.ui.settings.VAULT_LOCK_AFTER
import com.roadwaffle.ferry.ui.settings.lasting
import com.roadwaffle.ferry.ui.syncs.OneOf
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.VaultCipher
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
    LaunchedEffect(Unit) { quietly { standard = ferry.core.settingInt(VAULT_LOCK_AFTER) } }

    fun save(
        settings: VaultSettings,
        password: String? = null,
    ) {
        scope.launch {
            runCatching { ferry.core.updateVault(vaultId, settings, password) }.onFailure { problem = it.problem() }
            ferry.places.reload()
        }
    }
    val never = stringResource(R.string.vault_never)
    val usual = stringResource(R.string.vault_after_usual, standard?.let { lasting(it) }.orEmpty())

    fun after(seconds: Long?) =
        when (seconds) {
            null -> usual
            0L -> never
            else -> lasting(seconds)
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
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("vault-settings"),
        ) {
            SectionTitle(R.string.vault_locking)
            Row(
                title = stringResource(R.string.lock_after),
                icon = R.drawable.ic_schedule,
                detail = after(vault.lockAfterSecs?.toLong()),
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
            )
            Row(
                title = stringResource(R.string.vault_format),
                icon = R.drawable.ic_info,
                detail =
                    listOfNotNull(
                        stringResource(R.string.vault_format_8),
                        status.cipher?.let { if (it == VaultCipher.AES_GCM) "AES-GCM" else "AES-CTR + HMAC" },
                    ).joinToString(" · "),
            )
            SectionTitle(R.string.vault_to_know)
            vaultNotices().forEach { Note(it.title + ". " + it.text) }
            HelpLink(HelpTopic.VAULTS)
        }
        if (asksWhen) {
            val choices = listOf<Long?>(null) + VAULT_DELAYS + 0L
            // As a list of one, since no answer at all is an answer here.
            OneOf(
                R.string.lock_after,
                choices.map { listOf(it) to after(it) },
                listOf(vault.lockAfterSecs?.toLong()),
                { asksWhen = false },
            ) { (seconds) -> save(vault.settings().copy(lockAfterSecs = seconds?.toUInt())) }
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
    ProblemDialog(problem, { problem = null })
}
