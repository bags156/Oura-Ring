package io.github.bags156.oura.data

import android.database.sqlite.SQLiteDatabase
import java.io.File
import java.time.Instant
import java.time.LocalDate

/**
 * "Share my data": everything this app has downloaded from your Oura account, as one JSON file of
 * Oura's own documents (daily readiness, sleep scores, sleep sessions, activity, stress,
 * resilience, SpO₂, VO₂ max, workouts, rest mode). Your profile (email, age, weight) and the
 * 5-minute heart-rate stream are left out. Nothing leaves the phone unless you share the file.
 */
object AccountExport {
    private val LEFT_OUT = setOf("personal_info", "ring_configuration")

    /** Writes the file into [dir] and returns it with the number of documents and days. */
    fun write(journalPath: String, dir: File): Result {
        dir.mkdirs()
        val file = File(dir, "oura-data-${LocalDate.now()}.json")
        var docs = 0
        val days = sortedSetOf<String>()
        val db = SQLiteDatabase.openDatabase(journalPath, null, SQLiteDatabase.OPEN_READONLY)
        try {
            file.bufferedWriter().use { out ->
                out.write("{\"exported\":\"${Instant.now()}\",")
                out.write("\"source\":\"Oura API v2, downloaded by the Oura Ring app\",")
                out.write("\"collections\":{")
                var collection: String? = null
                db.rawQuery("SELECT collection, day, json FROM oura_api ORDER BY collection, day, id", null).use { c ->
                    while (c.moveToNext()) {
                        val name = c.getString(0)
                        if (name in LEFT_OUT) continue
                        if (name != collection) {
                            if (collection != null) out.write("],")
                            out.write("\"${name.replace("\"", "")}\":[")
                            collection = name
                        } else {
                            out.write(",")
                        }
                        out.write(c.getString(2)) // Oura's document, already JSON
                        // Stored as days since 1970-01-01.
                        if (!c.isNull(1)) days += LocalDate.ofEpochDay(c.getLong(1)).toString()
                        docs++
                    }
                }
                if (collection != null) out.write("]")
                out.write("}}")
            }
        } finally {
            db.close()
        }
        return Result(file, docs, days.size, days.firstOrNull(), days.lastOrNull())
    }

    data class Result(val file: File, val documents: Int, val days: Int, val first: String?, val last: String?)
}
