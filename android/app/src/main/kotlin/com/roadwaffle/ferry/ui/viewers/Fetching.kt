package com.roadwaffle.ferry.ui.viewers

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.words.bytes
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event
import java.io.File

/** How much of a file is here that is fetched from where it is kept. */
data class Fetched(
    val done: ULong,
    /** `null` when the server does not say how large it is. */
    val all: ULong?,
) {
    val part: Float?
        get() {
            val whole = all?.takeIf { it > 0uL } ?: return null
            return (done.toDouble() / whole.toDouble()).toFloat().coerceIn(0f, 1f)
        }
}

/** The file where it can be read by its path: fetched first when it is somewhere else, and not at all once left. */
suspend fun Ferry.fetch(
    locationId: Long,
    path: String,
    onProgress: (Fetched) -> Unit,
): File =
    coroutineScope {
        val job = core.openFile(locationId, path)
        val listens =
            // At once, so that nothing is missed between the two.
            launch(start = CoroutineStart.UNDISPATCHED) {
                events.filterIsInstance<Event.OpenProgress>().collect {
                    if (it.job == job.id()) onProgress(Fetched(it.bytesDone, it.bytesTotal))
                }
            }
        try {
            File(job.wait().localPath)
        } catch (stopped: CancellationException) {
            job.cancel()
            throw stopped
        } finally {
            listens.cancel()
        }
    }

/** A bar, and how much of how much. */
@Composable
internal fun FetchProgress(
    fetched: Fetched?,
    modifier: Modifier = Modifier,
) = Column(modifier, Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
    val part = fetched?.part
    if (part == null) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
    } else {
        LinearProgressIndicator({ part }, Modifier.fillMaxWidth())
    }
    if (fetched != null && fetched.done > 0uL) {
        val context = LocalContext.current
        val done = bytes(context, fetched.done)
        Text(
            fetched.all?.let { stringResource(R.string.fetched_of, done, bytes(context, it)) } ?: done,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

/** At the foot of the file that is still coming. */
@Composable
internal fun FetchingHere(
    fetched: Fetched,
    modifier: Modifier = Modifier,
) = FetchProgress(
    fetched,
    modifier
        .padding(24.dp)
        .widthIn(max = 360.dp)
        .background(MaterialTheme.colorScheme.surfaceContainer, RoundedCornerShape(12.dp))
        .padding(16.dp)
        .testTag("fetching"),
)
