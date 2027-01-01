package io.github.bags156.oura.ring

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import io.github.bags156.oura.MainActivity
import io.github.bags156.oura.OuraApp
import io.github.bags156.oura.R
import io.github.bags156.oura.core.HrPoint
import io.github.bags156.oura.core.WorkoutInput
import io.github.bags156.oura.core.journalSaveWorkout
import io.github.bags156.oura.data.Repository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** A workout being tracked with live heart rate. */
data class WorkoutState(
    val active: Boolean = false,
    val kind: String = "",
    val startMs: Long = 0,
    val samples: List<Pair<Long, Int>> = emptyList(),
    val connected: Boolean = false,
    val message: String = "",
    val lastSavedId: Long = 0,
)

object WorkoutTracker {
    val state = MutableStateFlow(WorkoutState())

    fun start(context: Context, kind: String) {
        if (state.value.active) return
        state.value = WorkoutState(active = true, kind = kind, startMs = System.currentTimeMillis(), message = "Connecting to your ring…")
        RingService.start(context, RingService.ACTION_WORKOUT)
    }

    fun stop() {
        state.value = state.value.copy(active = false, message = "Saving…")
        RingManager.stopLive()
    }
}

/**
 * Keeps ring work alive while the app is in the background: a full sync, a live
 * heart-rate view, or a workout. Runs as a `connectedDevice` foreground service.
 */
class RingService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var job: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_SYNC
        if (action == ACTION_STOP) {
            RingManager.stopLive()
            if (WorkoutTracker.state.value.active) WorkoutTracker.stop()
            if (job?.isActive != true) stopSelf()
            return START_NOT_STICKY
        }
        val title = when (action) {
            ACTION_WORKOUT -> "Workout in progress"
            ACTION_LIVE -> "Live heart rate"
            else -> "Syncing with your ring"
        }
        try {
            ServiceCompat.startForeground(
                this,
                NOTIF_ID,
                notification(title, ""),
                if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0,
            )
        } catch (e: Exception) {
            RingLog.d("service", "could not start in the foreground: ${e.message}")
            stopSelf()
            return START_NOT_STICKY
        }
        if (job?.isActive == true) return START_NOT_STICKY
        job = scope.launch {
            try {
                when (action) {
                    ACTION_WORKOUT -> runWorkout()
                    ACTION_LIVE -> RingManager.runLive(applicationContext, 10 * 60)
                    else -> RingManager.sync(applicationContext)
                }
            } finally {
                ServiceCompat.stopForeground(this@RingService, ServiceCompat.STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
        return START_NOT_STICKY
    }

    private suspend fun runWorkout() {
        val ctx = applicationContext
        val nm = getSystemService(NotificationManager::class.java)
        var lastNotif = 0L
        // reconnect while the workout is still running (the ring can drop the link)
        while (WorkoutTracker.state.value.active) {
            WorkoutTracker.state.value = WorkoutTracker.state.value.copy(connected = false, message = "Connecting to your ring…")
            val r = RingManager.runLive(ctx, 4 * 3600) { t, bpm ->
                val st = WorkoutTracker.state.value
                WorkoutTracker.state.value = st.copy(samples = st.samples + (t / 1000 to bpm), connected = true, message = "")
                if (t - lastNotif > 5000) {
                    lastNotif = t
                    val mins = (t - st.startMs) / 60000
                    nm.notify(NOTIF_ID, notification("Workout · ${st.kind}", "♥ $bpm bpm · $mins min"))
                }
            }
            if (!WorkoutTracker.state.value.active) break
            WorkoutTracker.state.value = WorkoutTracker.state.value.copy(
                connected = false,
                message = "Lost the ring (${r.exceptionOrNull()?.let { RingManager.readable(it) } ?: "stream ended"}); reconnecting…",
            )
            delay(4000)
        }
        saveWorkout()
    }

    private suspend fun saveWorkout() {
        val st = WorkoutTracker.state.value
        val end = System.currentTimeMillis() / 1000
        val start = st.startMs / 1000
        if (end - start < 60) {
            WorkoutTracker.state.value = WorkoutState(message = "Workout too short to save")
            return
        }
        // one point per 5 seconds is plenty for charts and calories
        val points = st.samples.groupBy { it.first / 5 }.map { (_, v) -> HrPoint(v.first().first, v.map { it.second }.average()) }
        val id = runCatching {
            journalSaveWorkout(
                Repository.journalPath,
                Repository.dbPath,
                WorkoutInput(
                    id = 0,
                    startUnix = start,
                    endUnix = end,
                    kind = st.kind,
                    intensity = "",
                    hr = points,
                    kcalOverride = null,
                    note = "",
                    source = "live",
                ),
            )
        }.getOrDefault(0L)
        WorkoutTracker.state.value = WorkoutState(message = if (id > 0) "Workout saved" else "Couldn't save the workout", lastSavedId = id)
        Repository.refresh()
    }

    private fun notification(title: String, text: String): Notification {
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this,
            1,
            Intent(this, RingService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, OuraApp.CHANNEL_CONNECTION)
            .setSmallIcon(R.drawable.ic_stat_ring)
            .setContentTitle(title)
            .setContentText(text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .addAction(0, "Stop", stop)
            .build()
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val ACTION_SYNC = "sync"
        const val ACTION_LIVE = "live"
        const val ACTION_WORKOUT = "workout"
        const val ACTION_STOP = "stop"
        private const val NOTIF_ID = 1

        fun start(context: Context, action: String) {
            val i = Intent(context, RingService::class.java).setAction(action)
            ContextCompat.startForegroundService(context, i)
        }

        fun stop(context: Context) {
            context.startService(Intent(context, RingService::class.java).setAction(ACTION_STOP))
        }
    }
}
