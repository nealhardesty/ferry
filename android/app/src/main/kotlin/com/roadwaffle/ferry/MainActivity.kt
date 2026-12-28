package com.roadwaffle.ferry

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.lifecycleScope
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.ui.FerryRoot
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val runtime get() = (application as FerryApplication).runtime

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { FerryRoot(runtime) }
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
