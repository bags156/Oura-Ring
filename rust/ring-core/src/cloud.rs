//! "Use with the Oura app" mode: the official Oura app keeps the ring, and this app
//! reads your numbers from the Oura API v2 and shows them in its own UI.
//!
//! The phone does the HTTP (OAuth, paging); this module only stores what came back
//! and turns it into the same view JSON the ring mode produces, so every screen works
//! unchanged. Every number shown here is Oura's own: their scores, their contributors,
//! their hypnogram, resilience, stress and VO₂ max.
//!
//! Storage (in the mode's own `journal.db`):
//! * `oura_api(collection, id, day, json)` — raw documents, upserted by id, so a
//!   re-fetch of the last week replaces what Oura has since revised;
//! * `oura_api_hr(unix, bpm, source)` — the 5-minute heart-rate stream (recent weeks).
//!
//! After a fetch, [`rebuild`] re-derives `oura_history` / `oura_nights` / Oura
//! workouts from the stored documents with the export importer
//! ([`history::parse_groups`]), which already understands API-v2-shaped rows.

use std::collections::BTreeMap;

use rusqlite::params;
use serde_json::{json, Value};

use crate::calib::{self, Day};
use crate::history::{self, Row};
use crate::journal;
use crate::view;

/// Collections the importer turns into days, nights and workouts.
const DAY_COLLECTIONS: &[&str] = &[
    "daily_sleep",
    "daily_readiness",
    "daily_activity",
    "sleep",
    "daily_stress",
    "daily_resilience",
    "daily_spo2",
    "vo2_max",
    "daily_cardiovascular_age",
    "workout",
];

/// Heart-rate samples older than this are dropped (the stream is 288 rows a day).
const HR_KEEP_DAYS: i64 = 60;

fn canonical(collection: &str) -> String {
    collection.trim().trim_matches('/').to_ascii_lowercase()
}

/// Unix seconds of an ISO-8601 timestamp (`…+02:00`, `…Z`, or naive = `tz`).
fn unix_of(s: &str, tz: f64) -> Option<f64> {
    let (naive, off) = history::parse_ts(s)?;
    Some(naive - off.unwrap_or(tz * 3600.0))
}

