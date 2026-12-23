package io.github.bags156.oura.data

import android.content.Context
import android.net.Uri
import io.github.bags156.oura.core.appViewJson
import io.github.bags156.oura.core.cloudDayJson
import io.github.bags156.oura.core.cloudCompareJson
import io.github.bags156.oura.core.cloudStatus
import io.github.bags156.oura.core.cloudViewJson
import io.github.bags156.oura.core.cloudWriteDemo
import io.github.bags156.oura.core.dayDetailJson
import io.github.bags156.oura.core.getProfileJson
import io.github.bags156.oura.core.journalGetSetting
import io.github.bags156.oura.core.journalSetSetting
import io.github.bags156.oura.core.ouraHistoryClear
import io.github.bags156.oura.core.ouraHistoryStatus
import io.github.bags156.oura.core.ouraImport
import io.github.bags156.oura.core.writeDemoExport
import io.github.bags156.oura.core.setProfileJson
import io.github.bags156.oura.core.writeDemoData
import io.github.bags156.oura.ring.KeyVault
import io.github.bags156.oura.ring.RingLog
import java.io.File
import java.util.TimeZone
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Where the data lives and the current view model.
 *
 * Real ring data:  files/ring/oura.db (+ profile.json, feature_modes.json) and journal.db
 * Demo data:       files/demo/… (same layout; never mixed with the real ring)
 * Oura account:    files/cloud/journal.db (what the Oura API returned + your tags)
 * Account demo:    files/cloud_demo/journal.db
 */
object Repository {
    lateinit var app: Context
        private set
    lateinit var prefs: Prefs
        private set
    lateinit var vault: KeyVault
        private set

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val refreshLock = Mutex()
    private val _view = MutableStateFlow<AppView?>(null)
    val view: StateFlow<AppView?> = _view
    private val _refreshing = MutableStateFlow(false)
    val refreshing: StateFlow<Boolean> = _refreshing

    /** Set up by the app's start, which runs before anything reads from outside. */
    val ready: Boolean get() = this::app.isInitialized

    /** The current view, or the last one saved, for readers outside the screen (the launcher). */
    fun latestView(): AppView? = _view.value ?: runCatching {
        cacheFile().takeIf { it.exists() }?.let { AppView(JSONObject(it.readText())) }
    }.getOrNull()

    fun init(context: Context) {
        app = context.applicationContext
        prefs = Prefs(app)
        vault = KeyVault(app)
        OuraCloud.init(app)
        scope.launch {
            // show the last computed view immediately, then recompute
            runCatching {
                val f = cacheFile()
                if (f.exists()) _view.value = AppView(JSONObject(f.readText()))
            }
            refresh()
        }
        // The launcher's "Your apps" block reads today's readiness again whenever the view changes.
        scope.launch { view.collect { io.github.bags156.oura.signals.SignalsProvider.changed(app) } }
    }

    private fun dir(name: String): File = File(app.filesDir, name).apply { mkdirs() }
    private val activeDir: File
        get() = dir(
            when {
                prefs.cloud && prefs.demoMode -> "cloud_demo"
                prefs.cloud -> "cloud"
                prefs.demoMode -> "demo"
                else -> "ring"
            },
        )

    /** Your Oura account's store — fetches always write here, even in demo mode. */
    val cloudJournalPath: String get() = File(dir("cloud"), "journal.db").path

    /** The database the UI reads (demo or real). */
    val dbPath: String get() = File(activeDir, "oura.db").path
    val journalPath: String get() = File(activeDir, "journal.db").path

    /** The real ring database — sync always writes here, even in demo mode. */
    val realDbPath: String get() = File(dir("ring"), "oura.db").path
    val realJournalPath: String get() = File(dir("ring"), "journal.db").path

    /** Your own measurements (blood pressure, labs, glucose) live in one place, the same in either mode. */
    val measuresPath: String get() = if (prefs.demoMode) journalPath else realJournalPath

    private fun cacheFile(): File = File(activeDir, "view_cache.json")

    fun tzHours(): Double = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 3_600_000.0

