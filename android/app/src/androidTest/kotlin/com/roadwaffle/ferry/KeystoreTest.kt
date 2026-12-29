package com.roadwaffle.ferry

import androidx.test.platform.app.InstrumentationRegistry
import com.roadwaffle.ferry.runtime.KeystoreKey
import com.roadwaffle.ferry.runtime.KeystoreSecretStore
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File

/** The phone's own Keystore, which no unit test has. */
class KeystoreTest {
    @Test
    fun aSecretOutlivesTheObjectThatWroteIt() =
        runBlocking {
            val context = InstrumentationRegistry.getInstrumentation().targetContext
            val folder = File(context.noBackupFilesDir, "test-secrets").apply { mkdirs() }
            try {
                KeystoreSecretStore(folder, KeystoreKey("ferry.test")).set("name", "value")
                val again = KeystoreSecretStore(folder, KeystoreKey("ferry.test"))
                assertEquals("value", again.get("name"))
                again.delete("name")
                assertNull(again.get("name"))
            } finally {
                folder.deleteRecursively()
            }
        }
}
