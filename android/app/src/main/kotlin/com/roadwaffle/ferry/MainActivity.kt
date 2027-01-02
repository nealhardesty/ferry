package com.roadwaffle.ferry

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.Menu
import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.lifecycleScope
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.DriveClientInbox
import com.roadwaffle.ferry.runtime.FerryLink
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.runtime.LockState
import com.roadwaffle.ferry.runtime.Shared
import com.roadwaffle.ferry.runtime.Visibility
import com.roadwaffle.ferry.ui.FerryRoot
import com.roadwaffle.ferry.ui.lock.Curtain
import com.roadwaffle.ferry.ui.wide.Key
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val runtime get() = (application as FerryApplication).runtime

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Not again when the screen is turned: only the notification itself says where to go.
        if (savedInstanceState == null) follow(intent)
        setContent { FerryRoot(runtime) }
        lifecycleScope.launch { ferry().lock.state.collect(::guard) }
    }

    private suspend fun ferry() =
        runtime.state
            .filterIsInstance<CoreState.Ready>()
            .first()
            .ferry

    private val lock get() = (runtime.state.value as? CoreState.Ready)?.ferry?.lock

    /** No picture of what is behind the lock: none in the list of recent apps, and none taken while it is locked. */
    private fun guard(state: LockState) {
        val recents = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
        if (recents) setRecentsScreenshotEnabled(!state.enabled)
        // Android 12 can keep Ferry out of that list only by letting nobody take a picture of it at all.
        val secret = state.locked || (state.enabled && !recents)
        window.setFlags(if (secret) FLAG_SECURE else 0, FLAG_SECURE)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        follow(intent)
    }

    override fun onKeyShortcut(
        keyCode: Int,
        event: KeyEvent,
    ): Boolean = press(keyCode, event) || super.onKeyShortcut(keyCode, event)

    /** The keys without Ctrl, when nothing on the screen wanted them. */
    override fun onKeyDown(
        keyCode: Int,
        event: KeyEvent,
    ): Boolean =
        (event.repeatCount == 0 && (escape(keyCode) || press(keyCode, event))) || super.onKeyDown(keyCode, event)

    private val isTyping get() = currentFocus?.onCheckIsTextEditor() == true

    /** Nothing is done behind the lock, nor while words are written: there a key is a letter. */
    private fun press(
        code: Int,
        event: KeyEvent,
    ): Boolean = !isTyping && lock?.state?.value?.open != false && Key.press(code, event)

    /** Goes back, and never out of Ferry; while typing it only ends that. */
    private fun escape(code: Int): Boolean {
        if (code != KeyEvent.KEYCODE_ESCAPE) return false
        if (isTyping) {
            currentFocus?.clearFocus()
        } else if (onBackPressedDispatcher.hasEnabledCallbacks()) {
            onBackPressedDispatcher.onBackPressed()
        }
        return true
    }

    override fun onProvideKeyboardShortcuts(
        data: MutableList<KeyboardShortcutGroup>,
        menu: Menu?,
        deviceId: Int,
    ) {
        super.onProvideKeyboardShortcuts(data, menu, deviceId)
        data += Key.groups(this)
    }

    /** Goes where a notification says, or takes what another app shares. */
    private fun follow(intent: Intent) {
        val link = intent.takeIf { it.action == Intent.ACTION_VIEW }?.dataString
        (FerryLink.destination(link) ?: Destination.of(intent))?.let { Destination.pending.value = it }
        if (DriveClientInbox.take(intent)) return
        val shared = Inbox.of(this, intent)
        if (shared.isEmpty()) return
        runtime.scope.launch {
            val file = (shared.singleOrNull() as? Shared.Stream)?.uri
            if (!DriveClientInbox.takeFile(applicationContext, file)) Inbox.receive(applicationContext, shared)
        }
    }

    override fun onStart() {
        super.onStart()
        // Before the first picture: what syncs opened meanwhile is not open for whoever looks now.
        (runtime.state.value as? CoreState.Ready)?.ferry?.vaults?.returned()
        // Locked, the lock's own screen opens it once that is there.
        lock?.returned()
        Inbox.putOff.value = false
        if (lock?.state?.value?.open != false) Curtain.open()
        lifecycleScope.launch {
            val ferry = ferry()
            ferry.device.reportNow()
            // The person may be back from Settings, where files were allowed.
            ferry.places.returned()
            ferry.syncs.opened()
        }
    }

    override fun onStop() {
        super.onStop()
        if (isChangingConfigurations || Visibility.isVisible) return
        val lock = lock ?: return
        lock.left()
        if (lock.state.value.enabled) Curtain.close(this)
    }
}
