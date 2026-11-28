package io.github.bags156.oura.ring

import android.app.Service
import android.content.Intent
import android.os.IBinder

class RingService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null
}
