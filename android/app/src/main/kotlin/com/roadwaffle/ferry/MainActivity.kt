package com.roadwaffle.ferry

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.lifecycleScope
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.ui.FerryRoot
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
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        follow(intent)
    }

    /** Goes where a notification says, or takes what another app shares. */
    private fun follow(intent: Intent) {
        Destination.of(intent)?.let { Destination.pending.value = it }
        Inbox.of(this, intent).takeIf { it.isNotEmpty() }?.let { Inbox.pending.value = it }
    }

    override fun onStart() {
        super.onStart()
        lifecycleScope.launch {
            val ferry =
                runtime.state
                    .filterIsInstance<CoreState.Ready>()
                    .first()
                    .ferry
            ferry.device.reportNow()
            // The person may be back from Settings, where files were allowed.
            ferry.places.returned()
            ferry.syncs.opened()
        }
    }
}
