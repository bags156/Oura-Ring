package io.github.bags156.oura.ring

import android.annotation.SuppressLint
import android.app.NotificationManager
import android.bluetooth.BluetoothDevice
import android.content.Context
import androidx.core.app.NotificationCompat
import io.github.bags156.oura.OuraApp
import io.github.bags156.oura.R
import io.github.bags156.oura.ble.RingLink
import io.github.bags156.oura.ble.RingScanner
import io.github.bags156.oura.core.BleWriter
import io.github.bags156.oura.core.FeatureState
import io.github.bags156.oura.core.LatestVitals
import io.github.bags156.oura.core.LiveHrListener
import io.github.bags156.oura.core.PairReport
import io.github.bags156.oura.core.RingSession
import io.github.bags156.oura.core.RingStatus
import io.github.bags156.oura.core.SyncException
import io.github.bags156.oura.core.SyncProgressListener
import io.github.bags156.oura.core.SyncReport
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.health.HealthConnectExporter
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout

/** What the ring connection is doing right now (drives the UI). */
data class RingActivity(
    val busy: Boolean = false,
    val phase: String = "",
    val detail: String = "",
    val eventsSynced: Int = 0,
    val bytesLeft: Long = 0,
)

/** Live heart rate while a stream is running. */
data class LiveHr(
    val running: Boolean = false,
    val bpm: Int? = null,
    val samples: List<Pair<Long, Int>> = emptyList(),
    val startedAtMs: Long = 0,
    val error: String? = null,
)

/**
 * Every ring operation goes through here, one at a time: find the ring, open a
 * [RingLink], bind a Rust [RingSession] to it, run the operation, tear down.
 */
@SuppressLint("MissingPermission")
object RingManager {
    private val lock = Mutex()
    private val _activity = MutableStateFlow(RingActivity())
    val activity: StateFlow<RingActivity> = _activity
    private val _live = MutableStateFlow(LiveHr())
    val live: StateFlow<LiveHr> = _live
    private val _status = MutableStateFlow<RingStatus?>(null)
    val status: StateFlow<RingStatus?> = _status
    private val _features = MutableStateFlow<List<FeatureState>>(emptyList())
    val features: StateFlow<List<FeatureState>> = _features

    @Volatile private var liveSession: RingSession? = null

    private fun set(phase: String, detail: String = "", busy: Boolean = true, events: Int = 0, bytes: Long = 0) {
        _activity.value = RingActivity(busy, phase, detail, events, bytes)
        if (phase.isNotEmpty()) RingLog.d("ring", if (detail.isEmpty()) phase else "$phase — $detail")
    }

    private fun idle(detail: String = "") {
        _activity.value = RingActivity(false, "", detail)
    }

    fun readable(e: Throwable): String = when (e) {
        is SyncException.Failed -> e.v1
        is SyncException.Interrupted -> "interrupted: ${e.reason}"
        is SyncException.Storage -> "storage error: ${e.detail}"
        is kotlinx.coroutines.TimeoutCancellationException -> "timed out"
        else -> e.message ?: e.javaClass.simpleName
    }

    /**
     * Connect to the ring and run [block] with a session bound to it. Throws if another
     * operation holds the ring (unless [wait]).
     */
    private suspend fun <T> withRing(
        context: Context,
        label: String,
        device: BluetoothDevice? = null,
        wait: Boolean = false,
        block: suspend (RingSession, RingLink) -> T,
    ): T {
        if (!RingScanner.hasPermissions(context)) throw IOException("Bluetooth permission is needed")
        if (wait) lock.lock() else if (!lock.tryLock()) throw IOException("the ring is busy with another task")
        try {
            set(label, "finding your ring")
            val target = device ?: RingScanner.findRing(context, Repository.prefs.ringAddress)
            set(label, "connecting")
            val link = try {
                RingLink.connect(context, target)
            } catch (first: Exception) {
                RingLog.d("ring", "connect failed (${first.message}); retrying once")
                delay(1500)
                RingLink.connect(context, target)
            }
            var session: RingSession? = null
            try {
                val s = RingSession(object : BleWriter {
                    override fun write(data: ByteArray) = link.send(data)
                })
                session = s
                link.onFrame = { s.pushFrame(it) }
                link.onDisconnect = { reason -> runCatching { s.cancel("ring $reason") } }
                return block(s, link)
            } finally {
                link.onDisconnect = null
                session?.let { s ->
                    runCatching { s.cancel("done") }
                    runCatching { s.destroy() }
                }
                link.close()
            }
        } finally {
            lock.unlock()
        }
    }

