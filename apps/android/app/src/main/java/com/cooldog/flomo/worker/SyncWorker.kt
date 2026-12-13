package com.cooldog.flomo.worker

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import com.cooldog.flomo.CoolDogApp
import com.cooldog.flomo.data.BackgroundSyncOutcome

class SyncWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {

    override suspend fun doWork(): Result {
        val app = applicationContext as? CoolDogApp ?: return Result.failure()
        val cfg = app.prefs.getSyncConfig()
        if (!cfg.isReady) {
            return Result.success()
        }
        return when (app.syncCoordinator.runBackgroundWorkerSync()) {
            BackgroundSyncOutcome.SUCCESS -> Result.success()
            BackgroundSyncOutcome.PERMANENT_FAILURE -> Result.failure()
            BackgroundSyncOutcome.RETRY -> {
                if (runAttemptCount >= MAX_RETRY_ATTEMPTS) {
                    Result.failure()
                } else {
                    Result.retry()
                }
            }
        }
    }

    companion object {
        private const val MAX_RETRY_ATTEMPTS = 5
    }
}
