//! `ringcore` — the Rust core of the Oura Ring Android app.
//!
//! * `upstream` — open_health's `oura-core` UniFFI surface (MIT), vendored: the BLE
//!   session (auth → app stream → history drain → SQLite), pairing, factory reset,
//!   summary/hourly-HR/events JSON and exports.
//! * `ext` — extra ring operations (status/battery, live HR, latest vitals, features).
//! * `view` — the app's view model: Readiness / Sleep / Activity scores, stress,
//!   resilience and trends on top of `oura_summary::build_summary`.
//! * `journal` — tags, workouts, rest mode and settings in a separate `journal.db`.
//! * `history` / `calib` — import your Oura data export and calibrate every score
//!   to your own Oura history.
//! * `demo` / `synth` — a synthetic ring history and Oura export for exploring the
//!   app before pairing.

uniffi::setup_scaffolding!();

pub mod battery;
pub mod calib;
pub mod cloud;
pub mod demo;
pub mod detect;
pub mod breathing;
pub mod radar;
pub mod labs;
pub mod cva;
pub mod ext;
pub mod history;
pub mod staging;
pub mod synth;
pub mod journal;
mod upstream;
pub mod view;

pub use ext::*;
pub use upstream::*;

use serde_json::{json, Value};

fn now_unix_f() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn sql_err(e: rusqlite::Error) -> SyncError {
    SyncError::Failed(e.to_string())
}

/// The app's whole view model (see `view.rs`). `tz_hours` is the phone's current
/// UTC offset in hours (fractional allowed). Returns JSON, or `{ "error": … }`.
#[uniffi::export]
pub fn app_view_json(db_path: String, journal_path: String, measures_path: String, tz_hours: f64, max_days: u32) -> String {
    if !std::path::Path::new(&db_path).exists() {
        return json!({ "has_data": false, "error": null, "days": [] }).to_string();
    }
    let v = view::build_view(
        std::path::Path::new(&db_path),
        &journal_path,
        &view::ViewOptions { tz_hours, now_unix: now_unix_f(), max_days: max_days as usize },
    );
    with_health(v, &measures_path, tz_hours, now_unix_f()).to_string()
}

/// Adds Health Radar, lab results and glucose to a view. Your measurements live in
/// `measures_path` (the ring journal), so they're the same in either mode.
fn with_health(mut v: Value, measures_path: &str, tz: f64, now: f64) -> Value {
    if !v.is_object() || !v["has_data"].as_bool().unwrap_or(false) {
        return v;
    }
    let today = ((now + tz * 3600.0) / 86_400.0).floor() as i64;
    let bp = journal::measures(measures_path, "bp", now as i64 - 90 * 86_400);
    let meta = &v["breathing_meta"];
    let (est, anch) = (meta["estimated"].as_bool().unwrap_or(false), meta["anchored"].as_bool().unwrap_or(false));
    v["health_radar"] = radar::build(&v["trends"], &v["symptoms"], &bp, today, now, est, anch);
    v["blood_pressure"] = Value::Array(bp.iter().rev().take(30).map(|m| m.to_json()).collect());
    let female = v["profile"]["sex"].as_str().and_then(|x| match x.chars().next()?.to_ascii_lowercase() {
        'f' => Some(true),
        'm' => Some(false),
        _ => None,
    });
    v["labs"] = labs::labs(&journal::measures(measures_path, "lab:", 0), female);
    // meals from the days' tags, for the glucose rise after each
    let meals: Vec<(f64, String)> = v["days"]
        .as_array()
        .map(|days| {
            days.iter()
                .flat_map(|d| d["tags"].as_array().cloned().unwrap_or_default())
                .filter_map(|t| {
                    let label = t["tag"].as_str()?.to_string();
                    label.to_lowercase().contains("meal").then_some((t["unix"].as_f64()?, label))
                })
                .collect()
        })
        .unwrap_or_default();
    // cardiovascular age: Oura's own from your history where the app has no estimate
    if v["cardio_age"].is_null() {
        let pts = radar::points(&v["trends"]["vascular_age"]);
        v["cardio_age"] = match pts.last() {
            Some((d, a)) => json!({ "available": true, "source": "oura", "age": a, "day": d }),
            None => json!({ "available": false, "source": "oura" }),
        };
    }
    let glucose = journal::measures(measures_path, "glucose", now as i64 - 15 * 86_400);
    v["glucose"] = labs::glucose(&glucose, &meals, tz, now);
    with_energy(&mut v, measures_path, tz, now);
    v
}

