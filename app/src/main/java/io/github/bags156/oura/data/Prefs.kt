package io.github.bags156.oura.data

import android.content.Context
import android.content.SharedPreferences
import java.util.Locale

/** Small settings that live outside the Rust databases. */
class Prefs(context: Context) {
    private val p: SharedPreferences = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var ringAddress: String?
        get() = p.getString("ring_address", null)
        set(v) = p.edit().putString("ring_address", v).apply()

    var ringSerial: String?
        get() = p.getString("ring_serial", null)
        set(v) = p.edit().putString("ring_serial", v).apply()

    var ringName: String?
        get() = p.getString("ring_name", null)
        set(v) = p.edit().putString("ring_name", v).apply()

    var demoMode: Boolean
        get() = p.getBoolean("demo_mode", false)
        set(v) = p.edit().putBoolean("demo_mode", v).apply()

    /**
     * Where the data comes from: "cloud" = your Oura account (the Oura app keeps the
     * ring; this app reads Oura's numbers through the Oura API), "ring" = this app
     * talks to the ring over Bluetooth instead of the Oura app.
     */
    var source: String
        get() = p.getString("source", null) ?: "ring"
        set(v) = p.edit().putString("source", v).apply()

    val cloud: Boolean get() = source == "cloud"

    var lastCloudSyncUnix: Long
        get() = p.getLong("last_cloud_sync_unix", 0L)
        set(v) = p.edit().putLong("last_cloud_sync_unix", v).apply()

    var lastCloudError: String?
        get() = p.getString("last_cloud_error", null)
        set(v) = p.edit().putString("last_cloud_error", v).apply()

    /** The first big fetch (a year back) finished. */
    var cloudBackfilled: Boolean
        get() = p.getBoolean("cloud_backfilled", false)
        set(v) = p.edit().putBoolean("cloud_backfilled", v).apply()

    /** How far back the first fetch goes. */
    var cloudBackfillDays: Int
        get() = p.getInt("cloud_backfill_days", 365)
        set(v) = p.edit().putInt("cloud_backfill_days", v).apply()

    var onboarded: Boolean
        get() = p.getBoolean("onboarded", false)
        set(v) = p.edit().putBoolean("onboarded", v).apply()

    /** "imperial" or "metric" */
    var units: String
        get() = p.getString("units", null) ?: defaultUnits()
        set(v) = p.edit().putString("units", v).apply()

    val imperial: Boolean get() = units == "imperial"

    var backgroundSync: Boolean
        get() = p.getBoolean("background_sync", true)
        set(v) = p.edit().putBoolean("background_sync", v).apply()

    /** minutes between background syncs */
    var syncIntervalMin: Int
        get() = p.getInt("sync_interval_min", 60)
        set(v) = p.edit().putInt("sync_interval_min", v).apply()

    var healthConnect: Boolean
        get() = p.getBoolean("health_connect", false)
        set(v) = p.edit().putBoolean("health_connect", v).apply()

    var lastSyncUnix: Long
        get() = p.getLong("last_sync_unix", 0L)
        set(v) = p.edit().putLong("last_sync_unix", v).apply()

    var lastSyncError: String?
        get() = p.getString("last_sync_error", null)
        set(v) = p.edit().putString("last_sync_error", v).apply()

    /** Calibrate the ring's steps with the phone's own step count (Health Connect, read). */
    var phoneSteps: Boolean
        get() = p.getBoolean("phone_steps", false)
        set(v) = p.edit().putBoolean("phone_steps", v).apply()

    var glucose: Boolean
        get() = p.getBoolean("glucose", false)
        set(v) = p.edit().putBoolean("glucose", v).apply()

    var lastGlucoseUnix: Long
        get() = p.getLong("last_glucose_unix", 0L)
        set(v) = p.edit().putLong("last_glucose_unix", v).apply()

    var lastPhoneStepsUnix: Long
        get() = p.getLong("last_phone_steps_unix", 0L)
        set(v) = p.edit().putLong("last_phone_steps_unix", v).apply()

    var lastHealthExportUnix: Long
        get() = p.getLong("last_hc_export_unix", 0L)
        set(v) = p.edit().putLong("last_hc_export_unix", v).apply()

    var lowBatteryNotifiedAt: Long
        get() = p.getLong("low_battery_notified", 0L)
        set(v) = p.edit().putLong("low_battery_notified", v).apply()

    var featuresConfigured: Boolean
        get() = p.getBoolean("features_configured", false)
        set(v) = p.edit().putBoolean("features_configured", v).apply()

    private fun defaultUnits(): String =
        when (Locale.getDefault().country) {
            "US", "LR", "MM" -> "imperial"
            else -> "metric"
        }
}
