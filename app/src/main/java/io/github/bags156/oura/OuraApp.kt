package io.github.bags156.oura

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.ring.SyncScheduler

class OuraApp : Application() {
    override fun onCreate() {
        super.onCreate()
        createChannels(this)
        Repository.init(this)
        SyncScheduler.ensureScheduled(this)
    }

    companion object {
        const val CHANNEL_CONNECTION = "ring_connection"
        const val CHANNEL_ALERTS = "ring_alerts"

        fun createChannels(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java)
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_CONNECTION, "Ring connection", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "Shown while the app syncs with your ring or tracks a workout"
                    setShowBadge(false)
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_ALERTS, "Ring alerts", NotificationManager.IMPORTANCE_DEFAULT).apply {
                    description = "Low battery and sync problems"
                },
            )
        }
    }
}
