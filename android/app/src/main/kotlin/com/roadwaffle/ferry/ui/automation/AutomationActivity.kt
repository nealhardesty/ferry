package com.roadwaffle.ferry.ui.automation

import android.content.Intent
import android.os.Bundle
import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import com.roadwaffle.ferry.FerryApplication
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ask
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Plugin
import com.roadwaffle.ferry.runtime.Visibility
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.FerryTheme
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.lock.Curtain
import com.roadwaffle.ferry.ui.lock.Guarded
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch

/**
 * Ferry among an automation app's own actions (SPEC §21.2): the app opens this, a person chooses, and the app
 * keeps what it is given and sends it back when its moment has come. Behind App Lock like the rest of Ferry.
 * Any app can open it, so nothing is given before somebody has chosen here, with the switch on.
 */
class AutomationActivity : ComponentActivity() {
    private val runtime get() = (application as FerryApplication).runtime
    private val lock get() = (runtime.state.value as? CoreState.Ready)?.ferry?.lock

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Who asks is only known when an answer is waited for.
        val app = callingPackage ?: return finish()
        enableEdgeToEdge()
        // Nothing is chosen by a touch that goes through another app's window.
        window.decorView.filterTouchesWhenObscured = true
        val name =
            try {
                packageManager.getApplicationInfo(app, 0).loadLabel(packageManager).toString()
            } catch (_: android.content.pm.PackageManager.NameNotFoundException) {
                getString(R.string.automation_an_app)
            }
        setContent {
            FerryTheme {
                val state by runtime.state.collectAsStateWithLifecycle()
                Surface(Modifier.fillMaxSize()) {
                    val ferry = (state as? CoreState.Ready)?.ferry ?: return@Surface Waiting()
                    Guarded(ferry) { Choose(ferry, name, onClose = ::finish, onChoose = ::give) }
                }
            }
        }
        lifecycleScope.launch {
            val ferry = runtime.ready() ?: return@launch
            ferry.lock.state.collect { window.setFlags(if (it.enabled) FLAG_SECURE else 0, FLAG_SECURE) }
        }
    }

    private fun give(
        chosen: Chosen,
        key: String,
    ) {
        val kept = Bundle()
        kept.putString(Plugin.ACTION, chosen.action)
        kept.putString("key", key)
        chosen.number?.let { (name, number) -> kept.putLong(name, number) }
        chosen.path?.let {
            kept.putString("path", it)
            // Tasker and those that follow it put a variable's value in its place.
            kept.putString(Plugin.VARIABLES, "path")
        }
        setResult(RESULT_OK, Intent().putExtra(Plugin.BUNDLE, kept).putExtra(Plugin.BLURB, chosen.words))
        finish()
    }

    override fun onStart() {
        super.onStart()
        lock?.returned()
        if (lock?.state?.value?.open != false) Curtain.open()
    }

    override fun onStop() {
        super.onStop()
        if (isChangingConfigurations || Visibility.isVisible) return
        val lock = lock ?: return
        lock.left()
        if (lock.state.value.enabled) Curtain.close(this)
    }
}

/** What a person chose for another app to ask later. [words] are what that app shows of it: a number, never a name. */
internal class Chosen(
    val action: String,
    val words: String,
    /** Which sync, vault or favorite, under the name a request gives it. */
    val number: Pair<String, Long>? = null,
    val path: String? = null,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Choose(
    ferry: Ferry,
    /** The app that asks. */
    app: String,
    onClose: () -> Unit,
    onChoose: (Chosen, key: String) -> Unit,
) {
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var allowed by remember { mutableStateOf<Boolean?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    val places by ferry.places.state.collectAsStateWithLifecycle()
    var savesTo by rememberSaveable { mutableStateOf<Long?>(null) }
    LaunchedEffect(Unit) { quietly { allowed = ferry.automation.isAllowed() } }

    fun attempt(work: suspend () -> Unit) {
        scope.launch { runCatching { work() }.onFailure { problem = it.problem() } }
    }

    fun choose(chosen: Chosen) = attempt { onChoose(chosen, ferry.automation.key()) }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.automation_choose)) },
            navigationIcon = { SymbolButton(R.drawable.ic_close, R.string.cancel, onClick = onClose) },
        )
    }) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("automation-choose")) {
            val now = allowed ?: return@LazyColumn
            if (!now) {
                item {
                    Note(stringResource(R.string.automation_first, app))
                    AllowRow(allowed = false) {
                        attempt {
                            ferry.automation.allow(true)
                            allowed = true
                        }
                    }
                }
                return@LazyColumn
            }
            item {
                val due = stringResource(R.string.automation_due)
                Row(
                    due,
                    R.drawable.ic_sync,
                    detail =
                        stringResource(
                            R.string.automation_due_body,
                        ),
                    lines = 3,
                    onClick = {
                        choose(Chosen(Ask.SYNC_DUE, due))
                    },
                )
                val locks = stringResource(R.string.automation_lock)
                Row(locks, R.drawable.ic_lock, onClick = { choose(Chosen(Ask.LOCK_VAULTS, locks)) })
                if (syncs.syncs.isNotEmpty()) SectionTitle(R.string.automation_one)
            }
            items(syncs.syncs, key = { it.sync.id }) { sync ->
                val number = sync.sync.id
                // Its name stays here: what the other app keeps says only the number.
                val words = stringResource(R.string.automation_blurb_sync, number)
                Row(sync.sync.settings.name, R.drawable.ic_sync, onClick = {
                    choose(Chosen(Ask.SYNC, words, "sync" to number))
                })
            }
            vaultsAndFolders(places, ::choose) { savesTo = it }
        }
    }
    ProblemDialog(problem, { problem = null })
    savesTo?.let { favorite ->
        val words = stringResource(R.string.automation_blurb_save, favorite)
        WhichFile({ savesTo = null }) { path ->
            choose(Chosen(Ask.SAVE, words, "favorite" to favorite, path))
        }
    }
}
