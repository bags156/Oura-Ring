//! The app's own journal: tags, workouts, rest mode, spot readings and settings.
//!
//! Kept in a separate SQLite file (`journal.db`) so the ring database stays exactly
//! the upstream `oura-store` schema (and stays replayable on the desktop tools).

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    unix INTEGER NOT NULL,
    tag TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS workouts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    start_unix INTEGER NOT NULL,
    end_unix INTEGER NOT NULL,
    kind TEXT NOT NULL,
    intensity TEXT NOT NULL DEFAULT '',
    avg_hr REAL,
    max_hr REAL,
    kcal REAL,
    hr_json TEXT NOT NULL DEFAULT '[]',
    note TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'manual'
);
CREATE TABLE IF NOT EXISTS rest_mode (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    start_unix INTEGER NOT NULL,
    end_unix INTEGER
);
CREATE TABLE IF NOT EXISTS spot_readings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    unix INTEGER NOT NULL,
    kind TEXT NOT NULL,
    value REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS dismissed (
    key TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS oura_history (
    day INTEGER PRIMARY KEY,
    json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS phone_steps (
    hour INTEGER PRIMARY KEY,
    steps REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS oura_api (
    collection TEXT NOT NULL,
    id TEXT NOT NULL,
    day INTEGER,
    json TEXT NOT NULL,
    PRIMARY KEY (collection, id)
);
CREATE TABLE IF NOT EXISTS oura_api_hr (
    unix INTEGER PRIMARY KEY,
    bpm REAL NOT NULL,
    source TEXT
);
CREATE TABLE IF NOT EXISTS oura_nights (
    day INTEGER PRIMARY KEY,
    json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS measures (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    unix INTEGER NOT NULL,
    kind TEXT NOT NULL,
    value REAL NOT NULL,
    value2 REAL,
    unit TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'manual',
    note TEXT NOT NULL DEFAULT '',
    UNIQUE (kind, unix, source)
);
CREATE INDEX IF NOT EXISTS measures_kind_unix ON measures (kind, unix);
";

pub fn open(path: &str) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

pub fn add_tag(path: &str, unix: i64, tag: &str, note: &str) -> rusqlite::Result<i64> {
    let c = open(path)?;
    c.execute(
        "INSERT INTO tags (unix, tag, note) VALUES (?1, ?2, ?3)",
        params![unix, tag.trim(), note.trim()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn delete_row(path: &str, table: &str, id: i64) -> rusqlite::Result<()> {
    let table = match table {
        "tags" | "workouts" | "spot_readings" | "measures" => table,
        _ => return Ok(()),
    };
    let c = open(path)?;
    c.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])?;
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct Workout {
    pub id: i64,
    pub start_unix: i64,
    pub end_unix: i64,
    pub kind: String,
    pub intensity: String,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub kcal: Option<f64>,
    /// `[[unix, bpm], …]`
    pub hr: Vec<(i64, f64)>,
    pub note: String,
    pub source: String,
}

impl Workout {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "start_unix": self.start_unix,
            "end_unix": self.end_unix,
            "duration_min": ((self.end_unix - self.start_unix) as f64 / 60.0).round(),
            "kind": self.kind,
            "intensity": self.intensity,
            "avg_hr": self.avg_hr.map(f64::round),
            "max_hr": self.max_hr.map(f64::round),
            "kcal": self.kcal.map(f64::round),
            "hr": self.hr.iter().map(|(t, v)| json!([t, v])).collect::<Vec<_>>(),
            "note": self.note,
            "source": self.source,
        })
    }
}

/// Keytel et al. (2005) energy expenditure from heart rate, kcal/min.
pub fn keytel_kcal_per_min(hr: f64, weight_kg: f64, age: f64, female: bool) -> f64 {
    let kj = if female {
        -20.4022 + 0.4472 * hr - 0.1263 * weight_kg + 0.074 * age
    } else {
        -55.0969 + 0.6309 * hr + 0.1988 * weight_kg + 0.2017 * age
    };
    (kj / 4.184).max(0.0)
}

pub fn save_workout(path: &str, w: &Workout) -> rusqlite::Result<i64> {
    let c = open(path)?;
    let hr_json = serde_json::to_string(
        &w.hr.iter().map(|(t, v)| json!([t, v])).collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".into());
    if w.id > 0 {
        c.execute(
            "UPDATE workouts SET start_unix=?1, end_unix=?2, kind=?3, intensity=?4, avg_hr=?5,
             max_hr=?6, kcal=?7, hr_json=?8, note=?9, source=?10 WHERE id=?11",
            params![
                w.start_unix, w.end_unix, w.kind, w.intensity, w.avg_hr, w.max_hr, w.kcal,
                hr_json, w.note, w.source, w.id
            ],
        )?;
        Ok(w.id)
    } else {
        c.execute(
            "INSERT INTO workouts (start_unix, end_unix, kind, intensity, avg_hr, max_hr, kcal, hr_json, note, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                w.start_unix, w.end_unix, w.kind, w.intensity, w.avg_hr, w.max_hr, w.kcal,
                hr_json, w.note, w.source
            ],
        )?;
        Ok(c.last_insert_rowid())
    }
}

pub fn workouts(path: &str) -> rusqlite::Result<Vec<Workout>> {
    let c = open(path)?;
    let mut st = c.prepare(
        "SELECT id, start_unix, end_unix, kind, intensity, avg_hr, max_hr, kcal, hr_json, note, source
         FROM workouts ORDER BY start_unix DESC",
    )?;
    let rows = st.query_map([], |r| {
        let hr_json: String = r.get(8)?;
        let hr = serde_json::from_str::<Vec<(i64, f64)>>(&hr_json).unwrap_or_default();
        Ok(Workout {
            id: r.get(0)?,
            start_unix: r.get(1)?,
            end_unix: r.get(2)?,
            kind: r.get(3)?,
            intensity: r.get(4)?,
            avg_hr: r.get(5)?,
            max_hr: r.get(6)?,
            kcal: r.get(7)?,
            hr,
            note: r.get(9)?,
            source: r.get(10)?,
        })
    })?;
    rows.collect()
}

pub fn tags(path: &str) -> rusqlite::Result<Vec<Value>> {
    let c = open(path)?;
    let mut st = c.prepare("SELECT id, unix, tag, note FROM tags ORDER BY unix DESC")?;
    let rows = st.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "unix": r.get::<_, i64>(1)?,
            "tag": r.get::<_, String>(2)?,
            "note": r.get::<_, String>(3)?,
        }))
    })?;
    rows.collect()
}