    /** Pull the phone's step counts from Health Connect (at most every 3 hours). */
    suspend fun syncPhoneSteps(force: Boolean = false) = withContext(Dispatchers.IO) {
        if (prefs.cloud) return@withContext
        if (!prefs.phoneSteps || prefs.demoMode) return@withContext
        val now = System.currentTimeMillis() / 1000
        if (!force && now - prefs.lastPhoneStepsUnix < 3 * 3600) return@withContext
        val n = runCatching { io.github.bags156.oura.health.PhoneSteps.sync(app, realJournalPath) }.getOrDefault(-1)
        if (n >= 0) prefs.lastPhoneStepsUnix = now
    }

    /** Pull glucose readings from Health Connect (at most every 15 minutes). */
    suspend fun syncGlucose(force: Boolean = false) = withContext(Dispatchers.IO) {
        if (!prefs.glucose || prefs.demoMode) return@withContext
        val now = System.currentTimeMillis() / 1000
        if (!force && now - prefs.lastGlucoseUnix < 15 * 60) return@withContext
        val n = runCatching { io.github.bags156.oura.health.Glucose.sync(app, measuresPath) }.getOrDefault(-1)
        if (n >= 0) prefs.lastGlucoseUnix = now
    }

    /** Recompute the view model from the database (off the main thread). */
    suspend fun refresh() = withContext(Dispatchers.Default) {
        runCatching { syncPhoneSteps() }
        runCatching { syncGlucose() }
        refreshLock.withLock {
            _refreshing.value = true
            try {
                val t0 = System.currentTimeMillis()
                val json = if (prefs.cloud) cloudViewJson(journalPath, measuresPath, tzHours(), 120u) else appViewJson(dbPath, journalPath, measuresPath, tzHours(), 120u)
                val obj = JSONObject(json)
                _view.value = AppView(obj)
                runCatching { cacheFile().writeText(json) }
                RingLog.d("data", "view rebuilt in ${System.currentTimeMillis() - t0} ms")
            } catch (e: Throwable) {
                RingLog.d("data", "view failed: ${e.message}")
            } finally {
                _refreshing.value = false
            }
        }
    }

    fun refreshAsync() {
        scope.launch { refresh() }
    }

    /** Pull from your Oura account in the background (no-op in demo / when signed out). */
    fun syncCloudAsync(context: Context, full: Boolean = false) {
        if (!prefs.cloud || prefs.demoMode || !OuraCloud.signedIn()) return
        scope.launch { OuraCloud.sync(context.applicationContext, full) }
    }

    /** Switch between your Oura account ("cloud") and the ring over Bluetooth ("ring"). */
    suspend fun setSource(source: String) = withContext(Dispatchers.IO) {
        if (prefs.source == source) return@withContext
        prefs.source = source
        _view.value = null
        if (prefs.demoMode) ensureDemoData()
        refresh()
    }

    /** What's stored from your Oura account. */
    fun cloudStatusJson(): JSONObject = runCatching { JSONObject(cloudStatus(cloudJournalPath)) }.getOrDefault(JSONObject())

    /** Switch to the demo database (generating it the first time). */
    suspend fun enterDemo() = withContext(Dispatchers.IO) {
        prefs.demoMode = true
        ensureDemoData()
        _view.value = null
        refresh()
    }

    private fun ensureDemoData() {
        if (prefs.cloud) {
            val empty = runCatching { JSONObject(cloudStatus(journalPath)).optJSONObject("last") == null }.getOrDefault(true)
            if (empty) {
                runCatching { cloudWriteDemo(journalPath, 365u, tzHours()) }
                    .onFailure { RingLog.d("data", "account demo failed: ${it.message}") }
            }
            return
        }
        val db = dbPath
        if (!File(db).exists()) {
            runCatching {
                writeDemoData(db, 45u, tzHours())
                setProfileJson(db, """{"sex":"M","age":34,"height_m":1.8,"weight_kg":80,"ring_size":10}""")
                importDemoHistory()
            }.onFailure { RingLog.d("data", "demo data failed: ${it.message}") }
        }
    }

    suspend fun leaveDemo() = withContext(Dispatchers.IO) {
        prefs.demoMode = false
        _view.value = null
        refresh()
    }

    suspend fun regenerateDemo() = withContext(Dispatchers.IO) {
        if (!prefs.demoMode) return@withContext
        runCatching {
            if (prefs.cloud) {
                cloudWriteDemo(journalPath, 365u, tzHours())
            } else {
                writeDemoData(dbPath, 45u, tzHours())
                importDemoHistory()
            }
        }
        refresh()
    }

