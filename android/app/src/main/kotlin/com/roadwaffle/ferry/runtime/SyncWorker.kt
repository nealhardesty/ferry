package com.roadwaffle.ferry.runtime

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import com.roadwaffle.ferry.FerryApplication
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** The time Android gives Ferry while it is closed. What is done with it is [Background.wake]. */
class SyncWorker(
    context: Context,
    parameters: WorkerParameters,
) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val runtime = (applicationContext as FerryApplication).runtime
        val ferry = runtime.ready() ?: return Result.retry()
        ferry.tellTimeZone()
        val sync = inputData.getLong(SYNC, 0L).takeIf { it != 0L }
        // In the process, not in the worker: a run that the service holds outlives the ten minutes of a job.
        val wake = runtime.scope.async { ferry.background.wake(inputData.getString(NAME).orEmpty(), sync) }
        try {
            wake.await()
        } catch (stopped: CancellationException) {
            if (!SyncService.isHolding) {
                ferry.background.log.stopped(WakeSource.of(inputData.getString(NAME).orEmpty()), stopReason)
                ferry.background.stopAtSafePoint()
                withContext(NonCancellable) { withTimeoutOrNull(STOPPING_MS) { wake.join() } }
            }
            throw stopped
        } catch (_: Exception) {
            // The core could not read its records. The regular wake tries again.
            return Result.failure()
        }
        return Result.success()
    }

    companion object {
        const val NAME = "name"
        const val SYNC = "sync"
        private const val STOPPING_MS = 5_000L
    }
}
