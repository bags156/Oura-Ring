package io.github.bags156.oura.data

import android.content.Context
import io.github.bags156.oura.core.appViewJson
import io.github.bags156.oura.core.getProfileJson
import io.github.bags156.oura.core.journalGetSetting
import io.github.bags156.oura.core.journalSetSetting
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

    fun init(context: Context) {
        app = context.applicationContext
        prefs = Prefs(app)
        vault = KeyVault(app)
        scope.launch {
            // show the last computed view immediately, then recompute
            runCatching {
                val f = cacheFile()
                if (f.exists()) _view.value = AppView(JSONObject(f.readText()))
            }
            refresh()
        }
    }

    private fun dir(name: String): File = File(app.filesDir, name).apply { mkdirs() }
    private val activeDir: File get() = dir(if (prefs.demoMode) "demo" else "ring")

    /** The database the UI reads (demo or real). */
    val dbPath: String get() = File(activeDir, "oura.db").path
    val journalPath: String get() = File(activeDir, "journal.db").path

    /** The real ring database — sync always writes here, even in demo mode. */
    val realDbPath: String get() = File(dir("ring"), "oura.db").path
    val realJournalPath: String get() = File(dir("ring"), "journal.db").path

    private fun cacheFile(): File = File(activeDir, "view_cache.json")

    fun tzHours(): Double = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 3_600_000.0

    /** Recompute the view model from the database (off the main thread). */
    suspend fun refresh() = withContext(Dispatchers.Default) {
        refreshLock.withLock {
            _refreshing.value = true
            try {
                val t0 = System.currentTimeMillis()
                val json = appViewJson(dbPath, journalPath, tzHours(), 120u)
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

    /** Switch to the demo database (generating it the first time). */
    suspend fun enterDemo() = withContext(Dispatchers.IO) {
        prefs.demoMode = true
        val db = dbPath
        if (!File(db).exists()) {
            runCatching {
                writeDemoData(db, 45u, tzHours())
                setProfileJson(db, """{"sex":"M","age":34,"height_m":1.8,"weight_kg":80,"ring_size":10}""")
            }.onFailure { RingLog.d("data", "demo data failed: ${it.message}") }
        }
        _view.value = null
        refresh()
    }

    suspend fun leaveDemo() = withContext(Dispatchers.IO) {
        prefs.demoMode = false
        _view.value = null
        refresh()
    }

    suspend fun regenerateDemo() = withContext(Dispatchers.IO) {
        if (!prefs.demoMode) return@withContext
        runCatching { writeDemoData(dbPath, 45u, tzHours()) }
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
