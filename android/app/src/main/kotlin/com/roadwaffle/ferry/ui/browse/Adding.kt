package com.roadwaffle.ferry.ui.browse

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.runtime.Shared
import com.roadwaffle.ferry.words.FileNames
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Ways to put something from other apps into the folder on the screen. Each goes through the inbox, as a share does. */
internal class Adding(
    val files: () -> Unit,
    /** The system's own picker: Ferry sees only what is chosen, and needs no permission for it. */
    val photos: () -> Unit,
    val paste: () -> Unit,
    /** Whether the clipboard holds anything that could be a file. Asking this does not read it. */
    val canPaste: () -> Boolean,
)

@Composable
internal fun rememberAdding(
    ferry: Ferry,
    model: FolderModel,
): Adding {
    val context = LocalContext.current.applicationContext

    fun bring(shared: List<Shared>) {
        if (shared.isEmpty()) return
        model.trying {
            // Gone on with when the person leaves the folder meanwhile: they have chosen.
            withContext(NonCancellable) {
                ferry.transfers.bringIn(Inbox.take(context, shared), model.locationId, model.path)
            }
        }
    }
    val files =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { chosen ->
            bring(chosen.map(Shared::Stream))
        }
    val photos =
        rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { chosen ->
            bring(chosen.map(Shared::Stream))
        }
    return remember(model, files, photos) {
        Adding(
            files = { files.launch(arrayOf("*/*")) },
            photos = { photos.launch(PickVisualMediaRequest(PickVisualMedia.ImageAndVideo)) },
            paste = {
                val taken = model.names()
                model.trying {
                    val found =
                        context.clipboard.primaryClip
                            ?.let { Pasted.of(context, it, taken) }
                            .orEmpty()
                    bring(found)
                    if (found.isEmpty()) Toast.makeText(context, R.string.paste_nothing, Toast.LENGTH_SHORT).show()
                }
            },
            canPaste = { Pasted.isAny(context.clipboard.primaryClipDescription) },
        )
    }
}

private val Context.clipboard: ClipboardManager get() = getSystemService(ClipboardManager::class.java)

/** What is on the clipboard, as files: those another app put there, or its text as a small one. */
internal object Pasted {
    fun isAny(what: ClipDescription?): Boolean = what != null && what.mimeTypeCount > 0 && !isOnlyIntent(what)

    private fun isOnlyIntent(what: ClipDescription) =
        (0 until what.mimeTypeCount).all { what.getMimeType(it) == ClipDescription.MIMETYPE_TEXT_INTENT }

    fun of(
        context: Context,
        clip: ClipData,
        taken: Set<String>,
    ): List<Shared> {
        val items = List(clip.itemCount, clip::getItemAt)
        val streams = items.mapNotNull { it.uri }.filter { isFromOthers(context, it) }
        if (streams.isNotEmpty()) return streams.map(Shared::Stream)
        // A page copied in a browser is its words, not its markup.
        val texts = items.mapNotNull { item -> item.text?.toString() ?: item.uri?.toString() }
        return text(texts.joinToString("\n"), context.getString(R.string.pasted_text), taken)
    }

    /** Nothing for no words. The name is one that is free, so a second paste is not a question. */
    fun text(
        text: String,
        name: String,
        taken: Set<String>,
    ): List<Shared.Words> =
        if (text.isBlank()) emptyList() else listOf(Shared.Words(FileNames.free(name) { it in taken }, text))

    /** Another app could put an address of Ferry's own storage there, which only Ferry may read. */
    private fun isFromOthers(
        context: Context,
        uri: Uri,
    ) = uri.scheme == ContentResolver.SCHEME_CONTENT && uri.authority?.startsWith(context.packageName) != true
}
