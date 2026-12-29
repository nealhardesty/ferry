package com.roadwaffle.ferry.runtime

import android.content.Context
import android.content.Intent
import android.net.Uri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext

/**
 * A client ID that came from outside: a `ferry://google-client` link, or
 * something shared to Ferry. Arriving changes nothing (SPEC §21.3): the
 * wizard shows it, and signs in only when the person says so.
 */
object DriveClientInbox {
    val pending = MutableStateFlow<GoogleClientId.Read?>(null)

    /**
     * Takes what an intent brings when it is a client ID and nothing else, and says whether it was:
     * it is then not filed as well. A link that holds none, or a note that mentions one, is not taken.
     */
    fun take(intent: Intent): Boolean =
        when (intent.action) {
            Intent.ACTION_VIEW -> {
                val link = intent.data
                if (link?.scheme == "ferry" && link.host == "google-client" && link.isHierarchical) {
                    keep(GoogleClientId.read(link.getQueryParameter("id").orEmpty()))
                } else {
                    false
                }
            }

            Intent.ACTION_SEND -> {
                val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty()
                !intent.hasExtra(Intent.EXTRA_STREAM) && GoogleClientId.isClientFile(text) &&
                    keep(GoogleClientId.read(text))
            }

            else -> {
                false
            }
        }

    /** The same for a file: the one Google offers for a client. */
    suspend fun takeFile(
        context: Context,
        uri: Uri?,
    ): Boolean {
        val text = uri?.let { read(context, it) } ?: return false
        return GoogleClientId.isClientFile(text) && keep(GoogleClientId.read(text))
    }

    private fun keep(read: GoogleClientId.Read): Boolean {
        if (read == GoogleClientId.Read.Nothing) return false
        pending.value = read
        return true
    }

    /** A small text file, or `null`. Another app may answer with anything, or never have had it. */
    suspend fun read(
        context: Context,
        uri: Uri,
    ): String? =
        withContext(Dispatchers.IO) {
            runCatching {
                context.contentResolver.openInputStream(uri)?.use { input ->
                    val bytes = ByteArray(GoogleClientId.LARGEST_FILE + 1)
                    var size = 0
                    while (size < bytes.size) {
                        val more = input.read(bytes, size, bytes.size - size)
                        if (more < 0) break
                        size += more
                    }
                    if (size > GoogleClientId.LARGEST_FILE) null else bytes.decodeToString(0, size)
                }
            }.getOrNull()
        }
}