fn day_number(ymd: &str) -> Option<i64> {
    let p: Vec<i64> = ymd.get(..10)?.split('-').filter_map(|x| x.parse().ok()).collect();
    if p.len() != 3 {
        return None;
    }
    Some(days_from_civil(p[0], p[1], p[2]))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn ymd_of(day: i64) -> String {
    let z = day + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

fn local_day(unix: f64, tz: f64) -> i64 {
    ((unix + tz * 3600.0) / 86_400.0).floor() as i64
}

fn hm(unix: f64, tz: f64) -> String {
    let sod = ((unix + tz * 3600.0) as i64).rem_euclid(86_400);
    format!("{:02}:{:02}", sod / 3600, (sod % 3600) / 60)
}

/// Store one response page (`{"data": [...], "next_token": …}`, or a single document
/// such as `personal_info`). Returns how many documents were stored.
pub fn store(journal_path: &str, collection: &str, body: &str, tz: f64) -> Result<usize, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("Oura sent something that isn't JSON: {e}"))?;
    let docs: Vec<Value> = match v.get("data") {
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return Err("Unexpected response shape".into()),
        None if v.is_object() => vec![v.clone()],
        None => return Err("Unexpected response shape".into()),
    };
    let col = canonical(collection);
    let mut c = journal::open(journal_path).map_err(|e| e.to_string())?;
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    if col == "heartrate" {
        {
            let mut st = tx
                .prepare("INSERT OR REPLACE INTO oura_api_hr (unix, bpm, source) VALUES (?1, ?2, ?3)")
                .map_err(|e| e.to_string())?;
            for d in &docs {
                let (Some(t), Some(bpm)) = (d["timestamp"].as_str().and_then(|s| unix_of(s, tz)), d["bpm"].as_f64())
                else {
                    continue;
                };
                if (25.0..=230.0).contains(&bpm) {
                    st.execute(params![t as i64, bpm, d["source"].as_str()])
                        .map_err(|e| e.to_string())?;
                    n += 1;
                }
            }
        }
        let cutoff = docs
            .iter()
            .filter_map(|d| d["timestamp"].as_str().and_then(|s| unix_of(s, tz)))
            .fold(f64::MIN, f64::max)
            - (HR_KEEP_DAYS * 86_400) as f64;
        if cutoff > 0.0 {
            tx.execute("DELETE FROM oura_api_hr WHERE unix < ?1", [cutoff as i64])
                .map_err(|e| e.to_string())?;
        }
    } else {
        let mut st = tx
            .prepare("INSERT OR REPLACE INTO oura_api (collection, id, day, json) VALUES (?1, ?2, ?3, ?4)")
            .map_err(|e| e.to_string())?;
        for d in &docs {
            let Some(obj) = d.as_object() else { continue };
            let id = ["id", "timestamp", "day", "start_datetime"]
                .iter()
                .find_map(|k| obj.get(*k).and_then(|x| x.as_str()))
                .map(str::to_string)
                .unwrap_or_else(|| "_".into());
            let day = ["day", "start_day", "timestamp", "start_datetime"]
                .iter()
                .find_map(|k| obj.get(*k).and_then(|x| x.as_str()).and_then(day_number));
            st.execute(params![col, id, day, d.to_string()])
                .map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n)
}

/// Drop documents of `collection` from `from_ymd` on that a fresh fetch no longer
/// returned (deleted in Oura). Call before storing a re-fetched window.
pub fn forget_window(journal_path: &str, collection: &str, from_ymd: &str) -> Result<(), String> {
    let Some(from) = day_number(from_ymd) else {
        return Ok(());
    };
    let c = journal::open(journal_path).map_err(|e| e.to_string())?;
    c.execute(
        "DELETE FROM oura_api WHERE collection = ?1 AND day >= ?2",
        params![canonical(collection), from],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn docs(journal_path: &str, collection: &str) -> Vec<Value> {
    let Ok(c) = journal::open(journal_path) else {
        return vec![];
    };
    let Ok(mut st) = c.prepare("SELECT json FROM oura_api WHERE collection = ?1 ORDER BY day, id") else {
        return vec![];
    };
    st.query_map([canonical(collection)], |r| r.get::<_, String>(0))
        .map(|rows| rows.flatten().filter_map(|s| serde_json::from_str(&s).ok()).collect())
        .unwrap_or_default()
}

fn latest_doc(journal_path: &str, collection: &str) -> Option<Value> {
    let c = journal::open(journal_path).ok()?;
    let s: String = c
        .query_row(
            "SELECT json FROM oura_api WHERE collection = ?1 ORDER BY day DESC, id DESC LIMIT 1",
            [canonical(collection)],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&s).ok()
}

/// An API document as an importer row: normalised keys, nested values as JSON text.
fn row_of(doc: &Value) -> Row {
    let mut r = Row::new();
    if let Some(o) = doc.as_object() {
        for (k, v) in o {
            let text = match v {
                Value::Null => continue,
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                other => other.to_string(),
            };
            r.insert(history::norm(k), text);
        }
    }
    r
}

/// Re-derive days, nights and Oura's workouts from the stored documents.
pub fn rebuild(journal_path: &str, tz: f64, now_unix: f64) -> Result<Value, String> {
    let groups: Vec<(String, Vec<Row>)> = DAY_COLLECTIONS
        .iter()
        .map(|c| {
            (
                c.to_string(),
                docs(journal_path, c).iter().map(row_of).collect::<Vec<_>>(),
            )
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    if groups.is_empty() {
        history::save_history(journal_path, &[]).map_err(|e| e.to_string())?;
        history::save_nights(journal_path, &[]).map_err(|e| e.to_string())?;
        return Ok(json!({ "days": 0 }));
    }
    let parsed = history::parse_groups(groups, tz)?;
    history::save_history(journal_path, &parsed.days).map_err(|e| e.to_string())?;
    history::save_nights(journal_path, &parsed.nights).map_err(|e| e.to_string())?;
    let existing = journal::workouts(journal_path).unwrap_or_default();
    let mut added = 0;
    for w in &parsed.workouts {
        if !existing.iter().any(|e| (e.start_unix - w.start_unix).abs() < 120)
            && journal::save_workout(journal_path, w).is_ok()
        {
            added += 1;
        }
    }
    let status = json!({
        "synced_unix": now_unix,
        "days": parsed.days.len(),
        "first_ymd": parsed.days.first().map(|d| ymd_of(d.day)),
        "last_ymd": parsed.days.last().map(|d| ymd_of(d.day)),
        "nights": parsed.nights.len(),
        "workouts_added": added,
    });
    let _ = journal::set_setting(journal_path, "oura_cloud", &status.to_string());
    Ok(status)
}

/// What's stored: counts per collection, the date range, the last sync.
pub fn status(journal_path: &str) -> Value {
    let mut counts = serde_json::Map::new();
    if let Ok(c) = journal::open(journal_path) {
        if let Ok(mut st) = c.prepare("SELECT collection, COUNT(*) FROM oura_api GROUP BY collection") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                for (k, n) in rows.flatten() {
                    counts.insert(k, json!(n));
                }
            }
        }
        if let Ok(n) = c.query_row("SELECT COUNT(*) FROM oura_api_hr", [], |r| r.get::<_, i64>(0)) {
            counts.insert("heartrate".into(), json!(n));
        }
    }
    let last = journal::get_setting(journal_path, "oura_cloud")
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);
    json!({ "collections": counts, "last": last })
}

/// Forget everything fetched from Oura (tags and workouts logged here are kept).
pub fn clear(journal_path: &str) -> Result<(), String> {
    let c = journal::open(journal_path).map_err(|e| e.to_string())?;
    for sql in [
        "DELETE FROM oura_api",
        "DELETE FROM oura_api_hr",
        "DELETE FROM oura_history",
        "DELETE FROM oura_nights",
        "DELETE FROM workouts WHERE source = 'oura'",
        "DELETE FROM settings WHERE key = 'oura_cloud'",
    ] {
        c.execute(sql, []).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn hr_since(journal_path: &str, since: f64) -> Vec<(f64, f64)> {
    let Ok(c) = journal::open(journal_path) else {
        return vec![];
    };
    let Ok(mut st) = c.prepare("SELECT unix, bpm FROM oura_api_hr WHERE unix >= ?1 ORDER BY unix") else {
        return vec![];
    };
    st.query_map([since as i64], |r| {
        Ok((r.get::<_, i64>(0)? as f64, r.get::<_, f64>(1)?))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

/// Hourly low / median / high for one local day, in the ring view's shape.
pub(crate) fn heart_hours(hr: &[(f64, f64)], day: i64, tz: f64) -> Vec<Value> {
    let mut by_hour: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for &(t, bpm) in hr {
        if local_day(t, tz) == day {
            let h = (((t + tz * 3600.0) as i64).rem_euclid(86_400)) / 3600;
            by_hour.entry(h).or_default().push(bpm);
        }
    }
    by_hour
        .into_iter()
        .map(|(h, mut v)| {
            v.sort_by(f64::total_cmp);
            json!({
                "hour": h,
                "low": v[0].round(),
                "high": v[v.len() - 1].round(),
                "median": v[v.len() / 2].round(),
                "count": v.len(),
            })
        })
        .collect()
}

/// Everything the day screens need, for one date.
pub fn day_json(journal_path: &str, ymd: &str, tz: f64, now_unix: f64) -> Value {
    let Some(day) = day_number(ymd) else {
        return json!({ "ymd": ymd, "empty": true });
    };
    let history = history::load_history(journal_path);
    let ctx = view::DayCtx::load(
        journal_path,
        hr_since(journal_path, ((day - 1) * 86_400) as f64 - 86_400.0),
    );
    let Some(i) = history.iter().position(|d| d.day == day) else {
        return json!({ "ymd": ymd, "empty": true });
    };
    let prev = i.checked_sub(1).map(|p| &history[p]).filter(|p| p.day == day - 1);
    let mut v = view::imported_day_ctx(&history[i], prev, history::load_night(journal_path, day), &ctx, tz, ymd);
    let today = local_day(now_unix, tz);
    v["is_today"] = json!(day == today);
    if let Some(a) = v.get_mut("activity").filter(|a| a.is_object()) {
        a["partial"] = json!(day == today);
    }
    v
}

/// Daytime stress by quarter-hour from the 5-minute heart rate, since Oura's API only
/// gives each day's totals. Quarters while awake and still (MET ≤ 1.8) are compared with
/// your own awake heart rate over the previous 14 days (robust z, ≥ 5 days). Each day the
/// highest quarters are then labelled stressed and the lowest restored, as many as Oura's
/// own stressed and restored minutes that day; without Oura's totals, z ≥ 1.5 and ≤ −1.
fn stress_timelines(
    hr: &[(f64, f64)],
    history: &[Day],
    sleep: &[(f64, f64)],
    tz: f64,
) -> BTreeMap<i64, Vec<Option<&'static str>>> {
    let off = tz * 3600.0;
    let by_day: BTreeMap<i64, &Day> = history.iter().map(|d| (d.day, d)).collect();
    let asleep = |t: f64| sleep.iter().any(|(a, b)| t >= a - 600.0 && t <= b + 600.0);
    let mut quarters: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for &(t, bpm) in hr {
        if !asleep(t) {
            quarters.entry(((t + off) / 900.0).floor() as i64).or_default().push(bpm);
        }
    }
    // (day, slot, median bpm) for still quarters with at least two readings
    let mut still: BTreeMap<i64, Vec<(usize, f64)>> = BTreeMap::new();
    for (q, v) in quarters {
        let (day, slot) = (q.div_euclid(96), q.rem_euclid(96) as usize);
        let moving = by_day
            .get(&day)
            .and_then(|d| d.met_15.get(slot).copied().flatten())
            .is_some_and(|m| m > 1.8);
        if v.len() >= 2 && !moving {
            if let Some(m) = median(v) {
                still.entry(day).or_default().push((slot, m));
            }
        }
    }
    let mut out = BTreeMap::new();
    for (&day, qs) in &still {
        let base: Vec<f64> = still.range(day - 14..day).flat_map(|(_, v)| v.iter().map(|x| x.1)).collect();
        if still.range(day - 14..day).count() < 5 || base.len() < 40 {
            continue;
        }
        let Some(m) = median(base.clone()) else { continue };
        let mad = (median(base.iter().map(|x| (x - m).abs()).collect()).unwrap_or(1.0) * 1.4826).max(1.0);
        let mut z: Vec<(usize, f64)> = qs.iter().map(|(s, h)| (*s, (h - m) / mad)).collect();
        z.sort_by(|a, b| b.1.total_cmp(&a.1));
        let d = by_day.get(&day);
        let n_s = d.and_then(|d| d.stressed_min).map(|x| (x / 15.0).round() as usize);
        let n_r = d.and_then(|d| d.restored_min).map(|x| (x / 15.0).round() as usize);
        let mut tl: Vec<Option<&'static str>> = vec![None; 96];
        let n = z.len();
        for (rank, (slot, zz)) in z.iter().enumerate() {
            let stressed = match n_s {
                Some(k) => rank < k && *zz > 0.0,
                None => *zz >= 1.5,
            };
            let restored = match n_r {
                Some(k) => rank >= n.saturating_sub(k) && *zz < 0.0,
                None => *zz <= -1.0,
            };
            tl[*slot] = Some(if stressed {
                "stressed"
            } else if restored {
                "restored"
            } else if *zz > 0.0 {
                "engaged"
            } else {
                "relaxed"
            });
        }
        out.insert(day, tl);
    }
    out
}

fn f(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

// ── carry over: what your Oura account teaches direct ring mode ──────────────

/// Carry what your Oura account has taught the app into direct ring mode, so it starts (and
/// keeps getting) tuned to you without an export: the account's days and nights are merged
/// into the ring journal's Oura history (the account wins over an older export for the same
/// day, since Oura revises recent scores), Oura's workouts are added, and the calibration and
/// the personal sleep-staging model are refit on everything.
///
/// Runs after each sync, but only refits when something changed: a new day or night, or a
/// revised recent score. The staging model retrains only when the nights changed.
pub fn carry_over(ring_journal: &str, cloud_journal: &str, weight_kg: f64, age: f64, now_unix: f64) -> Result<Value, String> {
    let account = history::load_history(cloud_journal);
    let Some(last) = account.last() else {
        return Ok(json!({ "carried": false, "reason": "nothing downloaded yet" }));
    };
    let account_nights = history::load_nights_by_day(cloud_journal);
    // What changed: counts, the newest day, and the last 10 days' scores (Oura revises those).
    let recent: f64 = account
        .iter()
        .rev()
        .take(10)
        .flat_map(|d| ["readiness", "sleep", "activity"].map(|k| d.oura.get(k).copied().unwrap_or(0.0)))
        .sum();
    let days_sig = format!("{}:{}:{}", account.len(), last.day, recent);
    let nights_sig = format!("{}:{}", account_nights.len(), account_nights.last().map_or(0, |n| n.0));
    let previous: Value = journal::get_setting(ring_journal, "account_carry")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let days_changed = previous["days_sig"].as_str() != Some(days_sig.as_str());
    let nights_changed = previous["nights_sig"].as_str() != Some(nights_sig.as_str());
    if !days_changed && !nights_changed {
        return Ok(json!({ "carried": false, "reason": "up to date" }));
    }

    // days: an earlier export's history, then your account's on top
    let mut days: BTreeMap<i64, Day> = history::load_history(ring_journal).into_iter().map(|d| (d.day, d)).collect();
    for d in &account {
        days.insert(d.day, d.clone());
    }
    let days: Vec<Day> = days.into_values().collect();
    history::save_history(ring_journal, &days).map_err(|e| e.to_string())?;

    // nights (signals + Oura's stages), the same way
    let mut nights: BTreeMap<i64, (crate::staging::NightSignals, Vec<u8>)> = history::load_nights_by_day(ring_journal)
        .into_iter()
        .map(|(d, s, l)| (d, (s, l)))
        .collect();
    for (d, s, l) in account_nights {
        nights.insert(d, (s, l));
    }
    let nights: Vec<(i64, crate::staging::NightSignals, Vec<u8>)> = nights.into_iter().map(|(d, (s, l))| (d, s, l)).collect();
    history::save_nights(ring_journal, &nights).map_err(|e| e.to_string())?;

    // Oura's workouts
    let existing = journal::workouts(ring_journal).unwrap_or_default();
    let mut added = 0;
    for w in journal::workouts(cloud_journal).unwrap_or_default() {
        if !existing.iter().any(|e| (e.start_unix - w.start_unix).abs() < 120) {
            let copy = journal::Workout { id: 0, ..w };
            if journal::save_workout(ring_journal, &copy).is_ok() {
                added += 1;
            }
        }
    }

    let cal = history::recalibrate(ring_journal, weight_kg, age);
    let staging = if nights_changed { history::retrain_staging(ring_journal) } else { None };
    let count = |f: fn(&Day) -> bool| days.iter().filter(|d| f(d)).count();
    let summary = json!({
        "source": "account",
        "imported_unix": now_unix,
        "days": days.len(),
        "first_day": days.first().map(|d| d.day),
        "last_day": days.last().map(|d| d.day),
        "sleep_scores": count(|d| d.oura.contains_key("sleep")),
        "readiness_scores": count(|d| d.oura.contains_key("readiness")),
        "activity_scores": count(|d| d.oura.contains_key("activity")),
        "nights": count(|d| d.total_sleep_min.is_some()),
        "workouts_added": added,
        "hypnograms": nights.len(),
    });
    let _ = journal::set_setting(ring_journal, "oura_import", &summary.to_string());
    let _ = journal::set_setting(
        ring_journal,
        "account_carry",
        &json!({ "days_sig": days_sig, "nights_sig": nights_sig, "unix": now_unix }).to_string(),
    );
    Ok(json!({
        "carried": true,
        "import": summary,
        "calibration": cal.report(),
        "staging": if nights_changed { history::staging_report_of(staging.as_ref()) } else { Value::Null },
    }))
}

/// Age and weight from your Oura profile, for the calibration.
pub fn profile(cloud_journal: &str) -> (Option<f64>, Option<f64>) {
    let p = latest_doc(cloud_journal, "personal_info").unwrap_or(Value::Null);
    (f(&p["age"]), f(&p["weight"]))
}

// ── shadow mode: this app's own math on your Oura measurements ───────────────

const COMPARED: [&str; 3] = ["readiness", "sleep", "activity"];

/// A score the way direct ring mode works it out without an Oura import: Oura's published
/// contributor curves and weights, from the night's and day's raw metrics.
fn builtin_score(score: &str, f: &calib::Feats) -> Option<f64> {
    let (mut num, mut den) = (0.0, 0.0);
    for s in calib::specs_for(score) {
        if let Some(v) = calib::default_sub(score, s.key, f) {
            num += s.weight * v;
            den += s.weight;
        }
    }
    (den > 0.0).then(|| num / den)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Shadow mode: what this app would calculate if it talked to the ring itself (direct ring
/// mode), run on the measurements in your Oura account and set next to Oura's own results.
///
/// Per day: readiness, sleep and activity from the built-in formulas, and steps from the
/// built-in cadence curve on Oura's minute-by-minute METs. Summaries: how far apart they
/// usually are, which contributors differ most, how close they get once tuned to your history
/// (held out, as the calibration screen reports it), and the personal sleep-staging model's
/// agreement with Oura's stages once there are enough nights to train and test it.
pub fn compare_json(journal_path: &str, tz: f64, now_unix: f64, max_days: usize) -> Value {
    let today = local_day(now_unix, tz);
    let history = history::load_history(journal_path);
    let personal = latest_doc(journal_path, "personal_info").unwrap_or(Value::Null);
    let age = f(&personal["age"]).unwrap_or(40.0);
    let weight_kg = f(&personal["weight"]).unwrap_or(75.0);
    let need_h = history::sleep_need_h(age);
    let feats = calib::engineer(&history, need_h);

    let mut gaps: BTreeMap<&str, Vec<f64>> = BTreeMap::new(); // app − Oura, rounded scores
    let mut sub_gaps: BTreeMap<String, (&str, &str, Vec<f64>)> = BTreeMap::new();
    let mut step_errs: Vec<f64> = Vec::new();
    let mut days = Vec::new();
    for (d, fe) in history.iter().zip(feats.iter()).rev() {
        if !d.imported || d.day > today {
            continue;
        }
        let mut row = json!({ "day": ymd_of(d.day), "today": d.day == today });
        let mut any = false;
        for score in COMPARED {
            let app = builtin_score(score, fe).map(f64::round);
            let oura = d.oura.get(score).copied();
            if app.is_some() || oura.is_some() {
                any = true;
            }
            row[score] = json!({ "app": app, "oura": oura });
            // today's activity is still filling in on both sides
            if let (Some(a), Some(o)) = (app, oura) {
                if !(score == "activity" && d.day == today) {
                    gaps.entry(score).or_default().push(a - o);
                }
            }
            for s in calib::specs_for(score) {
                let full = format!("{score}.{}", s.key);
                if let (Some(a), Some(o)) = (calib::default_sub(score, s.key, fe), d.oura.get(&full).copied()) {
                    sub_gaps.entry(full).or_insert((score, s.label, Vec::new())).2.push((a - o).abs());
                }
            }
        }
        if let (Some(basis), Some(oura)) = (d.met_basis.as_ref(), d.steps) {
            let app = calib::steps_from_basis(basis, &calib::DEFAULT_CADENCE).round();
            row["steps"] = json!({ "app": app, "oura": oura.round() });
            any = true;
            if d.day != today && oura >= 500.0 {
                step_errs.push((app - oura) / oura);
            }
        }
        if any && days.len() < max_days {
            days.push(row);
        }
    }

    // after tuning to your history (cross-validated, so it isn't grading its own homework)
    let cal = calib::fit(&history, weight_kg, need_h);
    let scores: Vec<Value> = COMPARED
        .iter()
        .map(|score| {
            let g = gaps.get(score).cloned().unwrap_or_default();
            let n = g.len();
            let abs: Vec<f64> = g.iter().map(|x| x.abs()).collect();
            let tuned = cal.end_to_end.get(*score);
            json!({
                "score": score,
                "n": n,
                "mean_gap": calib::mean(&abs).map(round1),
                "bias": calib::mean(&g).map(round1),
                "within5": (n > 0).then(|| round1(abs.iter().filter(|x| **x <= 5.0).count() as f64 / n as f64 * 100.0)),
                "largest": abs.iter().copied().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x)))),
                "tuned_mean_gap": tuned.map(|e| round1(e.mae)),
                "tuned_within5": tuned.map(|e| round1(e.within5 * 100.0)),
                // the built-in formulas on the same days the tuned figure covers
                "tuned_builtin_gap": tuned.map(|e| round1(e.default_mae)),
                "tuned_days": tuned.map(|e| e.n),
            })
        })
        .collect();
    let mut contributors: Vec<(String, &str, &str, f64, usize)> = sub_gaps
        .into_iter()
        .filter(|(_, (_, _, v))| v.len() >= 3)
        .filter_map(|(k, (score, label, v))| Some((k, score, label, calib::mean(&v)?, v.len())))
        .collect();
    contributors.sort_by(|a, b| b.3.total_cmp(&a.3));
    let contributors: Vec<Value> = contributors
        .iter()
        .take(6)
        .map(|(_, score, label, gap, n)| json!({ "score": score, "label": label, "mean_gap": round1(*gap), "n": n }))
        .collect();
    let steps = {
        let mut abs: Vec<f64> = step_errs.iter().map(|x| x.abs() * 100.0).collect();
        abs.sort_by(f64::total_cmp);
        json!({
            "n": abs.len(),
            "median_gap_pct": (!abs.is_empty()).then(|| round1(abs[abs.len() / 2])),
            "bias_pct": calib::mean(&step_errs).map(|b| round1(b * 100.0)),
            "tuned_median_gap_pct": cal.steps.as_ref().map(|s| round1(s.mape)),
        })
    };
    const STAGING_NIGHTS: usize = 20;
    let nights = history::load_nights(journal_path);
    let stages = if nights.len() >= STAGING_NIGHTS {
        match crate::staging::train(&nights) {
            Some(m) => json!({
                "available": true, "nights": nights.len(),
                "nights_test": m.metrics.nights_test,
                "agreement": round1(m.metrics.accuracy * 100.0),
                "baseline": round1(m.metrics.baseline_accuracy * 100.0),
                "deep_gap_min": round1(m.metrics.deep_mae), "rem_gap_min": round1(m.metrics.rem_mae),
                "light_gap_min": round1(m.metrics.light_mae), "awake_gap_min": round1(m.metrics.awake_mae),
            }),
            None => json!({ "available": false, "nights": nights.len(), "needed": STAGING_NIGHTS }),
        }
    } else {
        json!({ "available": false, "nights": nights.len(), "needed": STAGING_NIGHTS })
    };
    json!({
        "available": !days.is_empty(),
        "days_compared": gaps.values().map(Vec::len).max().unwrap_or(0),
        "tuning_needs": calib::LINE_MIN_DAYS,
        "scores": scores,
        "contributors": contributors,
        "steps": steps,
        "stages": stages,
        "days": days,
    })
}

/// The whole app view from your Oura account, in the ring view's schema.
pub fn view_json(journal_path: &str, tz: f64, now_unix: f64, max_days: usize) -> Value {
    let today = local_day(now_unix, tz);
    let history = history::load_history(journal_path);
    let personal = latest_doc(journal_path, "personal_info").unwrap_or(Value::Null);
    let age = f(&personal["age"]).unwrap_or(40.0);
    let female = personal["biological_sex"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("female"));
    let need_h = history::sleep_need_h(age);
    let since = ((today - 45) * 86_400) as f64 - tz * 3600.0;
    let hr = hr_since(journal_path, since);
    let ctx = view::DayCtx::load(journal_path, hr.clone());
    let nights: BTreeMap<i64, (crate::staging::NightSignals, Vec<u8>)> = {
        let from = today - max_days as i64 - 1;
        history
            .iter()
            .filter(|d| d.day >= from)
            .filter_map(|d| history::load_night(journal_path, d.day).map(|n| (d.day, n)))
            .collect()
    };

    // days, newest first
    let pos: BTreeMap<i64, usize> = history.iter().enumerate().map(|(i, d)| (d.day, i)).collect();
    let mut days_json = Vec::new();
    for d in history.iter().rev().filter(|d| d.day <= today).take(max_days.max(1)) {
        let prev = pos.get(&(d.day - 1)).map(|&i| &history[i]);
        let mut v = view::imported_day_ctx(d, prev, nights.get(&d.day).cloned(), &ctx, tz, &ymd_of(d.day));
        v["is_today"] = json!(d.day == today);
        if let Some(a) = v.get_mut("activity").filter(|a| a.is_object()) {
            a["partial"] = json!(d.day == today);
        }
        days_json.push(v);
    }

    // daytime stress by quarter-hour (Oura's API only has the day's totals), then the
    // body battery over all of it
    let windows: Vec<(f64, f64)> = nights.values().map(|(n, _)| (n.start - tz * 3600.0, n.end - tz * 3600.0)).collect();
    let timelines = stress_timelines(&hr, &history, &windows, tz);
    for v in days_json.iter_mut() {
        let Some(day) = v["ymd"].as_str().and_then(day_number) else { continue };
        if let (Some(tl), true) = (timelines.get(&day), v["stress"].is_object()) {
            v["stress"]["timeline"] = json!(tl);
            v["stress"]["timeline_source"] = json!("heart_rate");
        }
    }
    let battery_now = crate::battery::attach(&mut days_json, tz, now_unix);

    // trends (oldest → newest), last year
    let mut trends: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for d in history.iter().filter(|d| d.day > today - 365) {
        let ymd = ymd_of(d.day);
        let o = |k: &str| d.oura.get(k).copied();
        for (k, v) in [
            ("readiness", o("readiness")),
            ("activity", o("activity")),
            ("sleep", o("sleep")),
            ("rhr", d.lowest_hr),
            ("hrv", d.avg_hrv),
            ("temp_dev", d.temp_dev),
            ("spo2", o("spo2")),
            ("bdi", o("bdi")),
            ("vascular_age", o("vascular_age")),
            ("breath", d.breath),
            ("total_sleep_min", d.total_sleep_min),
            ("deep_min", d.deep_min),
            ("rem_min", d.rem_min),
            ("efficiency", d.efficiency),
            ("bedtime_h", d.bed_start_h),
            ("steps", d.steps),
            ("active_kcal", d.active_kcal),
            ("inactive_min", d.inactive_min),
            ("stressed_min", d.stressed_min),
            ("restored_min", d.restored_min),
        ] {
            if let Some(v) = v.filter(|x| x.is_finite()) {
                trends
                    .entry(k)
                    .or_default()
                    .push(json!([ymd, (v * 10.0).round() / 10.0]));
            }
        }
    }

    let calendar: Vec<Value> = history
        .iter()
        .map(|d| json!([ymd_of(d.day), d.oura.get("readiness"), d.oura.get("sleep"), "o"]))
        .collect();

    // sleep debt: Oura's 14-day method against an age-based need
    let sleep_debt = {
        use oura_analysis::ported::sleep_debt::{sleep_debt, SleepDebtConfig};
        let asleep: BTreeMap<i64, i32> = history
            .iter()
            .filter_map(|d| d.total_sleep_min.map(|m| (d.day, (m * 60.0) as i32)))
            .collect();
        match asleep.keys().next_back().copied() {
            Some(anchor) if anchor >= today - 2 => {
                let need_s = (need_h * 3600.0) as i32;
                let window = |day: i64| -> Vec<i32> {
                    (day - 13..=day)
                        .rev()
                        .map(|d| asleep.get(&d).copied().unwrap_or(0))
                        .collect()
                };
                let mut days = vec![];
                for day in anchor - 13..=anchor {
                    let actual = window(day);
                    let debt = sleep_debt(&actual, &[need_s; 14], &SleepDebtConfig::default());
                    let total = asleep.get(&day).copied();
                    days.push(json!({
                        "date": ymd_of(day),
                        "total_sleep_min": total.map(|s| (s as f64 / 60.0).round()),
                        "sleep_need_min": (need_h * 60.0).round(),
                        "shortfall_min": total.map(|s| ((need_s - s) as f64 / 60.0).round()),
                        "cumulative_debt_min": debt.valid.then(|| (debt.debt_s as f64 / 60.0).round()),
                    }));
                }
                let actual = window(anchor);
                let debt = sleep_debt(&actual, &[need_s; 14], &SleepDebtConfig::default());
                let debt_min = if debt.valid {
                    (debt.debt_s as f64 / 60.0).round()
                } else {
                    0.0
                };
                json!({
                    "debt_min": debt_min,
                    "valid": debt.valid,
                    "need_h": need_h,
                    "need_source": "age",
                    "valid_days": actual.iter().filter(|&&s| s > 0).count(),
                    "window_days": 14,
                    "state": match debt_min { d if d >= 540.0 => "high", d if d >= 360.0 => "moderate", d if d >= 180.0 => "low", _ => "none" },
                    "days": days,
                })
            }
            _ => json!({ "valid": false, "debt_min": 0, "need_h": need_h, "days": [] }),
        }
    };

    // symptom radar on Oura's nightly numbers
    let symptoms = {
        use oura_summary::symptoms::{symptom_signs, NightBiomarkers};
        let marks: Vec<(i64, NightBiomarkers)> = history
            .iter()
            .filter(|d| d.day > today - 60 && (d.lowest_hr.is_some() || d.temp_dev.is_some()))
            .map(|d| {
                (
                    d.day,
                    NightBiomarkers {
                        skin_temp: d.temp_dev,
                        lowest_hr: d.lowest_hr,
                        hrv_ms: d.avg_hrv,
                        breath_rate: d.breath,
                    },
                )
            })
            .collect();
        match marks.split_last() {
            Some(((day, tonight), rest)) if *day >= today - 1 => {
                let hist: Vec<NightBiomarkers> = rest.iter().map(|(_, m)| *m).collect();
                symptom_signs(*tonight, &hist, &ymd_of(*day))
            }
            _ => json!({ "available": false, "status": "MISSING_LAST_NIGHT_SLEEP" }),
        }
    };

    // resilience: Oura's own level and contributors (latest day that has one)
    let resilience = match history.iter().rev().find(|d| d.oura.contains_key("resilience_level")) {
        Some(d) if d.day >= today - 3 => {
            let o = |k: &str| d.oura.get(k).copied();
            let idx = o("resilience_level").unwrap_or(1.0) as usize;
            json!({
                "available": true,
                "level": calib::LEVELS.get(idx.saturating_sub(1)).copied().unwrap_or("—"),
                "sleep_recovery": o("resilience.sleep_recovery").map(f64::round),
                "daytime_recovery": o("resilience.daytime_recovery").map(f64::round),
                "stress_load": o("resilience.stress").map(f64::round),
                "ymd": ymd_of(d.day),
                "source": "oura",
                "calibrated": false,
            })
        }
        _ => json!({ "available": false, "days": 0, "source": "oura" }),
    };

    // VO₂ max: Oura's latest estimate
    let rhr_now = median(history.iter().rev().take(14).filter_map(|d| d.lowest_hr).collect());
    let vo2 = history
        .iter()
        .rev()
        .find_map(|d| d.oura.get("vo2max").map(|v| (d.day, *v)));
    let fitness = json!({
        "vo2max": vo2.map(|v| v.1),
        "method": if vo2.is_some() { "oura" } else { "none" },
        "anchor": vo2.map(|(day, v)| json!({ "vo2": v, "ymd": ymd_of(day), "manual": false })),
        "rhr_now": rhr_now,
        "age": age,
        "female": female,
    });

    // bedtime window: when your best-scoring nights started (last 30)
    let bedtime = {
        let recent: Vec<&Day> = history
            .iter()
            .rev()
            .filter(|d| d.oura.contains_key("sleep") && d.bed_start_h.is_some())
            .take(30)
            .collect();
        let med = median(recent.iter().filter_map(|d| d.oura.get("sleep").copied()).collect()).unwrap_or(0.0);
        // bedtimes after midnight count as 24+ so the median doesn't wrap
        let starts: Vec<f64> = recent
            .iter()
            .filter(|d| d.oura.get("sleep").copied().unwrap_or(0.0) >= med)
            .filter_map(|d| d.bed_start_h.map(|h| if h < 12.0 { h + 24.0 } else { h }))
            .collect();
        match median(starts) {
            Some(m) if recent.len() >= 7 => json!({
                "available": true,
                "window_start_h": (m - 0.25).rem_euclid(24.0),
                "window_end_h": (m + 0.5).rem_euclid(24.0),
                "nights": recent.len(),
            }),
            _ => json!({ "available": false }),
        }
    };

    let latest_hr = hr.last().map(|&(t, bpm)| {
        json!({ "latest": bpm.round(), "hm": hm(t, tz), "at_unix": t as i64, "date": ymd_of(local_day(t, tz)) })
    });

    // the ring as Oura reports it
    let battery: Vec<(f64, f64)> = docs(journal_path, "ring_battery_level")
        .iter()
        .filter_map(|d| Some((unix_of(d["timestamp"].as_str()?, tz)?, f(&d["level"])?)))
        .filter(|(t, _)| *t > now_unix - 14.0 * 86_400.0)
        .collect();
    let ring = docs(journal_path, "ring_configuration")
        .into_iter()
        .max_by_key(|d| d["set_up_at"].as_str().unwrap_or("").to_string())
        .unwrap_or(Value::Null);
    let status = journal::get_setting(journal_path, "oura_cloud")
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);
    let synced = f(&status["synced_unix"]);
    let rests: Vec<Value> = docs(journal_path, "rest_mode_period");
    let rest_open = rests
        .iter()
        .rev()
        .find(|r| r["end_day"].is_null() && r["end_time"].is_null());
    let local_rest = journal::rest_periods(journal_path).unwrap_or_default();
    let stress_days = history
        .iter()
        .filter(|d| d.day > today - 14 && d.stressed_min.is_some())
        .count();
    let latest_target = history.iter().rev().find_map(|d| d.target_kcal);
    let step_goal: f64 = journal::get_setting(journal_path, "step_goal")
        .and_then(|s| s.parse().ok())
        .unwrap_or(8000.0);

    json!({
        "source": "oura_cloud",
        "has_data": !days_json.is_empty(),
        "generated_at": now_unix,
        "tz_hours": tz,
        "digest": null,
        "device": {
            "serial": null,
            "firmware": ring["firmware_version"],
            "hardware": ring["hardware_type"],
            "color": ring["color"],
            "design": ring["design"],
            "size": ring["size"],
            "battery_pct": battery.last().map(|b| b.1),
            "battery_at_unix": battery.last().map(|b| b.0),
            "battery_history": battery.iter().map(|(t, p)| json!([t, p])).collect::<Vec<_>>(),
            "synced": synced,
            "synced_hm": synced.map(|t| hm(t, tz)),
            "fresh_hours": synced.map(|t| ((now_unix - t) / 3600.0 * 10.0).round() / 10.0),
            "days_of_data": history.len(),
            "measuring": null,
            "streams": null,
            "insights": null,
            "total_events": null,
        },
        "account": {
            "email": personal["email"],
            "age": personal["age"],
        },
        "latest_hr": latest_hr,
        "profile": {
            "age": personal["age"],
            "weight_kg": personal["weight"],
            "height_m": personal["height"],
            "sex": if female { "f" } else if personal["biological_sex"].is_string() { "m" } else { "" },
        },
        "goals": { "activity_kcal": latest_target, "steps": step_goal, "activity_kcal_auto": true },
        "days": days_json,
        "trends": trends,
        "calendar": calendar,
        "history": {
            "imported_days": history.len(),
            "through_ymd": history.last().map(|d| ymd_of(d.day)),
        },
        "calibration": { "active": false, "days": 0, "source": "oura" },
        "sleep_debt": sleep_debt,
        "symptoms": symptoms,
        "fitness": fitness,
        "resilience": resilience,
        "bedtime": bedtime,
        "stress_available": stress_days > 0,
        "stress_baseline_days": stress_days,
        "detected_activities": [],
        "rest_mode": {
            "active": rest_open.is_some() || local_rest.iter().any(|(_, e)| e.is_none()),
            "since_unix": rest_open
                .and_then(|r| r["start_time"].as_str().and_then(|s| unix_of(s, tz)))
                .or_else(|| local_rest.iter().find(|(_, e)| e.is_none()).map(|(s, _)| *s as f64)),
            "from_oura": rest_open.is_some(),
        },
        "clock_warnings": [],
        "undated_nights": 0,
        "body_battery": battery_now,
    })
}

// ── demo account ─────────────────────────────────────────────────────────────

/// A cell from an export CSV as a JSON value (nested JSON, number, or text).
fn cell_value(s: &str) -> Option<Value> {
    let t = s.trim();
    if t.is_empty() || t == "null" || t == "None" {
        return None;
    }
    if t.starts_with('{') || t.starts_with('[') {
        return serde_json::from_str::<Value>(t)
            .ok()
            .or_else(|| {
                serde_json::from_str::<Value>(
                    &t.replace('\'', "\"")
                        .replace("None", "null")
                        .replace("True", "true")
                        .replace("False", "false"),
                )
                .ok()
            })
            .or_else(|| Some(Value::String(t.to_string())));
    }
    if let Ok(n) = t.parse::<f64>() {
        if n.is_finite() && !t.starts_with('+') && !(t.len() > 1 && t.starts_with('0') && !t.starts_with("0.")) {
            return Some(json!(n));
        }
    }
    Some(Value::String(t.to_string()))
}

fn collection_of_file(name: &str) -> Option<&'static str> {
    let stem = history::norm(name.trim_end_matches(".csv"));
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    Some(match stem {
        "dailysleep" => "daily_sleep",
        "dailyreadiness" => "daily_readiness",
        "dailyactivity" => "daily_activity",
        "sleepmodel" | "sleep" => "sleep",
        "dailystress" => "daily_stress",
        "dailyresilience" => "daily_resilience",
        "dailyspo" | "dailyspo2" => "daily_spo2",
        "vo2max" => "vo2_max",
        "dailycardiovascularage" => "daily_cardiovascular_age",
        "workout" | "workouts" => "workout",
        _ => return None,
    })
}

/// API-shaped pages (`(collection, body)`) from an export's CSVs.
pub fn pages_from_export(path: &std::path::Path) -> Result<Vec<(String, String)>, String> {
    let mut out = vec![];
    for (name, rows) in history::export_groups(path)? {
        let Some(col) = collection_of_file(&name) else { continue };
        let data: Vec<Value> = rows
            .iter()
            .map(|r| {
                Value::Object(
                    r.iter()
                        .filter_map(|(k, v)| Some((k.clone(), cell_value(v)?)))
                        .collect(),
                )
            })
            .collect();
        out.push((col.to_string(), json!({ "data": data, "next_token": null }).to_string()));
    }
    Ok(out)
}

/// Fill `journal_path` with a synthetic Oura account: `days` of history ending
/// today, plus two weeks of 5-minute heart rate, a profile and a ring.
pub fn write_demo(journal_path: &str, days: u32, tz: f64, now_unix: f64) -> Result<Value, String> {
    clear(journal_path)?;
    let today = local_day(now_unix, tz);
    // next to the journal: Android apps can't write the system temp dir
    let dir = std::path::Path::new(journal_path)
        .parent()
        .map(|p| p.join(".demo-export"))
        .unwrap_or_else(|| std::env::temp_dir().join("oura-cloud-demo"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join("demo.zip");
    crate::synth::write_export(&zip.to_string_lossy(), days, today, tz, 0x5eed_0a2a).map_err(|e| e.to_string())?;
    for (col, body) in pages_from_export(&zip)? {
        store(journal_path, &col, &body, tz)?;
    }
    let _ = std::fs::remove_dir_all(&dir);
    rebuild(journal_path, tz, now_unix)?;

    // heart rate: two weeks of 5-minute samples shaped by each night's lows
    let history = history::load_history(journal_path);
    let mut seed: u64 = 0x0a2a_5eed;
    let mut noise = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
    };
    let mut hr = vec![];
    for day in today - 13..=today {
        let low = history
            .iter()
            .find(|d| d.day == day)
            .and_then(|d| d.lowest_hr)
            .unwrap_or(54.0);
        let start = (day * 86_400) as f64 - tz * 3600.0;
        let mut t = start;
        while t < (start + 86_400.0).min(now_unix) {
            let h = (t - start) / 3600.0;
            let (bpm, src) = if !(6.75..23.0).contains(&h) {
                (low + 4.0 + 3.0 * noise(), "rest")
            } else {
                let walk = if noise() > 0.42 { 25.0 } else { 0.0 };
                (
                    66.0 + 8.0 * (std::f64::consts::PI * (h - 7.0) / 16.0).sin() + 6.0 * noise() + walk,
                    "awake",
                )
            };
            let off = crate::synth::RING_OFF.iter().any(|&(when, from, to)| day == today - when && (from..to).contains(&h));
            if !off {
                hr.push(json!({ "bpm": bpm.round(), "source": src, "timestamp": format!("{}+00:00", iso_utc(t)) }));
            }
            t += 300.0;
        }
    }
    store(journal_path, "heartrate", &json!({ "data": hr }).to_string(), tz)?;
    let spo2: Vec<Value> = history
        .iter()
        .filter(|d| d.total_sleep_min.is_some())
        .map(|d| {
            let avg = (96.4 + 1.2 * noise()).min(99.0);
            json!({
                "id": format!("spo2-{}", d.day),
                "day": ymd_of(d.day),
                "spo2_percentage": { "average": (avg * 10.0).round() / 10.0 },
                "breathing_disturbance_index": (4.0 + 6.0 * (noise() + 0.5)).round(),
            })
        })
        .collect();
    store(journal_path, "daily_spo2", &json!({ "data": spo2 }).to_string(), tz)?;
    let battery: Vec<Value> = (0..14 * 6)
        .map(|i| {
            let t = now_unix - (14 * 6 - i) as f64 * 4.0 * 3600.0;
            let level = 100.0 - ((i % 30) as f64 * 3.1);
            json!({ "level": level.round(), "charging": false, "timestamp": format!("{}+00:00", iso_utc(t)) })
        })
        .collect();
    store(
        journal_path,
        "ring_battery_level",
        &json!({ "data": battery }).to_string(),
        tz,
    )?;
    store(
        journal_path,
        "personal_info",
        &json!({ "id": "demo", "age": 34, "weight": 78.0, "height": 1.8, "biological_sex": "male", "email": "demo@example.com" }).to_string(),
        tz,
    )?;
    store(
        journal_path,
        "ring_configuration",
        &json!({ "data": [{ "id": "demo-ring", "color": "silver", "design": "heritage", "firmware_version": "demo", "hardware_type": null, "set_up_at": "2026-11-20T12:00:00+00:00", "size": 9 }] }).to_string(),
        tz,
    )?;
    rebuild(journal_path, tz, now_unix)
}

fn iso_utc(unix: f64) -> String {
    let day = (unix / 86_400.0).floor() as i64;
    let sod = (unix as i64).rem_euclid(86_400);
    format!(
        "{}T{:02}:{:02}:{:02}",
        ymd_of(day),
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("journal.db").to_string_lossy().to_string();
        (dir, p)
    }

    #[test]
    fn civil_round_trip() {
        for ymd in ["1970-01-01", "2024-02-29", "2026-12-08", "2000-03-01"] {
            assert_eq!(ymd_of(day_number(ymd).unwrap()), ymd);
        }
    }

    #[test]
    fn stores_pages_upserts_and_builds_the_view() {
        let (_d, j) = tmp();
        let tz = -6.0;
        let page = json!({ "data": [
            { "id": "a", "day": "2026-12-06", "score": 81, "timestamp": "2026-12-06T00:00:00-06:00",
              "contributors": { "deep_sleep": 70, "efficiency": 90, "latency": 80, "rem_sleep": 75, "restfulness": 70, "timing": 85, "total_sleep": 80 } },
            { "id": "b", "day": "2026-12-07", "score": 77, "timestamp": "2026-12-07T00:00:00-06:00",
              "contributors": { "deep_sleep": 60, "efficiency": 88, "latency": 70, "rem_sleep": 72, "restfulness": 66, "timing": 80, "total_sleep": 74 } }
        ], "next_token": null });
        assert_eq!(store(&j, "daily_sleep", &page.to_string(), tz).unwrap(), 2);
        // Oura revises a score: the same id is replaced, not duplicated
        let fix = json!({ "data": [ { "id": "b", "day": "2026-12-07", "score": 79, "contributors": { "total_sleep": 74 } } ] });
        assert_eq!(store(&j, "daily_sleep", &fix.to_string(), tz).unwrap(), 1);
        let ready = json!({ "data": [
            { "id": "r1", "day": "2026-12-07", "score": 84, "temperature_deviation": -0.12,
              "contributors": { "activity_balance": 80, "body_temperature": 98, "hrv_balance": 77, "previous_day_activity": 85,
                                "previous_night": 79, "recovery_index": 90, "resting_heart_rate": 88, "sleep_balance": 82 } }
        ] });
        store(&j, "daily_readiness", &ready.to_string(), tz).unwrap();
        let act = json!({ "data": [
            { "id": "x1", "day": "2026-12-07", "score": 90, "steps": 9123, "active_calories": 420, "total_calories": 2510,
              "target_calories": 450, "sedentary_time": 25200, "medium_activity_time": 2400, "high_activity_time": 600,
              "low_activity_time": 12000, "equivalent_walking_distance": 7100, "inactivity_alerts": 1,
              "contributors": { "meet_daily_targets": 80, "move_every_hour": 95, "recovery_time": 100, "stay_active": 85, "training_frequency": 90, "training_volume": 88 } }
        ] });
        store(&j, "daily_activity", &act.to_string(), tz).unwrap();
        let sleep = json!({ "data": [
            { "id": "s1", "day": "2026-12-07", "type": "long_sleep",
              "bedtime_start": "2026-12-06T22:41:00-06:00", "bedtime_end": "2026-12-07T06:35:00-06:00",
              "time_in_bed": 28440, "total_sleep_duration": 25800, "deep_sleep_duration": 4800, "rem_sleep_duration": 5700,
              "light_sleep_duration": 15300, "awake_time": 2640, "efficiency": 91, "latency": 600,
              "lowest_heart_rate": 52, "average_hrv": 48, "average_breath": 14.6,
              "readiness": { "temperature_deviation": -0.12 } }
        ] });
        store(&j, "sleep", &sleep.to_string(), tz).unwrap();
        let resil = json!({ "data": [ { "id": "z", "day": "2026-12-07", "level": "solid",
            "contributors": { "sleep_recovery": 72.5, "daytime_recovery": 41.0, "stress": 60.2 } } ] });
        store(&j, "daily_resilience", &resil.to_string(), tz).unwrap();
        let vo2 = json!({ "data": [ { "id": "v", "day": "2026-12-01", "timestamp": "2026-12-01T00:00:00", "vo2_max": 44.0 } ] });
        store(&j, "vO2_max", &vo2.to_string(), tz).unwrap();
        let cva = json!({ "data": [ { "id": "c", "day": "2026-12-06", "vascular_age": 31 } ] });
        store(&j, "daily_cardiovascular_age", &cva.to_string(), tz).unwrap();
        let hr = json!({ "data": [
            { "bpm": 61, "source": "awake", "timestamp": "2026-12-07T15:00:00+00:00" },
            { "bpm": 75, "source": "awake", "timestamp": "2026-12-07T15:05:00+00:00" },
            { "bpm": 66, "source": "awake", "timestamp": "2026-12-07T16:10:00+00:00" }
        ] });
        assert_eq!(store(&j, "heartrate", &hr.to_string(), tz).unwrap(), 3);
        let person = json!({ "id": "p", "age": 33, "weight": 80.0, "height": 1.8, "biological_sex": "male", "email": "x@example.com" });
        store(&j, "personal_info", &person.to_string(), tz).unwrap();
        let batt = json!({ "data": [ { "level": 64, "charging": false, "timestamp": "2026-12-07T21:00:00+00:00" } ] });
        store(&j, "ring_battery_level", &batt.to_string(), tz).unwrap();

        // noon on 2026-12-07 local
        let now = (day_number("2026-12-07").unwrap() * 86_400) as f64 + 18.0 * 3600.0;
        let st = rebuild(&j, tz, now).unwrap();
        assert_eq!(st["days"], 3, "{st}");
        let v = view_json(&j, tz, now, 30);
        assert_eq!(v["source"], "oura_cloud");
        let d0 = &v["days"][0];
        assert_eq!(d0["ymd"], "2026-12-07", "{v}");
        assert_eq!(d0["is_today"], true);
        assert_eq!(d0["sleep"]["score"], 79.0, "revised score wins");
        assert_eq!(d0["readiness"]["score"], 84.0);
        assert_eq!(d0["activity"]["steps"], 9123.0);
        assert_eq!(v["trends"]["vascular_age"][0][1], 31.0, "{}", v["trends"]);
        assert_eq!(d0["activity"]["distance_m"], 7100.0);
        assert_eq!(d0["activity"]["partial"], true);
        assert_eq!(d0["sleep"]["lowest_hr"], 52.0);
        let hours = d0["heart_hours"].as_array().unwrap();
        assert_eq!(hours.len(), 2, "{hours:?}");
        assert_eq!(hours[0]["hour"], 9);
        assert_eq!(hours[0]["high"], 75.0);
        assert_eq!(v["latest_hr"]["latest"], 66.0);
        assert_eq!(v["latest_hr"]["hm"], "10:10");
        assert_eq!(v["resilience"]["level"], "Solid");
        assert_eq!(v["resilience"]["stress_load"], 60.0);
        assert_eq!(v["fitness"]["vo2max"], 44.0);
        assert_eq!(v["device"]["battery_pct"], 64.0);
        assert_eq!(v["profile"]["sex"], "m");
        assert_eq!(v["calendar"].as_array().unwrap().len(), 3);
        assert_eq!(v["trends"]["sleep"].as_array().unwrap().len(), 2);

        let one = day_json(&j, "2026-12-06", tz, now);
        assert_eq!(one["sleep"]["score"], 81.0);
        assert_eq!(one["is_today"], false);
        assert_eq!(day_json(&j, "2026-11-01", tz, now)["empty"], true);

        // a re-fetched window forgets what Oura deleted
        forget_window(&j, "daily_sleep", "2026-12-07").unwrap();
        rebuild(&j, tz, now).unwrap();
        assert!(view_json(&j, tz, now, 30)["days"][0]["sleep"]["score"].is_null());

        clear(&j).unwrap();
        assert_eq!(view_json(&j, tz, now, 30)["has_data"], false);
        assert!(status(&j)["collections"]
            .as_object()
            .unwrap()
            .get("daily_sleep")
            .is_none());
    }

    #[test]
    fn synthetic_year_round_trips_through_the_api_shape() {
        // the demo export's CSVs are API-v2 shaped; feed them as API pages
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("x.zip");
        let today = day_number("2026-12-08").unwrap();
        crate::synth::write_export(&zip.to_string_lossy(), 60, today - 1, -6.0, 7).unwrap();
        let (_d, j) = tmp();
        for (name, body) in pages_from_export(&zip).unwrap() {
            store(&j, &name, &body, -6.0).unwrap();
        }
        let now = (today * 86_400) as f64 + 18.0 * 3600.0;
        let st = rebuild(&j, -6.0, now).unwrap();
        assert!(st["days"].as_u64().unwrap() >= 59, "{st}");
        assert!(st["nights"].as_u64().unwrap() >= 50, "{st}");
        let v = view_json(&j, -6.0, now, 120);
        let d = &v["days"][0];
        assert!(
            d["sleep"]["stages_5min"].as_array().is_some_and(|a| a.len() > 50),
            "{d}"
        );
        assert!(d["readiness"]["contributors"].as_array().is_some_and(|a| !a.is_empty()));
        assert_eq!(
            v["calendar"].as_array().unwrap().len(),
            st["days"].as_u64().unwrap() as usize
        );
    }

    #[test]
    fn carry_over_tunes_direct_ring_mode_and_skips_when_nothing_changed() {
        let (_d, cloud_j) = tmp();
        let (_e, ring_j) = tmp();
        let tz = -6.0;
        let now = 1_797_800_000.0;
        // an older export already in direct ring mode: a day the account doesn't have
        let old = Day { day: day_number("2025-01-15").unwrap(), imported: true, ..Default::default() };
        history::save_history(&ring_j, &[old]).unwrap();
        write_demo(&cloud_j, 40, tz, now).unwrap();
        let account = history::load_history(&cloud_j);

        let r = carry_over(&ring_j, &cloud_j, 75.0, 35.0, now).unwrap();
        assert_eq!(r["carried"], true, "{r}");
        let ring = history::load_history(&ring_j);
        assert_eq!(ring.len(), account.len() + 1, "keeps the export's day and adds the account's");
        assert!(ring.iter().any(|d| d.day == day_number("2025-01-15").unwrap()));
        assert!(history::load_calibration(&ring_j).days > 0);
        assert_eq!(history::load_nights_by_day(&ring_j).len(), history::load_nights_by_day(&cloud_j).len());
        assert_eq!(history::status(&ring_j)["import"]["source"], "account");

        // nothing new: no refit
        let again = carry_over(&ring_j, &cloud_j, 75.0, 35.0, now + 3600.0).unwrap();
        assert_eq!(again["carried"], false, "{again}");

        // nothing downloaded: nothing to carry
        let (_f, empty) = tmp();
        assert_eq!(carry_over(&ring_j, &empty, 75.0, 35.0, now).unwrap()["carried"], false);
    }

    #[test]
    fn shadow_mode_sets_the_apps_own_math_next_to_ouras() {
        let (_d, j) = tmp();
        let tz = -6.0;
        let now = 1_797_800_000.0;
        write_demo(&j, 40, tz, now).unwrap();
        let v = compare_json(&j, tz, now, 30);
        assert_eq!(v["available"], true, "{v}");
        assert!(v["days"].as_array().unwrap().len() <= 30);
        assert!(v["days_compared"].as_u64().unwrap() >= 20, "{v}");
        for s in v["scores"].as_array().unwrap() {
            assert!(s["n"].as_u64().unwrap() >= 20, "{s}");
            let gap = s["mean_gap"].as_f64().unwrap();
            assert!((0.0..=100.0).contains(&gap), "{s}");
        }
        // every compared day carries both sides where Oura scored it
        let d = &v["days"][1];
        assert!(d["sleep"]["app"].is_number() && d["sleep"]["oura"].is_number(), "{d}");
        assert!(d["steps"]["app"].is_number(), "{d}");
        // 40 nights: enough to train and test the staging model
        assert!(v["stages"]["nights"].as_u64().unwrap() >= 20, "{}", v["stages"]);
        // nothing stored: nothing to compare
        let (_e, empty) = tmp();
        assert_eq!(compare_json(&empty, tz, now, 30)["available"], false);
    }

    #[test]
    fn demo_account_has_everything_the_screens_need() {
        let (_d, j) = tmp();
        let now = (day_number("2026-12-08").unwrap() * 86_400) as f64 + 20.0 * 3600.0;
        let st = write_demo(&j, 120, -6.0, now).unwrap();
        assert!(st["days"].as_u64().unwrap() >= 119, "{st}");
        let v = view_json(&j, -6.0, now, 120);
        assert_eq!(v["days"][0]["ymd"], "2026-12-08");
        assert!(v["days"][0]["heart_hours"].as_array().is_some_and(|a| a.len() >= 10));
        assert!(v["latest_hr"]["latest"].as_f64().is_some());
        assert!(v["device"]["battery_pct"].as_f64().is_some());
        assert_eq!(v["resilience"]["available"], true, "{}", v["resilience"]);
        assert!(v["fitness"]["vo2max"].as_f64().is_some());
        assert_eq!(v["sleep_debt"]["valid"], true);
        assert!(
            v["symptoms"]["available"].as_bool().unwrap_or(false),
            "{}",
            v["symptoms"]
        );
        assert_eq!(v["bedtime"]["available"], true);
        assert!(v["days"][1]["activity"]["met_15min"]
            .as_array()
            .is_some_and(|a| a.len() == 96));
        assert!(v["days"][1]["sleep"]["spo2"].as_f64().is_some_and(|x| x > 90.0), "{}", v["days"][1]["sleep"]);
        assert!(!v["trends"]["spo2"].as_array().unwrap().is_empty());
    }
}