    private fun key(): String =
        Repository.vault.load() ?: throw IOException("No ring is paired with this app yet")

    // ── sync ─────────────────────────────────────────────────────────────────

    private fun listener(): SyncProgressListener = object : SyncProgressListener {
        override fun onProgress(stage: String, bytesLeft: ULong, eventsSynced: UInt) {
            val label = when (stage) {
                "auth" -> "authenticating"
                "setup" -> "preparing the ring"
                "time" -> "setting the ring's clock"
                "sync" -> "downloading data"
                "rebase" -> "re-reading the ring's history"
                else -> stage
            }
            set("Syncing", label, events = eventsSynced.toInt(), bytes = bytesLeft.toLong())
        }
    }

    /**
     * Pull everything new from the ring into the database, then refresh the app's
     * views (and Health Connect when enabled). Retries once when the link drops.
     */
    suspend fun sync(context: Context, background: Boolean = false): Result<SyncReport> = withContext(Dispatchers.IO) {
        val prefs = Repository.prefs
        val result = runCatching {
            val key = key()
            withTimeout(15 * 60_000L) { syncWithRetry(context, key, background) }
        }
        result.onSuccess { r ->
            prefs.lastSyncUnix = System.currentTimeMillis() / 1000
            prefs.lastSyncError = null
            RingLog.d("ring", "synced ${r.eventsSynced} events (${r.inserted} new)")
            idle("Synced ${r.eventsSynced} events")
            Repository.refresh()
            maybeWarnBattery(context)
            if (prefs.healthConnect) runCatching { HealthConnectExporter.export(context) }
                .onFailure { RingLog.d("health", "export failed: ${it.message}") }
        }.onFailure { e ->
            prefs.lastSyncError = readable(e)
            idle("Sync failed: ${readable(e)}")
        }
        result
    }

    private suspend fun syncWithRetry(context: Context, key: String, background: Boolean): SyncReport {
        val prefs = Repository.prefs
        var attempt = 0
        while (true) {
            try {
                return withRing(context, if (background) "Background sync" else "Syncing") { s, _ ->
                    val st = runCatching { s.status(key, Repository.realDbPath) }.getOrNull()
                    if (st != null) _status.value = st
                    val report = s.sync(Repository.realDbPath, key, listener())
                    if (!prefs.featuresConfigured) {
                        runCatching { _features.value = s.enableRecommendedFeatures(key, Repository.realDbPath) }
                            .onSuccess { prefs.featuresConfigured = true }
                    }
                    report
                }
            } catch (e: Exception) {
                val transient = e is SyncException.Interrupted || e is IOException
                if (!transient || ++attempt > 1) throw e
                RingLog.d("ring", "sync attempt failed (${readable(e)}); retrying")
                delay(3000)
            }
        }
    }

    private fun maybeWarnBattery(context: Context) {
        val st = _status.value ?: return
        val pct = st.batteryPercent?.toInt() ?: return
        val charging = (st.chargingProgress?.toInt() ?: 0) > 0
        val prefs = Repository.prefs
        val now = System.currentTimeMillis()
        if (pct <= 15 && !charging && now - prefs.lowBatteryNotifiedAt > 12 * 3600_000L) {
            prefs.lowBatteryNotifiedAt = now
            val nm = context.getSystemService(NotificationManager::class.java)
            nm.notify(
                2,
                NotificationCompat.Builder(context, OuraApp.CHANNEL_ALERTS)
                    .setSmallIcon(R.drawable.ic_stat_ring)
                    .setContentTitle("Ring battery low ($pct%)")
                    .setContentText("Charge your ring so it keeps tracking.")
                    .setAutoCancel(true)
                    .build(),
            )
        }
    }

    // ── pairing ──────────────────────────────────────────────────────────────

    /**
     * Adopt a factory-reset ring: bond, install a fresh auth key (or [existingKey]),
     * switch on the standard measurements and run a first sync.
     *
     * The key is saved to the vault the moment the ring accepts it — it is the only copy.
     */
    suspend fun pair(context: Context, device: BluetoothDevice, existingKey: String?): Result<PairReport> =
        withContext(Dispatchers.IO) {
            runCatching {
                set("Pairing", "Bluetooth pairing")
                val bonded = RingScanner.bond(context, device)
                RingLog.d("pair", "bonded=$bonded")
                withRing(context, "Pairing", device = device, wait = true) { s, _ ->
                    set("Pairing", "installing this phone's key")
                    val report = s.pair(existingKey?.takeIf { it.isNotBlank() })
                    Repository.vault.save(report.keyHex)
                    Repository.prefs.ringAddress = device.address
                    Repository.prefs.ringSerial = report.serial
                    Repository.prefs.ringName = device.name ?: "Oura Ring"
                    Repository.prefs.demoMode = false
                    Repository.prefs.onboarded = true
                    RingLog.d("pair", "paired ${report.serial} (minted=${report.minted})")
                    set("Pairing", "turning on measurements")
                    runCatching { _features.value = s.enableRecommendedFeatures(report.keyHex, Repository.realDbPath) }
                        .onSuccess { Repository.prefs.featuresConfigured = true }
                    runCatching { _status.value = s.status(report.keyHex, Repository.realDbPath) }
                    report
                }
            }.also { r ->
                r.onFailure { idle("Pairing failed: ${readable(it)}") }
                r.onSuccess {
                    idle("Paired")
                    Repository.refresh()
                }
            }
        }