/// A measurement you enter or that arrives from another app: blood pressure
/// (`bp`: value = systolic, value2 = diastolic), glucose (`glucose`, mg/dL) or a lab
/// result (`lab:<key>`, e.g. `lab:ldl`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measure {
    pub id: i64,
    pub unix: i64,
    pub kind: String,
    pub value: f64,
    pub value2: Option<f64>,
    pub unit: String,
    pub source: String,
    pub note: String,
}

impl Measure {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "unix": self.unix, "kind": self.kind, "value": self.value,
            "value2": self.value2, "unit": self.unit, "source": self.source, "note": self.note,
        })
    }
}

/// Adds (or replaces, for the same kind, time and source) one measurement.
pub fn add_measure(path: &str, m: &Measure) -> rusqlite::Result<i64> {
    let c = open(path)?;
    c.execute(
        "INSERT OR REPLACE INTO measures (unix, kind, value, value2, unit, source, note)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![m.unix, m.kind.trim(), m.value, m.value2, m.unit, m.source, m.note.trim()],
    )?;
    Ok(c.last_insert_rowid())
}

/// Adds many measurements of one source in a single transaction (glucose imports).
pub fn add_measures(path: &str, ms: &[Measure]) -> rusqlite::Result<usize> {
    let mut c = open(path)?;
    let tx = c.transaction()?;
    let mut n = 0;
    {
        let mut st = tx.prepare(
            "INSERT OR REPLACE INTO measures (unix, kind, value, value2, unit, source, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for m in ms {
            n += st.execute(params![m.unix, m.kind, m.value, m.value2, m.unit, m.source, m.note])?;
        }
    }
    tx.commit()?;
    Ok(n)
}