/// The last body battery fitted to your check-ins, keyed by what it was fitted on, so
/// a refresh doesn't refit unless something changed.
static TUNED: std::sync::Mutex<Option<(String, battery::Tuning)>> = std::sync::Mutex::new(None);

/// Energy check-ins (1–5, kind `energy`): listed for the body battery screens, and once
/// there are enough of them the gauge is refitted to them (`battery::tune`).
fn with_energy(v: &mut Value, measures_path: &str, tz: f64, now: f64) {
    let rows = journal::measures(measures_path, "energy", now as i64 - 90 * 86_400);
    let checkins: Vec<(f64, f64)> = rows.iter().map(|m| (m.unix as f64, m.value)).collect();
    let mut tuning = None;
    let mut level = None;
    if let Some(days) = v["days"].as_array_mut() {
        if !checkins.is_empty() {
            let key = format!(
                "{}:{}:{}:{}:{}",
                checkins.len(),
                rows.last().map(|m| m.id).unwrap_or(0),
                days.len(),
                days.first().and_then(|d| d["ymd"].as_str()).unwrap_or(""),
                ((now + tz * 3600.0) / 3600.0).floor()
            );
            let cached = TUNED.lock().ok().and_then(|c| c.as_ref().filter(|(k, _)| *k == key).map(|(_, t)| t.clone()));
            let t = cached.unwrap_or_else(|| {
                let t = battery::tune(days, tz, now, &checkins);
                if let Ok(mut c) = TUNED.lock() {
                    *c = Some((key, t.clone()));
                }
                t
            });
            if t.used {
                level = Some(battery::attach_with(days, tz, now, &t.params));
            }
            tuning = Some(t);
        }
    }
    if let Some(l) = level {
        v["body_battery"] = l.unwrap_or(Value::Null);
    }
    let list: Vec<Value> = rows
        .iter()
        .map(|m| {
            let local = m.unix as f64 + tz * 3600.0;
            let day = (local / 86_400.0).floor() as i64;
            json!({
                "id": m.id,
                "unix": m.unix,
                "value": m.value,
                "ymd": synth::ymd(day),
                "hour": (local - day as f64 * 86_400.0) / 3600.0,
            })
        })
        .collect();
    v["energy"] = json!({
        "checkins": list,
        "tuning": tuning,
        "min_checkins": battery::TUNE_MIN_CHECKINS,
        "min_days": battery::TUNE_MIN_DAYS,
    });
}

/// Store glucose readings from Health Connect: `[[unix, mg_dl], …]`. Returns rows written.
#[uniffi::export]
pub fn journal_import_glucose(measures_path: String, readings_json: String) -> Result<u32, SyncError> {
    let v: Value = serde_json::from_str(&readings_json).map_err(|e| SyncError::Failed(e.to_string()))?;
    let rows: Vec<journal::Measure> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| Some((r[0].as_i64()?, r[1].as_f64()?)))
                .filter(|(_, g)| (20.0..=600.0).contains(g))
                .map(|(unix, value)| journal::Measure {
                    unix,
                    kind: "glucose".into(),
                    value,
                    unit: "mg/dL".into(),
                    source: "health_connect".into(),
                    ..Default::default()
                })
                .collect()
        })
        .unwrap_or_default();
    journal::add_measures(&measures_path, &rows).map(|n| n as u32).map_err(sql_err)
}

/// Save a measurement: `kind` is `bp` (value = systolic, value2 = diastolic),
/// `glucose` (mg/dL) or `lab:<key>`. Returns the row id.
#[uniffi::export]
pub fn journal_add_measure(measures_path: String, unix: i64, kind: String, value: f64, value2: Option<f64>, unit: String, note: String) -> Result<i64, SyncError> {
    journal::add_measure(
        &measures_path,
        &journal::Measure { id: 0, unix, kind, value, value2, unit, source: "manual".into(), note },
    )
    .map_err(sql_err)
}

