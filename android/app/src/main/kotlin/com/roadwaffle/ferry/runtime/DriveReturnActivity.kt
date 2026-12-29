package com.roadwaffle.ferry.runtime

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.lifecycle.lifecycleScope
import com.roadwaffle.ferry.FerryApplication
import com.roadwaffle.ferry.MainActivity
import kotlinx.coroutines.launch

/**
 * Where the browser comes back to from Google's sign-in page. It has no
 * screen. Anything on the phone can call it, so it asks whether this is the
 * answer to the sign-in under way, and otherwise goes away with nothing changed: not
 * even the browser page is closed.
 */
class DriveReturnActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val address = intent?.data?.toString()
        // Not kept in the task's own record of how it was opened.
        intent = Intent()
        if (address == null || savedInstanceState != null) return finish()
        lifecycleScope.launch {
            val ferry = (application as FerryApplication).runtime.ready()
            if (ferry?.drive?.receive(address) == true) {
                // Over the browser page, which this closes.
                startActivity(
                    Intent(this@DriveReturnActivity, MainActivity::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                )
            }
            finish()
        }
    }
}
