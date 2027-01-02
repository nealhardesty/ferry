package com.roadwaffle.ferry.runtime

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.roadwaffle.ferry.FerryApplication
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Keeps Ferry going while it copies what another app handed over with Ferry closed (SPEC §21.2). What is not done
 * when Android ends it goes on the next time Ferry runs. A name that is taken waits for the person, who is told.
 */
class CarryWorker(
    context: Context,
    parameters: WorkerParameters,
) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val ferry = (applicationContext as FerryApplication).runtime.ready() ?: return Result.retry()
        SyncService.hold(applicationContext)
        val rest =
            withTimeoutOrNull(LONGEST_MS) {
                ferry.transfers.state.first { state -> state.active.all { it.waitsForSomebody } }
            }
        if (rest?.active?.isNotEmpty() == true && !Visibility.isVisible) AskedNotice.question(applicationContext)
        return Result.success()
    }

    companion object {
        private const val NAME = "ferry.carry"

        /** Android stops a job after ten minutes. */
        private const val LONGEST_MS = 9 * 60_000L

        fun begin(context: Context) =
            WorkManager
                .getInstance(context)
                .enqueueUniqueWork(
                    NAME,
                    ExistingWorkPolicy.APPEND_OR_REPLACE,
                    OneTimeWorkRequestBuilder<CarryWorker>().build(),
                ).let { }
    }
}

private val uniffi.ferry_ffi.TransferRecord.waitsForSomebody: Boolean get() = question != null || mobileData != null