/// Measurements whose kind starts with `kind_prefix` since `since_unix`, oldest first.
#[uniffi::export]
pub fn journal_measures_json(measures_path: String, kind_prefix: String, since_unix: i64) -> String {
    Value::Array(journal::measures(&measures_path, &kind_prefix, since_unix).iter().map(|m| m.to_json()).collect()).to_string()
}

/// One date's full day view (any date: the ring's data as of that day, else your
/// imported Oura history). `ymd` is `YYYY-MM-DD`. Returns JSON (`empty: true` if
/// there is no data for that date).
#[uniffi::export]
pub fn day_detail_json(db_path: String, journal_path: String, ymd: String, tz_hours: f64) -> String {
    view::day_detail(std::path::Path::new(&db_path), &journal_path, &ymd, tz_hours, now_unix_f()).to_string()
}

/// Write `days` of synthetic history into `db_path` (a separate demo database).
#[uniffi::export]
pub fn write_demo_data(db_path: String, days: u32, tz_hours: f64) -> Result<u32, SyncError> {
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(format!("{db_path}-wal"));
    let _ = std::fs::remove_file(format!("{db_path}-shm"));
    demo::write_demo_database(&db_path, days, now_unix_f() as i64, tz_hours)
        .map_err(|e| SyncError::Failed(e.to_string()))
}

// ── profile (profile.json next to the ring DB, as open_health stores it) ──────

#[uniffi::export]
pub fn get_profile_json(db_path: String) -> String {
    oura_summary::read_profile(std::path::Path::new(&db_path)).to_json().to_string()
}

