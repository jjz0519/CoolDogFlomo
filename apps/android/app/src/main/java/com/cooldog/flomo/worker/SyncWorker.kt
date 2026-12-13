package com.cooldog.flomo.worker

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import com.cooldog.flomo.CoolDogApp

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
        val res = app.syncCoordinator.runBackgroundWorkerSync()
        return if (res.isSuccess) {
            Result.success()
        } else {
            Result.retry()
        }
    }
}