/// Measurements whose kind starts with `kind_prefix`, since `since_unix`, oldest first.
pub fn measures(path: &str, kind_prefix: &str, since_unix: i64) -> Vec<Measure> {
    let Ok(c) = open(path) else { return vec![] };
    let Ok(mut st) = c.prepare(
        "SELECT id, unix, kind, value, value2, unit, source, note FROM measures
         WHERE substr(kind, 1, length(?1)) = ?1 AND unix >= ?2 ORDER BY unix",
    ) else {
        return vec![];
    };
    st.query_map(params![kind_prefix, since_unix], |r| {
        Ok(Measure {
            id: r.get(0)?,
            unix: r.get(1)?,
            kind: r.get(2)?,
            value: r.get(3)?,
            value2: r.get(4)?,
            unit: r.get(5)?,
            source: r.get(6)?,
            note: r.get(7)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn add_spot_reading(path: &str, unix: i64, kind: &str, value: f64) -> rusqlite::Result<()> {
    let c = open(path)?;
    c.execute(
        "INSERT INTO spot_readings (unix, kind, value) VALUES (?1, ?2, ?3)",
        params![unix, kind, value],
    )?;
    Ok(())
}

pub fn spot_readings(path: &str, limit: u32) -> rusqlite::Result<Vec<Value>> {
    let c = open(path)?;
    let mut st = c.prepare("SELECT id, unix, kind, value FROM spot_readings ORDER BY unix DESC LIMIT ?1")?;
    let rows = st.query_map(params![limit], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "unix": r.get::<_, i64>(1)?,
            "kind": r.get::<_, String>(2)?,
            "value": r.get::<_, f64>(3)?,
        }))
    })?;
    rows.collect()
}

/// Rest mode periods `(start, end)`; `end == None` means it is on now.
pub fn rest_periods(path: &str) -> rusqlite::Result<Vec<(i64, Option<i64>)>> {
    let c = open(path)?;
    let mut st = c.prepare("SELECT start_unix, end_unix FROM rest_mode ORDER BY start_unix")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

pub fn set_rest_mode(path: &str, on: bool, now: i64) -> rusqlite::Result<()> {
    let c = open(path)?;
    let open_id: Option<i64> = c
        .query_row(
            "SELECT id FROM rest_mode WHERE end_unix IS NULL ORDER BY start_unix DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match (on, open_id) {
        (true, None) => {
            c.execute("INSERT INTO rest_mode (start_unix) VALUES (?1)", params![now])?;
        }
        (false, Some(id)) => {
            c.execute("UPDATE rest_mode SET end_unix = ?1 WHERE id = ?2", params![now, id])?;
        }
        _ => {}
    }
    Ok(())
}

pub fn dismiss(path: &str, key: &str) -> rusqlite::Result<()> {
    let c = open(path)?;
    c.execute("INSERT OR IGNORE INTO dismissed (key) VALUES (?1)", params![key])?;
    Ok(())
}

pub fn dismissed(path: &str) -> rusqlite::Result<std::collections::HashSet<String>> {
    let c = open(path)?;
    let mut st = c.prepare("SELECT key FROM dismissed")?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

pub fn get_setting(path: &str, key: &str) -> Option<String> {
    let c = open(path).ok()?;
    c.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

pub fn set_setting(path: &str, key: &str, value: &str) -> rusqlite::Result<()> {
    let c = open(path)?;
    c.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Replace hourly phone step counts (`hour` = unix seconds at the hour's start).
pub fn set_phone_steps(path: &str, hours: &[(i64, f64)]) -> rusqlite::Result<()> {
    let mut c = open(path)?;
    let tx = c.transaction()?;
    if let (Some(lo), Some(hi)) = (hours.iter().map(|h| h.0).min(), hours.iter().map(|h| h.0).max()) {
        tx.execute("DELETE FROM phone_steps WHERE hour BETWEEN ?1 AND ?2", params![lo, hi])?;
    }
    {
        let mut st = tx.prepare("INSERT OR REPLACE INTO phone_steps (hour, steps) VALUES (?1, ?2)")?;
        for (h, s) in hours {
            st.execute(params![h, s])?;
        }
    }
    tx.commit()
}

pub fn phone_steps(path: &str, since_unix: i64) -> Vec<(i64, f64)> {
    let Ok(c) = open(path) else { return vec![] };
    let Ok(mut st) = c.prepare("SELECT hour, steps FROM phone_steps WHERE hour >= ?1 ORDER BY hour") else { return vec![] };
    st.query_map([since_unix], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}