    /** Demo mode also gets a synthetic Oura history, so calibration can be explored. */
    private fun importDemoHistory() {
        val zip = File(app.cacheDir, "demo_oura_export.zip")
        writeDemoExport(zip.path, 240u, 46u, tzHours())
        ouraImport(journalPath, dbPath, zip.path, tzHours())
        zip.delete()
    }

    /** Any date's day view (the ring's data as of that day, or your Oura history). */
    suspend fun dayDetail(ymd: String): DayView = withContext(Dispatchers.Default) {
        DayView(
            runCatching {
                JSONObject(if (prefs.cloud) cloudDayJson(journalPath, ymd, tzHours()) else dayDetailJson(dbPath, journalPath, ymd, tzHours()))
            }.getOrDefault(JSONObject().put("ymd", ymd).put("empty", true)),
        )
    }

    // Oura history import + calibration ----------------------------------------

    /**
     * Import an Oura data export (ZIP or CSV) picked by the user. It always goes into
     * the real ring journal, even in demo mode. Returns the report JSON.
     */
    suspend fun importOuraExport(uri: Uri): Result<JSONObject> = withContext(Dispatchers.IO) {
        runCatching {
            val tmp = File(app.cacheDir, "oura_import_${System.currentTimeMillis()}")
            try {
                app.contentResolver.openInputStream(uri)?.use { input ->
                    tmp.outputStream().use { input.copyTo(it) }
                } ?: error("Couldn't open the file")
                JSONObject(ouraImport(realJournalPath, realDbPath, tmp.path, tzHours()))
            } finally {
                tmp.delete()
            }
        }.also { refresh() }
    }

    /** Last import + calibration report for the screen's current data (demo or real). */
    /** What direct ring mode has learned from your Oura account (or an export): the real ring journal's history status. */
    fun directModeStatus(): JSONObject = runCatching { JSONObject(ouraHistoryStatus(realJournalPath)) }.getOrDefault(JSONObject())

    /** Shadow mode: this app's own math on your Oura account's measurements, next to Oura's. */
    suspend fun compareJson(): JSONObject = withContext(Dispatchers.IO) {
        runCatching { JSONObject(cloudCompareJson(cloudJournalPath, tzHours(), 30u)) }.getOrDefault(JSONObject())
    }

    fun historyStatus(): JSONObject = runCatching { JSONObject(ouraHistoryStatus(journalPath)) }.getOrDefault(JSONObject())

    suspend fun clearHistory() = withContext(Dispatchers.IO) {
        runCatching { ouraHistoryClear(journalPath) }
        refresh()
    }

    /** A VO₂max from a lab test or another device; anchors the estimate from today. */
    suspend fun setManualVo2(vo2: Double?) = withContext(Dispatchers.IO) {
        val day = java.time.LocalDate.now().toEpochDay()
        journalSetSetting(journalPath, "vo2max_manual", if (vo2 == null) "" else JSONObject().put("vo2", vo2).put("day", day).toString())
        refresh()
    }

    // profile + goals --------------------------------------------------------

    fun profile(): Profile = Profile.fromJson(JSONObject(getProfileJson(dbPath)))

    suspend fun saveProfile(p: Profile) = withContext(Dispatchers.IO) {
        setProfileJson(dbPath, p.toJson().toString())
        refresh()
    }

    fun setting(key: String): String? = journalGetSetting(journalPath, key)

    suspend fun setSetting(key: String, value: String) = withContext(Dispatchers.IO) {
        journalSetSetting(journalPath, key, value)
        refresh()
    }
}

data class Profile(
    val sex: String = "M",
    val age: Double = 30.0,
    val heightM: Double = 1.78,
    val weightKg: Double = 75.0,
    val ringSize: Double = 10.0,
) {
    fun toJson(): JSONObject = JSONObject()
        .put("sex", sex)
        .put("age", age)
        .put("height_m", heightM)
        .put("weight_kg", weightKg)
        .put("ring_size", ringSize)

    companion object {
        fun fromJson(j: JSONObject) = Profile(
            sex = j.optString("sex", "M"),
            age = j.optDouble("age", 30.0),
            heightM = j.optDouble("height_m", 1.78),
            weightKg = j.optDouble("weight_kg", 75.0),
            ringSize = j.optDouble("ring_size", 10.0),
        )
    }
}
