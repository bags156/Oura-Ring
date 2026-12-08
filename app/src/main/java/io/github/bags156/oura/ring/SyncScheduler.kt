package io.github.bags156.oura.ring

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import io.github.bags156.oura.data.Repository
import java.util.concurrent.TimeUnit

/** Periodic background sync with WorkManager. */
object SyncScheduler {
    private const val NAME = "ring-sync"

    fun ensureScheduled(context: Context) {
        val prefs = Repository.prefs
        val wm = WorkManager.getInstance(context)
        val connected = if (prefs.cloud) io.github.bags156.oura.data.OuraCloud.signedIn() else Repository.vault.hasKey()
        if (!prefs.backgroundSync || prefs.demoMode || !connected) {
            wm.cancelUniqueWork(NAME)
            return
        }
        val minutes = prefs.syncIntervalMin.coerceIn(15, 24 * 60).toLong()
        val req = PeriodicWorkRequestBuilder<SyncWorker>(minutes, TimeUnit.MINUTES)
            .setInitialDelay(minutes.coerceAtMost(30), TimeUnit.MINUTES)
            .build()
        wm.enqueueUniquePeriodicWork(NAME, ExistingPeriodicWorkPolicy.UPDATE, req)
    }
}

class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val prefs = Repository.prefs
        if (prefs.cloud) {
            if (!prefs.backgroundSync || prefs.demoMode || !io.github.bags156.oura.data.OuraCloud.signedIn()) return Result.success()
            RingLog.d("work", "background Oura sync")
            io.github.bags156.oura.data.OuraCloud.sync(applicationContext)
            return Result.success()
        }
        if (!prefs.backgroundSync || prefs.demoMode || !Repository.vault.hasKey()) return Result.success()
        if (RingManager.activity.value.busy || WorkoutTracker.state.value.active) return Result.success()
        RingLog.d("work", "background sync")
        RingManager.sync(applicationContext, background = true)
        return Result.success()
    }
}