    // ── small operations ─────────────────────────────────────────────────────

    suspend fun refreshStatus(context: Context): Result<RingStatus> = withContext(Dispatchers.IO) {
        runCatching {
            withRing(context, "Checking ring") { s, _ ->
                val st = s.status(Repository.vault.load(), Repository.realDbPath)
                _status.value = st
                st
            }
        }.also { idle(it.exceptionOrNull()?.let { e -> "Couldn't reach the ring: ${readable(e)}" } ?: "") }
    }

    suspend fun loadFeatures(context: Context): Result<List<FeatureState>> = withContext(Dispatchers.IO) {
        runCatching {
            withRing(context, "Reading measurement settings") { s, _ ->
                s.featureStates(key()).also { _features.value = it }
            }
        }.also { idle() }
    }

    suspend fun setFeature(context: Context, id: UByte, on: Boolean): Result<FeatureState> = withContext(Dispatchers.IO) {
        runCatching {
            withRing(context, if (on) "Turning on" else "Turning off") { s, _ ->
                val st = s.setFeature(key(), id, on, Repository.realDbPath)
                _features.value = _features.value.map { if (it.id == id) st else it }
                st
            }
        }.also { idle() }
    }

    suspend fun latestVitals(context: Context): Result<LatestVitals> = withContext(Dispatchers.IO) {
        runCatching {
            withRing(context, "Reading latest values") { s, _ -> s.latestVitals(key()) }
        }.also { idle() }
    }

    /** Wipe the ring (key, bonds, buffered data). Sync first; the phone keeps its data. */
    suspend fun factoryReset(context: Context): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val serial = Repository.prefs.ringSerial ?: throw IOException("unknown ring serial")
            val device = RingScanner.findRing(context, Repository.prefs.ringAddress)
            val out = withRing(context, "Factory reset", device = device) { s, _ -> s.factoryReset(key(), serial) }
            RingScanner.removeBond(device)
            forgetRing()
            out
        }.also { idle() }
    }

    /** Forget the paired ring on this phone (does not touch the ring). */
    fun forgetRing() {
        Repository.vault.clear()
        Repository.prefs.ringAddress = null
        Repository.prefs.ringSerial = null
        Repository.prefs.featuresConfigured = false
        _status.value = null
        _features.value = emptyList()
    }

    // ── live heart rate ──────────────────────────────────────────────────────

    /**
     * Stream live heart rate until [stopLive] (or [maxSeconds]). Suspends for the whole
     * stream; run it from the foreground service for workouts.
     */
    suspend fun runLive(context: Context, maxSeconds: Int, onBeat: (Long, Int) -> Unit = { _, _ -> }): Result<Int> =
        withContext(Dispatchers.IO) {
            _live.value = LiveHr(running = true, startedAtMs = System.currentTimeMillis())
            val r = runCatching {
                withRing(context, "Live heart rate") { s, _ ->
                    liveSession = s
                    set("Live heart rate", "waiting for beats — keep the ring on")
                    val n = s.liveHeartRate(key(), maxSeconds.toUInt(), object : LiveHrListener {
                        override fun onSample(bpm: UShort, ibiMs: UShort) {
                            val now = System.currentTimeMillis()
                            val b = bpm.toInt()
                            val cur = _live.value
                            val samples = (cur.samples + (now to b)).let { if (it.size > 20_000) it.drop(it.size - 20_000) else it }
                            _live.value = cur.copy(bpm = b, samples = samples)
                            onBeat(now, b)
                        }
                    })
                    n.toInt()
                }
            }
            liveSession = null
            _live.value = _live.value.copy(running = false, error = r.exceptionOrNull()?.let { readable(it) })
            idle()
            r
        }

    fun stopLive() {
        liveSession?.let { runCatching { it.stopLive() } }
    }
}
