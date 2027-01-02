package com.roadwaffle.ferry.ui.vaults

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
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
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.connections.SignInAgain
import com.roadwaffle.ferry.ui.settings.VAULT_DELAYS
import com.roadwaffle.ferry.ui.settings.VAULT_LOCK_AFTER
import com.roadwaffle.ferry.ui.settings.lasting
import com.roadwaffle.ferry.ui.syncs.OneOf
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.note
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.vaultProblem
import com.roadwaffle.ferry.words.words
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultStatus
import androidx.compose.foundation.layout.Row as Across

/** What went wrong, and where the encrypted files are when it is that place which is in the way. */
@Composable
internal fun VaultProblem(
    ferry: Ferry,
    state: VaultFormState,
    storage: Long?,
) {
    val problem = state.problem ?: return
    val places by ferry.places.state.collectAsStateWithLifecycle()
    ProblemRow(problem)
    if (!state.storageAway || storage == null) return
    Note(stringResource(R.string.vault_files_on, places.name(storage)))
    SignInAgain(ferry, storage, drive = true)
}

/** How strong the password is, in four steps, a word and what would make it better. */
@Composable
internal fun StrengthRow(strength: PasswordStrength) =
    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(4.dp)) {
        val colors = MaterialTheme.colorScheme
        val color =
            when (strength) {
                PasswordStrength.WEAK -> colors.error
                PasswordStrength.FAIR -> colors.tertiary
                else -> colors.primary
            }
        Across(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            repeat(PasswordStrength.STEPS) { step ->
                val shade = if (step < strength.filled) color else colors.surfaceVariant
                Box(Modifier.weight(1f).height(4.dp).background(shade, CircleShape))
            }
        }
        Text(
            stringResource(strength.title),
            Modifier.semantics { liveRegion = LiveRegionMode.Polite }.testTag("strength"),
            style = MaterialTheme.typography.labelLarge,
        )
        Text(
            stringResource(strength.advice),
            color = colors.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
    }

/** When it locks and how it encrypts: both have an answer already. */
@Composable
internal fun NewVaultOptions(
    ferry: Ferry,
    state: VaultFormState,
    model: VaultsModel,
) {
    var standard by remember { mutableStateOf<Long?>(null) }
    var asksWhen by remember { mutableStateOf(false) }
    var asksCipher by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { quietly { standard = ferry.core.settingInt(VAULT_LOCK_AFTER) } }
    Row(
        title = stringResource(R.string.lock_after),
        icon = R.drawable.ic_schedule,
        detail = lockWords(state.lockAfterSecs?.toLong(), standard),
        onClick = { asksWhen = true },
    )
    Row(
        title = stringResource(R.string.cipher_title),
        icon = R.drawable.ic_lock,
        detail = stringResource(state.cipher.title) + "\n" + stringResource(state.cipher.note),
        lines = 4,
        onClick = { asksCipher = true },
    )
    if (asksWhen) {
        LockAfterDialog(state.lockAfterSecs, standard, { asksWhen = false }) { after ->
            model.edit { it.copy(lockAfterSecs = after) }
        }
    }
    if (asksCipher) {
        OneOf(
            R.string.cipher_title,
            VaultCipher.entries.map { it to stringResource(it.title) },
            state.cipher,
            { asksCipher = false },
        ) { cipher -> model.edit { it.copy(cipher = cipher) } }
    }
}

/** When a vault locks by itself: `null` is the setting, which says what it is. */
@Composable
internal fun lockWords(
    seconds: Long?,
    standard: Long?,
): String =
    when (seconds) {
        null -> stringResource(R.string.vault_after_usual, standard?.let { lockWords(it, null) }.orEmpty())
        0L -> stringResource(R.string.vault_never)
        else -> lasting(seconds)
    }

@Composable
internal fun LockAfterDialog(
    now: UInt?,
    standard: Long?,
    onDismiss: () -> Unit,
    onChoose: (UInt?) -> Unit,
) = OneOf(
    R.string.lock_after,
    // As lists of one, since no answer at all is an answer here.
    (listOf<Long?>(null) + VAULT_DELAYS + 0L).map { listOf(it) to lockWords(it, standard) },
    listOf(now?.toLong()),
    onDismiss,
) { (seconds) -> onChoose(seconds?.toUInt()) }

/** Whether it is open, how long it stays so, and the way to change that. */
@Composable
internal fun VaultState(
    ferry: Ferry,
    status: VaultStatus,
    onOpen: (Long) -> Unit,
    onUnlock: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<Problem?>(null) }
    val open = status.unlocked
    Row(
        title = stringResource(status.words),
        icon = if (open) R.drawable.ic_lock_open else R.drawable.ic_lock,
        tint = if (open) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
        detail =
            when {
                open && status.lockAfterSecs == 0u -> {
                    stringResource(R.string.vault_state_stays)
                }

                open -> {
                    stringResource(R.string.vault_state_after, lasting(status.lockAfterSecs.toLong()))
                }

                status.vault.keepPassword -> {
                    stringResource(R.string.vault_state_kept)
                }

                else -> {
                    stringResource(R.string.vault_state_typed)
                }
            },
        modifier = Modifier.testTag("vault-state"),
    )
    if (open && status.skippingUnreadable) Note(stringResource(R.string.vault_skipping_note))
    val wide = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)
    val inside = status.vault.locationId
    if (!open) Button(onUnlock, wide) { Text(stringResource(R.string.vault_unlock)) }
    if (open && inside != null) Button({ onOpen(inside) }, wide) { Text(stringResource(R.string.vault_open_browse)) }
    if (open) {
        OutlinedButton({
            scope.launch {
                try {
                    ferry.core.lockVault(status.vault.id)
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    problem = error.vaultProblem()
                }
                ferry.places.reload()
            }
        }, wide.testTag("vault-lock")) { Text(stringResource(R.string.vault_lock_now)) }
    }
    ProblemDialog(problem, { problem = null })
}

/** After New Vault: it is there and open, and what to remember about it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun NewVaultMade(
    made: VaultStatus,
    storage: String?,
    onDone: () -> Unit,
    onOpen: () -> Unit,
) {
    BackHandler(onBack = onDone)
    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.vault_new)) }) }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .padding(bottom = 24.dp)
                .testTag("vault-made"),
        ) {
            Row(
                title = stringResource(R.string.vault_ready, made.vault.name),
                icon = R.drawable.ic_lock_open,
                tint = MaterialTheme.colorScheme.primary,
                lines = 4,
                detail =
                    if (made.lockAfterSecs == 0u) {
                        stringResource(R.string.vault_ready_never)
                    } else {
                        stringResource(R.string.vault_ready_after, lasting(made.lockAfterSecs.toLong()))
                    },
            )
            Note(stringResource(R.string.vault_ready_password), color = MaterialTheme.colorScheme.onSurface)
            Note(stringResource(R.string.vault_ready_copy), color = MaterialTheme.colorScheme.onSurface)
            if (storage != null) Note(stringResource(R.string.vault_ready_files, storage))
            val wide = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)
            Button(onOpen, wide.padding(top = 12.dp)) { Text(stringResource(R.string.vault_ready_open)) }
            OutlinedButton(onDone, wide) { Text(stringResource(R.string.done)) }
        }
    }
}
