package com.roadwaffle.ferry.ui.viewers.pdf

import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintJobInfo
import android.print.PrintManager
import com.roadwaffle.ferry.runtime.Ferry
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import uniffi.ferry_ffi.Event
import java.io.File

/**
 * Hands a document to the system's printing. [made] is deleted once the system is done with it. The system's sheet
 * is none of Ferry's own: where a vault locks meanwhile it is called off here, unless it is on its way to the printer.
 */
internal fun Context.print(
    ferry: Ferry,
    made: File,
    pages: Int,
    isWide: Boolean,
    /** It is seen on the printer and on the way there. */
    title: String,
    /** The location that is the inside of a vault. */
    vault: Long?,
) {
    val scope = MainScope()
    val size = if (isWide) PrintAttributes.MediaSize.UNKNOWN_LANDSCAPE else PrintAttributes.MediaSize.UNKNOWN_PORTRAIT
    val attributes = PrintAttributes.Builder().setMediaSize(size).build()
    val job =
        getSystemService(
            PrintManager::class.java,
        ).print(title, MadeDocument(made, pages, title, scope), attributes)
    if (vault != null) {
        scope.launch {
            ferry.events.first { it is Event.VaultLocked && ferry.vaultFiles.inside(it.vaultId) == vault }
            if (job.info.state == PrintJobInfo.STATE_CREATED) job.cancel()
            made.delete()
        }
    }
}

private class MadeDocument(
    private val made: File,
    private val pages: Int,
    private val title: String,
    private val scope: CoroutineScope,
) : PrintDocumentAdapter() {
    override fun onLayout(
        before: PrintAttributes?,
        now: PrintAttributes,
        signal: CancellationSignal,
        callback: LayoutResultCallback,
        extras: Bundle?,
    ) {
        // The name a printer that saves files offers.
        val name = if (title.endsWith(".pdf", ignoreCase = true)) title else "$title.pdf"
        val info =
            PrintDocumentInfo
                .Builder(
                    name,
                ).setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
                .setPageCount(pages)
        // The pages are as they are, whatever the paper.
        callback.onLayoutFinished(info.build(), before == null)
    }

    override fun onWrite(
        wanted: Array<out PageRange>,
        into: ParcelFileDescriptor,
        signal: CancellationSignal,
        callback: WriteResultCallback,
    ) {
        val copying: Job =
            scope.launch {
                try {
                    runInterruptible(Dispatchers.IO) {
                        made.inputStream().use { from ->
                            ParcelFileDescriptor.AutoCloseOutputStream(into).use(from::copyTo)
                        }
                    }
                    callback.onWriteFinished(arrayOf(PageRange.ALL_PAGES))
                } catch (_: java.io.IOException) {
                    if (signal.isCanceled) callback.onWriteCancelled() else callback.onWriteFailed(null)
                }
            }
        signal.setOnCancelListener {
            copying.cancel()
            callback.onWriteCancelled()
        }
    }

    override fun onFinish() {
        scope.cancel()
        made.delete()
    }
}