#[uniffi::export]
pub fn set_profile_json(db_path: String, profile_json: String) -> Result<(), SyncError> {
    let v: Value = serde_json::from_str(&profile_json).map_err(|e| SyncError::Failed(e.to_string()))?;
    if let Some(dir) = std::path::Path::new(&db_path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    oura_summary::write_profile(std::path::Path::new(&db_path), &v)
        .map(|_| ())
        .map_err(|e| SyncError::Failed(e.to_string()))
}

// ── Oura history import + calibration ───────────────────────────────────────

fn profile_basics(db_path: &str) -> (f64, f64) {
    let p = oura_summary::read_profile(std::path::Path::new(db_path));
    let w = if p.weight_kg > 20.0 { p.weight_kg } else { 75.0 };
    let a = if p.age > 0.0 { p.age } else { 40.0 };
    (w, a)
}

/// Import an Oura data export (the ZIP from the Membership Hub, a folder, or a CSV)
/// into `journal_path`, then fit the per-user calibration. Returns the report JSON.
#[uniffi::export]
pub fn oura_import(journal_path: String, db_path: String, file_path: String, tz_hours: f64) -> Result<String, SyncError> {
    let (w, a) = profile_basics(&db_path);
    history::import(&journal_path, std::path::Path::new(&file_path), w, a, tz_hours, now_unix_f())
        .map(|v| v.to_string())
        .map_err(SyncError::Failed)
}

/// Store hourly step counts read from your phone (Health Connect, other apps' data):
/// `[[hour_start_unix, steps], …]`. They calibrate the ring's step estimate.
#[uniffi::export]
pub fn journal_set_phone_steps(journal_path: String, hours_json: String) -> Result<u32, SyncError> {
    let v: Value = serde_json::from_str(&hours_json).map_err(|e| SyncError::Failed(e.to_string()))?;
    let hours: Vec<(i64, f64)> = v
        .as_array()
        .map(|a| a.iter().filter_map(|h| Some((h[0].as_i64()?, h[1].as_f64()?))).filter(|h| h.1 >= 0.0).collect())
        .unwrap_or_default();
    journal::set_phone_steps(&journal_path, &hours).map_err(sql_err)?;
    Ok(hours.len() as u32)
}

/// Last import + calibration report (for the calibration screen).
#[uniffi::export]
pub fn oura_history_status(journal_path: String) -> String {
    history::status(&journal_path).to_string()
}

/// Forget the imported history, its workouts and the calibration.
#[uniffi::export]
pub fn oura_history_clear(journal_path: String) -> Result<(), SyncError> {
    history::clear(&journal_path).map_err(sql_err)
}

/// Re-fit the calibration from stored history (e.g. after a profile change).
#[uniffi::export]
pub fn oura_recalibrate(journal_path: String, db_path: String) -> String {
    let (w, a) = profile_basics(&db_path);
    history::recalibrate(&journal_path, w, a).report().to_string()
}

/// A synthetic Oura export for demo mode: `days` days ending `end_days_ago` days ago.
#[uniffi::export]
pub fn write_demo_export(zip_path: String, days: u32, end_days_ago: u32, tz_hours: f64) -> Result<(), SyncError> {
    let today = ((now_unix_f() + tz_hours * 3600.0) / 86_400.0).floor() as i64;
    synth::write_export(&zip_path, days, today - end_days_ago as i64, tz_hours, 0x5eed_0a2a)
        .map_err(|e| SyncError::Failed(e.to_string()))
}

// ── your Oura account (Oura API v2) ──────────────────────────────────────────

/// Store one page of an Oura API v2 response for `collection` (`daily_sleep`,
/// `sleep`, `heartrate`, `personal_info`, …). Returns the number of documents.
#[uniffi::export]
pub fn cloud_store(journal_path: String, collection: String, body: String, tz_hours: f64) -> Result<u32, SyncError> {
    cloud::store(&journal_path, &collection, &body, tz_hours).map(|n| n as u32).map_err(SyncError::Failed)
}

/// Before re-fetching `collection` from `from_ymd` on: forget what's stored there,
/// so records deleted in Oura disappear here too.
#[uniffi::export]
pub fn cloud_forget_window(journal_path: String, collection: String, from_ymd: String) -> Result<(), SyncError> {
    cloud::forget_window(&journal_path, &collection, &from_ymd).map_err(SyncError::Failed)
}

/// Re-derive days, nights and workouts after a fetch. Returns a status JSON.
#[uniffi::export]
pub fn cloud_rebuild(journal_path: String, tz_hours: f64) -> Result<String, SyncError> {
    cloud::rebuild(&journal_path, tz_hours, now_unix_f()).map(|v| v.to_string()).map_err(SyncError::Failed)
}

/// The app view built from your Oura account's data (same schema as `app_view_json`).
#[uniffi::export]
pub fn cloud_view_json(journal_path: String, measures_path: String, tz_hours: f64, max_days: u32) -> String {
    let now = now_unix_f();
    with_health(cloud::view_json(&journal_path, tz_hours, now, max_days as usize), &measures_path, tz_hours, now).to_string()
}

/// One date from your Oura account (same schema as `day_detail_json`).
#[uniffi::export]
pub fn cloud_day_json(journal_path: String, ymd: String, tz_hours: f64) -> String {
    cloud::day_json(&journal_path, &ymd, tz_hours, now_unix_f()).to_string()
}

/// Carry what your Oura account has taught the app into direct ring mode (history, nights,
/// workouts, calibration, staging model). Cheap when nothing changed. Returns a report JSON.
#[uniffi::export]
pub fn cloud_carry_over(ring_journal: String, ring_db: String, cloud_journal: String) -> Result<String, SyncError> {
    let (w0, a0) = profile_basics(&ring_db);
    let (age, weight) = cloud::profile(&cloud_journal);
    let w = weight.filter(|w| *w > 20.0).unwrap_or(w0);
    let a = age.filter(|a| *a > 0.0).unwrap_or(a0);
    cloud::carry_over(&ring_journal, &cloud_journal, w, a, now_unix_f()).map(|v| v.to_string()).map_err(SyncError::Failed)
}

/// Shadow mode: this app's direct-ring-mode math on your Oura account's measurements,
/// next to Oura's own scores, steps and stages.
#[uniffi::export]
pub fn cloud_compare_json(journal_path: String, tz_hours: f64, max_days: u32) -> String {
    cloud::compare_json(&journal_path, tz_hours, now_unix_f(), max_days as usize).to_string()
}

/// What's stored from your Oura account.
#[uniffi::export]
pub fn cloud_status(journal_path: String) -> String {
    cloud::status(&journal_path).to_string()
}

/// Forget everything fetched from Oura.
#[uniffi::export]
pub fn cloud_clear(journal_path: String) -> Result<(), SyncError> {
    cloud::clear(&journal_path).map_err(SyncError::Failed)
}

/// Fill `journal_path` with a synthetic Oura account (demo mode).
#[uniffi::export]
pub fn cloud_write_demo(journal_path: String, days: u32, tz_hours: f64) -> Result<String, SyncError> {
    cloud::write_demo(&journal_path, days, tz_hours, now_unix_f()).map(|v| v.to_string()).map_err(SyncError::Failed)
}

// ── journal ──────────────────────────────────────────────────────────────────

#[derive(uniffi::Record, Clone, Debug)]
pub struct HrPoint {
    pub unix: i64,
    pub bpm: f64,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct WorkoutInput {
    /// 0 = new
    pub id: i64,
    pub start_unix: i64,
    pub end_unix: i64,
    pub kind: String,
    pub intensity: String,
    pub hr: Vec<HrPoint>,
    /// Used when there is no heart rate to estimate from (manual entries).
    pub kcal_override: Option<f64>,
    pub note: String,
    /// "live" | "manual" | "detected"
    pub source: String,
}

/// Save a workout; average/max HR and calories (Keytel, from the profile) are
/// computed here. Returns the row id.
#[uniffi::export]
pub fn journal_save_workout(journal_path: String, db_path: String, w: WorkoutInput) -> Result<i64, SyncError> {
    let profile = oura_summary::read_profile(std::path::Path::new(&db_path));
    let bpms: Vec<f64> = w.hr.iter().map(|p| p.bpm).filter(|b| (30.0..=230.0).contains(b)).collect();
    let avg = (!bpms.is_empty()).then(|| bpms.iter().sum::<f64>() / bpms.len() as f64);
    let max = bpms.iter().cloned().fold(None, |m: Option<f64>, b| Some(m.map_or(b, |m| m.max(b))));
    let minutes = ((w.end_unix - w.start_unix).max(0) as f64) / 60.0;
    let kcal = w.kcal_override.or_else(|| {
        avg.map(|hr| journal::keytel_kcal_per_min(hr, profile.weight_kg, profile.age, profile.sex == 'F') * minutes)
    });
    // keep at most ~600 points for storage
    let step = (w.hr.len() / 600).max(1);
    let hr: Vec<(i64, f64)> = w.hr.iter().step_by(step).map(|p| (p.unix, p.bpm)).collect();
    journal::save_workout(
        &journal_path,
        &journal::Workout {
            id: w.id,
            start_unix: w.start_unix,
            end_unix: w.end_unix,
            kind: w.kind,
            intensity: w.intensity,
            avg_hr: avg,
            max_hr: max,
            kcal,
            hr,
            note: w.note,
            source: w.source,
        },
    )
    .map_err(sql_err)
}

#[uniffi::export]
pub fn journal_workouts_json(journal_path: String) -> String {
    match journal::workouts(&journal_path) {
        Ok(ws) => Value::Array(ws.iter().map(|w| w.to_json()).collect()).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

#[uniffi::export]
pub fn journal_add_tag(journal_path: String, unix: i64, tag: String, note: String) -> Result<i64, SyncError> {
    journal::add_tag(&journal_path, unix, &tag, &note).map_err(sql_err)
}

#[uniffi::export]
pub fn journal_tags_json(journal_path: String) -> String {
    match journal::tags(&journal_path) {
        Ok(t) => Value::Array(t).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

/// Delete a row from `tags`, `workouts`, `spot_readings` or `measures`.
#[uniffi::export]
pub fn journal_delete(journal_path: String, table: String, id: i64) -> Result<(), SyncError> {
    journal::delete_row(&journal_path, &table, id).map_err(sql_err)
}

#[uniffi::export]
pub fn journal_set_rest_mode(journal_path: String, on: bool) -> Result<(), SyncError> {
    journal::set_rest_mode(&journal_path, on, now_unix_f() as i64).map_err(sql_err)
}

/// Hide a detected activity (`key` from `detected_activities`).
#[uniffi::export]
pub fn journal_dismiss(journal_path: String, key: String) -> Result<(), SyncError> {
    journal::dismiss(&journal_path, &key).map_err(sql_err)
}

#[uniffi::export]
pub fn journal_add_spot_reading(journal_path: String, kind: String, value: f64) -> Result<(), SyncError> {
    journal::add_spot_reading(&journal_path, now_unix_f() as i64, &kind, value).map_err(sql_err)
}

#[uniffi::export]
pub fn journal_spot_readings_json(journal_path: String, limit: u32) -> String {
    match journal::spot_readings(&journal_path, limit) {
        Ok(v) => Value::Array(v).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

#[uniffi::export]
pub fn journal_get_setting(journal_path: String, key: String) -> Option<String> {
    journal::get_setting(&journal_path, &key)
}

#[uniffi::export]
pub fn journal_set_setting(journal_path: String, key: String, value: String) -> Result<(), SyncError> {
    journal::set_setting(&journal_path, &key, &value).map_err(sql_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ringcore-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn demo_data_produces_a_full_view() {
        let dir = tmpdir("view");
        let db = dir.join("oura.db").to_string_lossy().into_owned();
        let journal = dir.join("journal.db").to_string_lossy().into_owned();
        let n = write_demo_data(db.clone(), 30, -6.0).unwrap();
        assert!(n > 10_000, "demo inserted {n} events");
        let v: Value = serde_json::from_str(&app_view_json(db.clone(), journal.clone(), journal.clone(), -6.0, 60)).unwrap();
        assert_eq!(v["has_data"], true, "{v}");
        let days = v["days"].as_array().unwrap();
        assert!(days.len() >= 28, "days {}", days.len());
        // Health Radar and nighttime breathing come through on demo nights
        assert!(v["health_radar"]["headline"].is_string(), "{}", v["health_radar"]);
        // demo nights carry sparse beats and oxygen, so breathing honestly waits for data
        assert_eq!(v["health_radar"]["breathing"]["available"], false, "{}", v["health_radar"]["breathing"]);
        assert_eq!(v["health_radar"]["strain"]["available"], true);
        // a cuff reading shows up in the heart area
        let now = now_unix_f() as i64;
        for i in 0..3 {
            journal_add_measure(journal.clone(), now - i * 86_400, "bp".into(), 128.0, Some(78.0), "mmHg".into(), String::new()).unwrap();
        }
        let v: Value = serde_json::from_str(&app_view_json(db.clone(), journal.clone(), journal.clone(), -6.0, 60)).unwrap();
        assert_eq!(v["health_radar"]["heart"]["bp"]["category"], "elevated", "{}", v["health_radar"]["heart"]);
        assert_eq!(v["blood_pressure"].as_array().unwrap().len(), 3);
        // labs and glucose
        journal_add_measure(journal.clone(), now - 5 * 86_400, "lab:ldl".into(), 131.0, None, "mg/dL".into(), String::new()).unwrap();
        let readings: Vec<Value> = (0..300).map(|i| json!([now - i * 300, 95.0 + (i % 12) as f64])).collect();
        assert_eq!(journal_import_glucose(journal.clone(), Value::Array(readings.clone()).to_string()).unwrap(), 300);
        // importing again replaces rather than duplicates
        journal_import_glucose(journal.clone(), Value::Array(readings).to_string()).unwrap();
        let v: Value = serde_json::from_str(&app_view_json(db.clone(), journal.clone(), journal.clone(), -6.0, 60)).unwrap();
        assert_eq!(v["labs"]["markers"][0]["status"], "high", "{}", v["labs"]);
        assert_eq!(v["glucose"]["readings"], 300, "{}", v["glucose"]);
        assert_eq!(v["glucose"]["tir"], 100.0);
        // yesterday's wake date has all three scores
        let with_all = days
            .iter()
            .filter(|d| d["readiness"]["score"].is_number() && d["sleep"]["score"].is_number() && d["activity"]["score"].is_number())
            .count();
        assert!(with_all >= 20, "days with all scores: {with_all}");
        for d in days.iter().take(25) {
            for k in ["readiness", "sleep", "activity"] {
                if let Some(s) = d[k]["score"].as_f64() {
                    assert!((0.0..=100.0).contains(&s), "{k} {s}");
                }
            }
        }
        // the rough patch two-thirds through the demo scores worse than a normal night
        let readiness: Vec<f64> = days.iter().filter_map(|d| d["readiness"]["score"].as_f64()).collect();
        let min = readiness.iter().cloned().fold(f64::INFINITY, f64::min);
        let max = readiness.iter().cloned().fold(0.0, f64::max);
        assert!(max - min >= 8.0, "readiness spread {min}..{max}");
        assert!(v["trends"]["rhr"].as_array().unwrap().len() >= 25);
        assert!(v["stress_available"].as_bool().unwrap(), "stress should be available");
        assert!(v["resilience"]["available"].as_bool().unwrap());
        assert!(v["bedtime"]["available"].as_bool().unwrap());
        let today = &days[0];
        assert_eq!(today["is_today"], true);
        let s = &days[1]["sleep"];
        assert!(s["stages_5min"].as_array().unwrap().len() > 50);
        assert!(s["hr"].as_array().unwrap().len() > 20);
        assert!(s["contributors"].as_array().unwrap().len() == 7);
    }

    #[test]
    fn imported_history_calibrates_the_view() {
        let dir = tmpdir("calibrated");
        let db = dir.join("oura.db").to_string_lossy().into_owned();
        let journal = dir.join("journal.db").to_string_lossy().into_owned();
        let zip = dir.join("export.zip").to_string_lossy().into_owned();
        write_demo_data(db.clone(), 30, -6.0).unwrap();
        // before: built-in curves
        let before: Value = serde_json::from_str(&app_view_json(db.clone(), journal.clone(), journal.clone(), -6.0, 60)).unwrap();
        assert_eq!(before["calibration"]["active"], false);
        write_demo_export(zip.clone(), 200, 31, -6.0).unwrap();
        let rep: Value = serde_json::from_str(&oura_import(journal.clone(), db.clone(), zip, -6.0).unwrap()).unwrap();
        assert_eq!(rep["import"]["days"], 200, "{rep}");
        let v: Value = serde_json::from_str(&app_view_json(db.clone(), journal.clone(), journal.clone(), -6.0, 60)).unwrap();
        let c = &v["calibration"];
        assert_eq!(c["active"], true, "{c}");
        for k in ["sleep", "readiness", "activity", "steps"] {
            assert_eq!(c[k], true, "{k}: {c}");
        }
        assert_eq!(v["history"]["imported_days"], 200);
        let days = v["days"].as_array().unwrap();
        // baselines come from the history: no provisional readiness, even on day one
        let oldest = days.iter().rev().find(|d| d["readiness"]["score"].is_number()).unwrap();
        assert_eq!(oldest["readiness"]["provisional"], false, "{}", oldest["readiness"]);
        assert!(days.iter().any(|d| d["sleep"]["calibrated"] == true));
        // trends reach back into the imported history
        assert!(v["trends"]["readiness"].as_array().unwrap().len() >= 200);
        assert_eq!(v["fitness"]["method"], "anchored", "{}", v["fitness"]);
        assert!(v["fitness"]["vo2max"].as_f64().unwrap() > 30.0);
        // any date can be opened: a ring day as of that day, and an imported Oura day
        let ring_day = days[5]["ymd"].as_str().unwrap().to_string();
        let d: Value = serde_json::from_str(&day_detail_json(db.clone(), journal.clone(), ring_day.clone(), -6.0)).unwrap();
        assert_eq!(d["ymd"], ring_day.as_str());
        assert_eq!(d["source"], "ring", "{d}");
        assert!(d["sleep"]["score"].is_number(), "{}", d["sleep"]);
        let cal_days = v["calendar"].as_array().unwrap();
        let old = cal_days.iter().find(|c| c[3] == "o" && c[1].is_number()).unwrap()[0].as_str().unwrap().to_string();
        let d: Value = serde_json::from_str(&day_detail_json(db.clone(), journal.clone(), old.clone(), -6.0)).unwrap();
        assert_eq!(d["source"], "oura", "{d}");
        assert!(d["readiness"]["score"].is_number());
        assert!(d["sleep"]["stages_5min"].as_array().unwrap().len() > 50, "{}", d["sleep"]);
        assert!(d["sleep"]["hr"].as_array().unwrap().len() > 50);
        assert_eq!(d["readiness"]["contributors"].as_array().unwrap().len(), 9);
        let none: Value = serde_json::from_str(&day_detail_json(db.clone(), journal.clone(), "2001-01-01".into(), -6.0)).unwrap();
        assert_eq!(none["empty"], true);
        let st: Value = serde_json::from_str(&oura_history_status(journal.clone())).unwrap();
        assert_eq!(st["calibration"]["available"], true);
        oura_history_clear(journal.clone()).unwrap();
        let st: Value = serde_json::from_str(&oura_history_status(journal)).unwrap();
        assert_eq!(st["calibration"]["available"], false);
    }

    #[test]
    fn journal_round_trips_and_joins_onto_days() {
        let dir = tmpdir("journal");
        let db = dir.join("oura.db").to_string_lossy().into_owned();
        let journal = dir.join("journal.db").to_string_lossy().into_owned();
        write_demo_data(db.clone(), 10, 0.0).unwrap();
        set_profile_json(db.clone(), r#"{"sex":"M","age":35,"height_m":1.8,"weight_kg":80,"ring_size":10}"#.into()).unwrap();
        let now = now_unix_f() as i64;
        let id = journal_save_workout(
            journal.clone(),
            db.clone(),
            WorkoutInput {
                id: 0,
                start_unix: now - 3600,
                end_unix: now - 600,
                kind: "running".into(),
                intensity: "hard".into(),
                hr: (0..300).map(|i| HrPoint { unix: now - 3600 + i * 10, bpm: 140.0 + (i % 10) as f64 }).collect(),
                kcal_override: None,
                note: String::new(),
                source: "live".into(),
            },
        )
        .unwrap();
        assert!(id > 0);
        let ws: Value = serde_json::from_str(&journal_workouts_json(journal.clone())).unwrap();
        let kcal = ws[0]["kcal"].as_f64().unwrap();
        assert!((300.0..900.0).contains(&kcal), "kcal {kcal}");
        journal_add_tag(journal.clone(), now - 100, "caffeine".into(), "late coffee".into()).unwrap();
        journal_set_rest_mode(journal.clone(), true).unwrap();
        let v: Value = serde_json::from_str(&app_view_json(db.clone(), journal.clone(), journal.clone(), 0.0, 30)).unwrap();
        assert_eq!(v["rest_mode"]["active"], true);
        let today = &v["days"][0];
        assert!(today["tags"].as_array().unwrap().len() == 1 || v["days"][1]["tags"].as_array().unwrap().len() == 1);
        journal_set_rest_mode(journal.clone(), false).unwrap();
        journal_delete(journal.clone(), "workouts".into(), id).unwrap();
        let ws: Value = serde_json::from_str(&journal_workouts_json(journal)).unwrap();
        assert_eq!(ws.as_array().unwrap().len(), 0);
        let p: Value = serde_json::from_str(&get_profile_json(db)).unwrap();
        assert_eq!(p["weight_kg"], 80.0);
    }

    #[test]
    fn missing_database_is_not_an_error() {
        let v: Value = serde_json::from_str(&app_view_json("/nonexistent/x.db".into(), "/tmp/j.db".into(), "/tmp/j.db".into(), 0.0, 10)).unwrap();
        assert_eq!(v["has_data"], false);
    }
}
