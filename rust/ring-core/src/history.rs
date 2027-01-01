//! Import an Oura data export (Membership Hub → "Export data") and keep it as your
//! history: baselines are mature from the first night with the new app, trends
//! reach back past the switch, and [`calib`](crate::calib) learns your curves.
//!
//! Accepted input: the export ZIP, a folder, or individual CSV files. The current
//! export is an `App Data/` folder of CSVs following Oura's API v2 data models —
//! semicolon-separated (some exports mix delimiters), nested objects such as
//! `contributors` stored as JSON text in one cell, durations in seconds, file names
//! sometimes date-suffixed. The older "Oura on the Web" trends CSV (one row per
//! day, a column per score/contributor) is accepted too.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;

use rusqlite::params;
use serde_json::{json, Value};

use crate::calib::{self, Calibration, Day};
use crate::journal;
use crate::staging::{self, NightSignals};

// ── CSV ──────────────────────────────────────────────────────────────────────

/// RFC-4180-ish parser: quoted fields with doubled quotes, delimiters and newlines
/// inside quotes. The delimiter is whichever of `;` `,` `\t` is most common in the
/// header line (outside quotes).
pub fn parse_csv(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let text = text.trim_start_matches('\u{feff}');
    let header_line: String = {
        let mut q = false;
        text.chars()
            .take_while(|c| {
                if *c == '"' {
                    q = !q;
                }
                q || (*c != '\n' && *c != '\r')
            })
            .collect()
    };
    let count = |d: char| {
        let mut q = false;
        header_line
            .chars()
            .filter(|c| {
                if *c == '"' {
                    q = !q;
                }
                !q && *c == d
            })
            .count()
    };
    let delim = [';', ',', '\t']
        .into_iter()
        .max_by_key(|d| count(*d))
        .unwrap_or(';');
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_q = false;
    while let Some(c) = chars.next() {
        if in_q {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_q = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' {
            in_q = true;
        } else if c == delim {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                rows.push(std::mem::take(&mut row));
            }
            row.clear();
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    if rows.is_empty() {
        return (vec![], vec![]);
    }
    let header = rows.remove(0);
    (header, rows)
}

/// Header normalisation: lower-case alphanumerics only, so `total_sleep_duration`,
/// `TotalSleepDuration` and `Total Sleep Duration` all match.
pub fn norm(h: &str) -> String {
    h.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// One record: normalised column name → cell text (nested objects as JSON text).
pub type Row = HashMap<String, String>;

fn rows_of(text: &str) -> Vec<Row> {
    let (header, rows) = parse_csv(text);
    let keys: Vec<String> = header.iter().map(|h| norm(h)).collect();
    rows.into_iter()
        .map(|r| {
            keys.iter()
                .cloned()
                .zip(r.into_iter().map(|v| v.trim().to_string()))
                .collect()
        })
        .collect()
}

fn cell<'a>(r: &'a Row, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        r.get(*k)
            .map(|s| s.as_str())
            .filter(|s| !s.is_empty() && *s != "null" && *s != "None")
    })
}

fn num(r: &Row, keys: &[&str]) -> Option<f64> {
    cell(r, keys)
        .and_then(|s| s.replace(',', ".").parse::<f64>().ok())
        .filter(|x| x.is_finite())
}

/// A JSON object stored as text in a cell (tolerates Python-style quoting).
fn json_cell(r: &Row, key: &str) -> Option<Value> {
    let s = cell(r, &[key])?;
    serde_json::from_str::<Value>(s)
        .ok()
        .or_else(|| {
            serde_json::from_str::<Value>(
                &s.replace('\'', "\"")
                    .replace("None", "null")
                    .replace("True", "true")
                    .replace("False", "false"),
            )
            .ok()
        })
        .filter(|v| v.is_object())
}

/// A contributor sub-score: inside the `contributors` JSON cell, as a flattened
/// `contributors_<name>` column, or (trends CSV) as `<alias> Score`.
fn contributor(r: &Row, name: &str, trends_aliases: &[&str]) -> Option<f64> {
    if let Some(c) = json_cell(r, "contributors") {
        if let Some(v) = c.get(name).and_then(|v| v.as_f64()) {
            return Some(v);
        }
        // camelCase / PascalCase keys inside the object
        let n = norm(name);
        if let Some(obj) = c.as_object() {
            if let Some(v) = obj
                .iter()
                .find(|(k, _)| norm(k) == n)
                .and_then(|(_, v)| v.as_f64())
            {
                return Some(v);
            }
        }
    }
    let flat = format!("contributors{}", norm(name));
    num(r, &[flat.as_str()]).or_else(|| {
        let keys: Vec<String> = trends_aliases
            .iter()
            .map(|a| format!("{}score", norm(a)))
            .collect();
        let refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
        num(r, &refs)
    })
}

/// `YYYY-MM-DD` (optionally followed by a time) → days since 1970-01-01.
fn day_of(s: &str) -> Option<i64> {
    let s = s.get(..10)?;
    let mut p = s.split('-');
    let y: i64 = p.next()?.parse().ok()?;
    let m: u32 = p.next()?.parse().ok()?;
    let d: u32 = p.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| oura_summary::days_from_civil(y, m, d))
}

/// ISO-8601 timestamp → (local wall-clock seconds since epoch, UTC offset seconds if given).
pub(crate) fn parse_ts(s: &str) -> Option<(f64, Option<f64>)> {
    let day = day_of(s)?;
    let rest = s.get(10..)?.trim_start_matches(['T', ' ']);
    let mut it = rest.splitn(3, ':');
    let hh: f64 = it.next()?.get(..2)?.parse().ok()?;
    let mm: f64 = it.next()?.get(..2)?.parse().ok()?;
    let tail = it.next().unwrap_or("00");
    let sec_end = tail
        .find(|c: char| c == '+' || c == '-' || c == 'Z')
        .unwrap_or(tail.len());
    let ss: f64 = tail[..sec_end].parse().unwrap_or(0.0);
    let off = match tail.get(sec_end..) {
        Some("Z") => Some(0.0),
        Some(o) if o.len() >= 3 => {
            let sign = if o.starts_with('-') { -1.0 } else { 1.0 };
            let digits: String = o[1..].chars().filter(|c| c.is_ascii_digit()).collect();
            let oh: f64 = digits.get(..2)?.parse().ok()?;
            let om: f64 = digits.get(2..4).and_then(|x| x.parse().ok()).unwrap_or(0.0);
            Some(sign * (oh * 3600.0 + om * 60.0))
        }
        _ => None,
    };
    Some((day as f64 * 86_400.0 + hh * 3600.0 + mm * 60.0 + ss, off))
}

fn local_hour_of(naive: f64) -> f64 {
    (naive.rem_euclid(86_400.0)) / 3600.0
}

// ── reading the export ───────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    DailySleep,
    DailyReadiness,
    DailyActivity,
    Sleep,
    DailyStress,
    DailyResilience,
    DailySpo2,
    Vo2Max,
    CardioAge,
    Workout,
    Trends,
}

fn kind_of(name: &str, header_keys: &[String]) -> Option<Kind> {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = norm(file.trim_end_matches(".csv").trim_end_matches(".CSV"));
    let stem: String = stem
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_string();
    let k = if stem.starts_with("dailysleep") {
        Kind::DailySleep
    } else if stem.starts_with("dailyreadiness") {
        Kind::DailyReadiness
    } else if stem.starts_with("dailyactivity") {
        Kind::DailyActivity
    } else if stem.starts_with("sleepmodel") || stem == "sleep" || stem.starts_with("sleepperiod") {
        Kind::Sleep
    } else if stem.starts_with("dailystress") {
        Kind::DailyStress
    } else if stem.starts_with("dailyresilience") {
        Kind::DailyResilience
    } else if stem.starts_with("dailyspo") {
        // (the trailing "2" of "spo2" went with the digit trim above)
        Kind::DailySpo2
    } else if stem.starts_with("vo2max") {
        Kind::Vo2Max
    } else if stem.starts_with("dailycardiovascularage") || stem.starts_with("cardiovascularage") {
        Kind::CardioAge
    } else if stem == "workout" || stem == "workouts" {
        Kind::Workout
    } else if header_keys.iter().any(|h| h == "date")
        && header_keys
            .iter()
            .any(|h| h == "sleepscore" || h == "readinessscore")
    {
        Kind::Trends
    } else {
        return None;
    };
    Some(k)
}

/// `(name, text)` of every CSV in a ZIP, folder or single file.
fn read_sources(path: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    if path.is_dir() {
        let mut stack = vec![path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .flatten()
            {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if is_csv_name(&p.to_string_lossy()) {
                    if let Ok(t) = std::fs::read(&p) {
                        out.push((
                            p.to_string_lossy().to_string(),
                            String::from_utf8_lossy(&t).to_string(),
                        ));
                    }
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) {
                    out.extend(read_sources(&p)?);
                }
            }
        }
        return Ok(out);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("can't read file: {e}"))?;
    if bytes.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|e| format!("not a readable ZIP: {e}"))?;
        for i in 0..zip.len() {
            let Ok(mut f) = zip.by_index(i) else { continue };
            let name = f.name().to_string();
            if f.is_dir()
                || name.contains("__MACOSX")
                || name.rsplit('/').next().is_some_and(|n| n.starts_with("._"))
            {
                continue;
            }
            if is_csv_name(&name) {
                let mut buf = Vec::new();
                if f.read_to_end(&mut buf).is_ok() {
                    out.push((name, String::from_utf8_lossy(&buf).to_string()));
                }
            }
        }
    } else {
        out.push((
            path.to_string_lossy().to_string(),
            String::from_utf8_lossy(&bytes).to_string(),
        ));
    }
    Ok(out)
}

fn is_csv_name(n: &str) -> bool {
    n.to_ascii_lowercase().ends_with(".csv")
}

// ── normalising rows into days ───────────────────────────────────────────────

struct Builder {
    days: BTreeMap<i64, Day>,
    /// candidate sleep periods per wake day: (in-bed minutes, is long_sleep, row)
    periods: BTreeMap<i64, Vec<(f64, bool, Row)>>,
    workouts: Vec<journal::Workout>,
    files: Vec<Value>,
    tz_hours: f64,
    /// per main night: signals + Oura's 30-second stages (for the staging model)
    nights: Vec<(i64, NightSignals, Vec<u8>)>,
    /// 15-minute MET for the small hours (00:00–04:00) of a day, from the activity
    /// record of the day before (Oura's activity day runs 04:00 to 04:00)
    met_head: BTreeMap<i64, Vec<Option<f64>>>,
}

/// Everything parsed from an export.
pub struct Parsed {
    pub days: Vec<Day>,
    pub workouts: Vec<journal::Workout>,
    pub files: Vec<Value>,
    pub nights: Vec<(i64, NightSignals, Vec<u8>)>,
}

fn digits(s: Option<&str>) -> Vec<u8> {
    s.map(|s| s.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect()).unwrap_or_default()
}

/// A `{interval, items, timestamp}` sample cell as `(t, value)` points.
fn sample(r: &Row, key: &str, min: f64) -> Vec<(f64, f64)> {
    json_cell(r, key)
        .and_then(|s| {
            let t0 = parse_ts(s["timestamp"].as_str()?)?.0;
            let iv = s["interval"].as_f64().unwrap_or(300.0);
            Some(
                s["items"]
                    .as_array()?
                    .iter()
                    .enumerate()
                    .filter_map(|(i, v)| v.as_f64().filter(|b| *b > min).map(|b| (t0 + i as f64 * iv, b)))
                    .collect(),
            )
        })
        .unwrap_or_default()
}

const SLEEP_C: &[(&str, &[&str])] = &[
    ("total_sleep", &["total sleep"]),
    ("efficiency", &["sleep efficiency"]),
    ("restfulness", &["restfulness"]),
    ("rem_sleep", &["rem sleep"]),
    ("deep_sleep", &["deep sleep"]),
    ("latency", &["sleep latency"]),
    ("timing", &["sleep timing", "sleep timin"]),
];
const READINESS_C: &[(&str, &[&str])] = &[
    ("resting_heart_rate", &["resting heart rate"]),
    ("previous_night", &["previous night"]),
    ("hrv_balance", &["hrv balance"]),
    ("body_temperature", &["temperature", "body temperature"]),
    ("sleep_balance", &["sleep balance"]),
    ("previous_day_activity", &["previous day activity"]),
    ("recovery_index", &["recovery index"]),
    ("activity_balance", &["activity balance"]),
    ("sleep_regularity", &["sleep regularity"]),
];
const ACTIVITY_C: &[(&str, &[&str])] = &[
    ("stay_active", &["stay active"]),
    ("move_every_hour", &["move every hour"]),
    ("meet_daily_targets", &["meet daily targets"]),
    ("training_frequency", &["training frequency"]),
    ("training_volume", &["training volume"]),
    ("recovery_time", &["recovery time"]),
];

impl Builder {
    fn day(&mut self, d: i64) -> &mut Day {
        self.days.entry(d).or_insert_with(|| Day {
            day: d,
            imported: true,
            ..Default::default()
        })
    }

    fn scores(
        &mut self,
        r: &Row,
        d: i64,
        score: &str,
        total_aliases: &[&str],
        cs: &[(&str, &[&str])],
    ) {
        let total = num(r, total_aliases);
        let subs: Vec<(String, f64)> = cs
            .iter()
            .filter_map(|(k, al)| contributor(r, k, al).map(|v| (format!("{score}.{k}"), v)))
            .collect();
        let day = self.day(d);
        if let Some(t) = total {
            day.oura.insert(score.to_string(), t);
        }
        day.oura.extend(subs);
    }

    fn add(&mut self, kind: Kind, r: Row) {
        let Some(d) = cell(&r, &["day", "date", "summarydate"]).and_then(day_of) else {
            return;
        };
        match kind {
            Kind::DailySleep => {
                self.scores(&r, d, "sleep", &["score", "sleepscore"], SLEEP_C);
                let s = self.day(d).oura.get("sleep").copied();
                self.day(d).sleep_score = s;
            }
            Kind::DailyReadiness => {
                self.scores(
                    &r,
                    d,
                    "readiness",
                    &["score", "readinessscore"],
                    READINESS_C,
                );
                let t = num(&r, &["temperaturedeviation"]);
                let day = self.day(d);
                day.readiness_score = day.oura.get("readiness").copied();
                if day.temp_dev.is_none() {
                    day.temp_dev = t;
                }
            }
            Kind::DailyActivity => {
                self.scores(&r, d, "activity", &["score", "activityscore"], ACTIVITY_C);
                let met_start_min: Option<f64> = json_cell(&r, "met")
                    .and_then(|m| parse_ts(m["timestamp"].as_str()?))
                    .map(|t| (t.0.rem_euclid(86_400.0) / 60.0).floor());
                let met: Option<Vec<f64>> = json_cell(&r, "met").and_then(|m| {
                    m["items"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                });
                let class = digits(cell(&r, &["class5min"]));
                let day = self.day(d);
                day.steps = num(&r, &["steps"]);
                day.active_kcal = num(&r, &["activecalories", "activityburn"]);
                day.total_kcal = num(&r, &["totalcalories", "totalburn"]);
                day.target_kcal = num(&r, &["targetcalories"]);
                day.inactive_min = num(&r, &["sedentarytime"]).map(|s| s / 60.0);
                day.long_inactive = num(&r, &["inactivityalerts"]);
                day.medium_min = num(&r, &["mediumactivitytime"]).map(|s| s / 60.0);
                day.high_min = num(&r, &["highactivitytime"]).map(|s| s / 60.0);
                if let Some(v) = num(&r, &["lowactivitytime"]) {
                    day.oura.insert("low_min".into(), v / 60.0);
                }
                if let Some(v) = num(&r, &["equivalentwalkingdistance"]) {
                    day.oura.insert("distance_m".into(), v);
                }
                day.train_met_min = match (
                    num(&r, &["mediumactivitymetminutes"]),
                    num(&r, &["highactivitymetminutes"]),
                ) {
                    (Some(a), Some(b)) => Some(a + b),
                    _ => None,
                };
                if let Some(items) = met.filter(|m| m.len() >= 600) {
                    let mut basis = vec![0.0; calib::MET_KNOTS.len()];
                    let (mut kcal, mut med, mut high, mut train) = (0.0, 0.0, 0.0, 0.0);
                    for m in &items {
                        calib::met_basis_add(&mut basis, *m);
                        kcal += (m - 1.0).max(0.0) / 60.0;
                        if *m >= 6.0 {
                            high += 1.0;
                        } else if *m >= 3.0 {
                            med += 1.0;
                        }
                        if *m >= 3.0 {
                            train += m;
                        }
                    }
                    // 15-minute average MET by clock time (for the activity timeline and
                    // body battery), over the minutes the ring was worn: Oura marks time
                    // off the finger as class 0 (MET 0.1) and pads the rest of the day
                    // past the last sync with MET 0.9 beyond the end of the class string.
                    // Minutes past midnight belong to the next day.
                    let start = met_start_min.unwrap_or(240.0);
                    let mut sums = [[(0.0f64, 0u32); 96]; 2];
                    for (i, m) in items.iter().enumerate() {
                        let worn = if class.is_empty() {
                            *m >= 0.5
                        } else {
                            class.get(i / 5).is_some_and(|c| *c != 0)
                        };
                        if !worn {
                            continue;
                        }
                        let minute = (start + i as f64) as i64;
                        let (next, b) = (minute >= 1440, (minute.rem_euclid(1440) / 15) as usize);
                        sums[next as usize][b].0 += m;
                        sums[next as usize][b].1 += 1;
                    }
                    let avg = |s: &[(f64, u32); 96]| -> Vec<Option<f64>> {
                        s.iter()
                            .map(|(s, n)| (*n > 0).then(|| (s / *n as f64 * 10.0).round() / 10.0))
                            .collect()
                    };
                    day.met_15 = avg(&sums[0]);
                    self.met_head.insert(d + 1, avg(&sums[1]));
                    let day = self.day(d);
                    day.met_basis = Some(basis);
                    day.kcal_per_kg = Some(kcal);
                    day.medium_min = day.medium_min.or(Some(med));
                    day.high_min = day.high_min.or(Some(high));
                    day.train_met_min = day.train_met_min.or(Some(train));
                }
            }
            Kind::Sleep => {
                let ty = cell(&r, &["type"])
                    .unwrap_or("long_sleep")
                    .to_ascii_lowercase();
                if ty.contains("deleted") || ty == "rest" {
                    return;
                }
                let in_bed = num(&r, &["timeinbed"]).map(|s| s / 60.0).or_else(|| {
                    let a = parse_ts(cell(&r, &["bedtimestart"])?)?.0;
                    let b = parse_ts(cell(&r, &["bedtimeend"])?)?.0;
                    Some((b - a) / 60.0)
                });
                if let Some(ib) = in_bed.filter(|m| *m >= 20.0) {
                    self.periods
                        .entry(d)
                        .or_default()
                        .push((ib, ty.contains("long"), r));
                }
            }
            Kind::DailyStress => {
                let day = self.day(d);
                day.stressed_min = num(&r, &["stresshigh"]).map(|s| s / 60.0);
                day.restored_min = num(&r, &["recoveryhigh"]).map(|s| s / 60.0);
                if let Some(k) = cell(&r, &["daysummary"]).map(|s| s.to_ascii_lowercase()) {
                    let code = if k.contains("stress") { 3.0 } else if k.contains("restor") { 1.0 } else { 2.0 };
                    day.oura.insert("stress_summary".into(), code);
                }
            }
            Kind::DailyResilience => {
                let level = cell(&r, &["level"]).map(|s| s.to_ascii_lowercase());
                let idx = level.and_then(|l| {
                    calib::LEVELS
                        .iter()
                        .position(|x| x.eq_ignore_ascii_case(&l))
                });
                let subs: Vec<(String, f64)> = ["sleep_recovery", "daytime_recovery", "stress"]
                    .iter()
                    .filter_map(|k| contributor(&r, k, &[]).map(|v| (format!("resilience.{k}"), v)))
                    .collect();
                let day = self.day(d);
                if let Some(i) = idx {
                    day.oura.insert("resilience_level".into(), (i + 1) as f64);
                }
                day.oura.extend(subs);
            }
            Kind::DailySpo2 => {
                let avg = json_cell(&r, "spo2percentage")
                    .and_then(|v| v["average"].as_f64())
                    .or_else(|| num(&r, &["spo2percentage", "averagespo2"]));
                let bdi = num(&r, &["breathingdisturbanceindex"]);
                let day = self.day(d);
                if let Some(a) = avg.filter(|a| *a > 50.0) {
                    day.oura.insert("spo2".into(), a);
                }
                if let Some(b) = bdi {
                    day.bdi = Some(b);
                    day.oura.insert("bdi".into(), b);
                }
            }
            Kind::Vo2Max => {
                if let Some(v) =
                    num(&r, &["vo2max", "vo2maxvalue"]).filter(|v| (10.0..=90.0).contains(v))
                {
                    self.day(d).oura.insert("vo2max".into(), v);
                }
            }
            Kind::CardioAge => {
                if let Some(v) = num(&r, &["vascularage", "vascular_age"]).filter(|v| (15.0..=100.0).contains(v)) {
                    self.day(d).oura.insert("vascular_age".into(), v);
                }
            }
            Kind::Workout => {
                let tz = self.tz_hours;
                let unix = |k: &[&str]| -> Option<i64> {
                    let (naive, off) = parse_ts(cell(&r, k)?)?;
                    Some((naive - off.unwrap_or(tz * 3600.0)) as i64)
                };
                if let (Some(s), Some(e)) = (
                    unix(&["startdatetime", "start"]),
                    unix(&["enddatetime", "end"]),
                ) {
                    if e > s {
                        self.workouts.push(journal::Workout {
                            id: 0,
                            start_unix: s,
                            end_unix: e,
                            kind: cell(&r, &["activity", "label"])
                                .unwrap_or("workout")
                                .replace('_', " "),
                            intensity: cell(&r, &["intensity"]).unwrap_or("").to_string(),
                            avg_hr: None,
                            max_hr: None,
                            kcal: num(&r, &["calories"]),
                            hr: vec![],
                            note: "Imported from Oura".into(),
                            source: "oura".into(),
                        });
                    }
                }
            }
            Kind::Trends => self.add_trends(d, &r),
        }
    }

    fn add_trends(&mut self, d: i64, r: &Row) {
        self.scores(r, d, "sleep", &["sleepscore"], SLEEP_C);
        self.scores(r, d, "readiness", &["readinessscore"], READINESS_C);
        self.scores(r, d, "activity", &["activityscore"], ACTIVITY_C);
        let start = cell(r, &["bedtimestart"]).and_then(parse_ts).map(|t| t.0);
        let end = cell(r, &["bedtimeend"]).and_then(parse_ts).map(|t| t.0);
        let day = self.day(d);
        day.sleep_score = day.oura.get("sleep").copied();
        day.readiness_score = day.oura.get("readiness").copied();
        // raw values: units vary between exports, so they are scaled in `finish`
        let raw = |k: &[&str]| num(r, k);
        day.total_sleep_min = raw(&["totalsleepduration"]);
        day.rem_min = raw(&["remsleepduration"]);
        day.deep_min = raw(&["deepsleepduration"]);
        day.light_min = raw(&["lightsleepduration"]);
        day.efficiency = raw(&["sleepefficiency"]);
        day.latency_min = raw(&["sleeplatency"]);
        day.awake_min = raw(&["awaketime"]);
        day.in_bed_min = raw(&["totalbedtime"]);
        day.lowest_hr = raw(&["lowestrestingheartrate", "lowestheartrate"]);
        day.avg_hrv = raw(&["averagehrv"]);
        day.temp_dev = raw(&["temperaturedeviationc", "temperaturedeviation"]);
        day.steps = raw(&["steps"]);
        day.active_kcal = raw(&["activityburn", "activecalories"]);
        day.target_kcal = raw(&["targetcalories"]);
        day.inactive_min = raw(&["inactivetime"]);
        day.long_inactive = raw(&["longperiodsofinactivity", "inactivityalerts"]);
        day.medium_min = raw(&["mediumactivitytime"]);
        day.high_min = raw(&["highactivitytime"]);
        if let (Some(s), Some(e)) = (start, end) {
            if e > s && day.in_bed_min.is_none() {
                day.in_bed_min = Some((e - s) / 60.0);
            }
        }
        day.bed_start_h = start.map(|s| {
            let h = local_hour_of(s);
            if h < 12.0 {
                h + 24.0
            } else {
                h
            }
        });
        day.bed_end_h = end.map(local_hour_of);
    }

    fn finish(mut self, trends: bool) -> Parsed {
        // main sleep per wake day: the longest long_sleep (else the longest period)
        let periods = std::mem::take(&mut self.periods);
        for (d, mut ps) in periods {
            ps.sort_by(|a, b| {
                (b.1, b.0)
                    .partial_cmp(&(a.1, a.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let (_, _, r) = &ps[0];
            let min = |k: &[&str]| num(r, k).map(|s| s / 60.0);
            let start = cell(r, &["bedtimestart"]).and_then(parse_ts).map(|t| t.0);
            let end = cell(r, &["bedtimeend"]).and_then(parse_ts).map(|t| t.0);
            let hr = sample(r, "heartrate", 25.0);
            if let (Some(s), Some(e)) = (start, end) {
                let labels = {
                    let l30 = digits(cell(r, &["sleepphase30sec"]));
                    if !l30.is_empty() {
                        l30
                    } else {
                        digits(cell(r, &["sleepphase5min"]))
                            .iter()
                            .flat_map(|c| std::iter::repeat_n(*c, 10))
                            .collect()
                    }
                };
                let signals = NightSignals {
                    start: s,
                    end: e,
                    clock_start_h: local_hour_of(s),
                    hr: hr.clone(),
                    rmssd: sample(r, "hrv", 1.0),
                    movement: digits(cell(r, &["movement30sec"])),
                };
                if !labels.is_empty() && signals.rmssd.len() >= 6 {
                    self.nights.push((d, signals, labels));
                }
            }
            let temp = json_cell(r, "readiness").and_then(|v| v["temperature_deviation"].as_f64());
            let day = self.day(d);
            day.total_sleep_min = min(&["totalsleepduration"]);
            day.rem_min = min(&["remsleepduration"]);
            day.deep_min = min(&["deepsleepduration"]);
            day.light_min = min(&["lightsleepduration"]);
            day.latency_min = min(&["latency"]);
            day.awake_min = min(&["awaketime"]);
            day.in_bed_min = min(&["timeinbed"]).or(Some(ps[0].0));
            day.efficiency = num(r, &["efficiency"]);
            day.lowest_hr = num(r, &["lowestheartrate"]);
            day.avg_hrv = num(r, &["averagehrv"]);
            day.breath = num(r, &["averagebreath"]);
            if temp.is_some() {
                day.temp_dev = temp;
            }
            day.bed_start_h = start.map(|s| {
                let h = local_hour_of(s);
                if h < 12.0 {
                    h + 24.0
                } else {
                    h
                }
            });
            day.bed_end_h = end.map(local_hour_of);
            if let Some(e) = end {
                for (i, tol) in calib::RECOVERY_TOLS.iter().enumerate() {
                    day.recovery_h[i] = calib::recovery_hours(&hr, e, *tol);
                }
            }
        }
        for (d, head) in std::mem::take(&mut self.met_head) {
            if let Some(day) = self.days.get_mut(&d) {
                if day.met_15.is_empty() {
                    day.met_15 = vec![None; 96];
                }
                for (slot, m) in day.met_15.iter_mut().zip(head) {
                    if slot.is_none() {
                        *slot = m;
                    }
                }
            }
        }
        let mut days: Vec<Day> = self.days.into_values().collect();
        if trends {
            scale_trends_units(&mut days);
        }
        Parsed { days, workouts: self.workouts, files: self.files, nights: self.nights }
    }
}

/// Trends exports have shipped durations in seconds, minutes or hours; scale each
/// column to minutes from its median.
fn scale_trends_units(days: &mut [Day]) {
    type Get = fn(&mut Day) -> &mut Option<f64>;
    let cols: [(Get, f64, f64); 9] = [
        (|d| &mut d.total_sleep_min, 2000.0, 30.0),
        (|d| &mut d.rem_min, 600.0, 10.0),
        (|d| &mut d.deep_min, 600.0, 10.0),
        (|d| &mut d.light_min, 1200.0, 20.0),
        (|d| &mut d.latency_min, 120.0, 0.0),
        (|d| &mut d.awake_min, 300.0, 0.0),
        (|d| &mut d.in_bed_min, 2000.0, 30.0),
        (|d| &mut d.inactive_min, 2000.0, 30.0),
        (|d| &mut d.medium_min, 600.0, f64::INFINITY),
    ];
    for (get, sec_above, min_above) in cols {
        let vals: Vec<f64> = days.iter_mut().filter_map(|d| *get(d)).collect();
        let Some(m) = calib::median(&vals) else {
            continue;
        };
        let factor = if m > sec_above {
            1.0 / 60.0
        } else if m > min_above {
            1.0
        } else {
            60.0
        };
        for d in days.iter_mut() {
            if let Some(v) = get(d) {
                *v *= factor;
            }
        }
    }
    let highs: Vec<f64> = days.iter().filter_map(|d| d.high_min).collect();
    if calib::median(&highs).is_some_and(|m| m > 300.0) {
        for d in days.iter_mut() {
            d.high_min = d.high_min.map(|v| v / 60.0);
        }
    }
}

/// Parse everything readable at `path` into imported days + Oura workouts.
pub fn parse_export(path: &Path, tz_hours: f64) -> Result<Parsed, String> {
    let sources = read_sources(path)?;
    if sources.is_empty() {
        return Err(
            "No CSV files found. Pick the ZIP Oura emailed you (or a CSV from inside it).".into(),
        );
    }
    let groups: Vec<(String, Vec<Row>)> =
        sources.iter().map(|(name, text)| (name.clone(), rows_of(text))).collect();
    let parsed = parse_groups(groups, tz_hours)?;
    Ok(parsed)
}

/// The CSVs of an export as `(file name, rows)`.
pub fn export_groups(path: &Path) -> Result<Vec<(String, Vec<Row>)>, String> {
    Ok(read_sources(path)?
        .iter()
        .map(|(name, text)| (name.rsplit('/').next().unwrap_or(name).to_string(), rows_of(text)))
        .collect())
}

/// Normalise any `(name, rows)` groups — CSV files from an export, or Oura API v2
/// collections (`daily_sleep`, `sleep`, …) — into days, nights and workouts.
pub fn parse_groups(groups: Vec<(String, Vec<Row>)>, tz_hours: f64) -> Result<Parsed, String> {
    let mut b = Builder {
        days: BTreeMap::new(),
        periods: BTreeMap::new(),
        workouts: vec![],
        files: vec![],
        tz_hours,
        nights: vec![],
        met_head: BTreeMap::new(),
    };
    let mut trends = false;
    let mut parsed: Vec<(Kind, String, Vec<Row>)> = Vec::new();
    for (name, rows) in &groups {
        let keys: Vec<String> = rows
            .first()
            .map(|r| r.keys().cloned().collect())
            .unwrap_or_default();
        let file = if name.contains('.') { name.clone() } else { format!("{name}.csv") };
        if let Some(k) = kind_of(&file, &keys) {
            parsed.push((k, name.rsplit('/').next().unwrap_or(name).to_string(), rows.clone()));
        }
    }
    if parsed.is_empty() {
        let names: Vec<&str> = groups
            .iter()
            .map(|s| s.0.rsplit('/').next().unwrap_or(&s.0))
            .take(8)
            .collect();
        return Err(format!(
            "None of these files are Oura daily data: {}",
            names.join(", ")
        ));
    }
    for (k, name, rows) in parsed {
        trends |= k == Kind::Trends;
        b.files
            .push(json!({ "file": name, "kind": format!("{k:?}"), "rows": rows.len() }));
        for r in rows {
            b.add(k, r);
        }
    }
    let mut parsed = b.finish(trends);
    parsed.days.retain(|d| {
        d.oura.len() + d.total_sleep_min.is_some() as usize + d.active_kcal.is_some() as usize > 0
    });
    Ok(parsed)
}

// ── storage ──────────────────────────────────────────────────────────────────

pub fn save_history(journal_path: &str, days: &[Day]) -> rusqlite::Result<()> {
    let mut c = journal::open(journal_path)?;
    let tx = c.transaction()?;
    tx.execute("DELETE FROM oura_history", [])?;
    {
        let mut st =
            tx.prepare("INSERT OR REPLACE INTO oura_history (day, json) VALUES (?1, ?2)")?;
        for d in days {
            st.execute(params![d.day, serde_json::to_string(d).unwrap_or_default()])?;
        }
    }
    tx.commit()
}

pub fn load_history(journal_path: &str) -> Vec<Day> {
    let Ok(c) = journal::open(journal_path) else {
        return vec![];
    };
    let Ok(mut st) = c.prepare("SELECT json FROM oura_history ORDER BY day") else {
        return vec![];
    };
    st.query_map([], |r| r.get::<_, String>(0))
        .map(|rows| {
            rows.flatten()
                .filter_map(|s| serde_json::from_str::<Day>(&s).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_nights(journal_path: &str, nights: &[(i64, NightSignals, Vec<u8>)]) -> rusqlite::Result<()> {
    let mut c = journal::open(journal_path)?;
    let tx = c.transaction()?;
    tx.execute("DELETE FROM oura_nights", [])?;
    {
        let mut st = tx.prepare("INSERT OR REPLACE INTO oura_nights (day, json) VALUES (?1, ?2)")?;
        for (d, s, l) in nights {
            let labels: String = l.iter().map(|c| char::from(b'0' + c)).collect();
            st.execute(params![d, json!({ "s": s, "l": labels }).to_string()])?;
        }
    }
    tx.commit()
}

pub fn load_nights(journal_path: &str) -> Vec<(NightSignals, Vec<u8>)> {
    let Ok(c) = journal::open(journal_path) else { return vec![] };
    let Ok(mut st) = c.prepare("SELECT json FROM oura_nights ORDER BY day") else { return vec![] };
    st.query_map([], |r| r.get::<_, String>(0))
        .map(|rows| {
            rows.flatten()
                .filter_map(|s| {
                    let v: Value = serde_json::from_str(&s).ok()?;
                    let sig: NightSignals = serde_json::from_value(v["s"].clone()).ok()?;
                    Some((sig, digits(v["l"].as_str())))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Every stored night with its date: (day, signals, Oura's stages).
pub fn load_nights_by_day(journal_path: &str) -> Vec<(i64, NightSignals, Vec<u8>)> {
    let Ok(c) = journal::open(journal_path) else { return vec![] };
    let Ok(mut st) = c.prepare("SELECT day, json FROM oura_nights ORDER BY day") else { return vec![] };
    st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map(|rows| {
            rows.flatten()
                .filter_map(|(day, s)| {
                    let v: Value = serde_json::from_str(&s).ok()?;
                    let sig: NightSignals = serde_json::from_value(v["s"].clone()).ok()?;
                    Some((day, sig, digits(v["l"].as_str())))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One imported night's signals + Oura's stages.
pub fn load_night(journal_path: &str, day: i64) -> Option<(NightSignals, Vec<u8>)> {
    let c = journal::open(journal_path).ok()?;
    let s: String = c.query_row("SELECT json FROM oura_nights WHERE day = ?1", [day], |r| r.get(0)).ok()?;
    let v: Value = serde_json::from_str(&s).ok()?;
    Some((serde_json::from_value(v["s"].clone()).ok()?, digits(v["l"].as_str())))
}

/// The personal staging model, if one was trained.
pub fn load_staging(journal_path: &str) -> Option<staging::StagingModel> {
    journal::get_setting(journal_path, "staging_model").and_then(|s| serde_json::from_str(&s).ok())
}

/// (Re)train the personal staging model from the stored nights.
pub fn retrain_staging(journal_path: &str) -> Option<staging::StagingMetrics> {
    let nights = load_nights(journal_path);
    match staging::train(&nights) {
        Some(m) => {
            let _ = journal::set_setting(journal_path, "staging_model", &serde_json::to_string(&m).unwrap_or_default());
            Some(m.metrics)
        }
        None => {
            if let Ok(c) = journal::open(journal_path) {
                let _ = c.execute("DELETE FROM settings WHERE key = 'staging_model'", []);
            }
            None
        }
    }
}

pub fn load_calibration(journal_path: &str) -> Calibration {
    journal::get_setting(journal_path, "calibration")
        .map(|s| Calibration::from_json(&s))
        .unwrap_or_default()
}

pub fn clear(journal_path: &str) -> rusqlite::Result<()> {
    let c = journal::open(journal_path)?;
    c.execute("DELETE FROM oura_history", [])?;
    c.execute("DELETE FROM oura_nights", [])?;
    c.execute(
        "DELETE FROM settings WHERE key IN ('calibration', 'oura_import', 'staging_model')",
        [],
    )?;
    c.execute("DELETE FROM workouts WHERE source = 'oura'", [])?;
    Ok(())
}

/// Nightly sleep need by age (AASM / Oura: 7–9 h for adults).
pub fn sleep_need_h(age: f64) -> f64 {
    if age < 18.0 {
        9.0
    } else if age >= 65.0 {
        7.5
    } else {
        8.0
    }
}

/// Re-fit the calibration from the stored history (after a profile change, say).
pub fn recalibrate(journal_path: &str, weight_kg: f64, age: f64) -> Calibration {
    let history = load_history(journal_path);
    let cal = calib::fit(&history, weight_kg, sleep_need_h(age));
    let _ = journal::set_setting(
        journal_path,
        "calibration",
        &serde_json::to_string(&cal).unwrap_or_default(),
    );
    cal
}

/// Import an export: parse, store, add Oura workouts, calibrate. Returns the report.
pub fn import(
    journal_path: &str,
    file: &Path,
    weight_kg: f64,
    age: f64,
    tz_hours: f64,
    now_unix: f64,
) -> Result<Value, String> {
    let Parsed { days, workouts, files, nights } = parse_export(file, tz_hours)?;
    if days.is_empty() {
        return Err(
            "The files were read, but no days with scores or sleep data were found.".into(),
        );
    }
    save_history(journal_path, &days).map_err(|e| e.to_string())?;
    let existing = journal::workouts(journal_path).unwrap_or_default();
    let mut added = 0;
    for w in &workouts {
        if !existing
            .iter()
            .any(|e| (e.start_unix - w.start_unix).abs() < 120)
        {
            if journal::save_workout(journal_path, w).is_ok() {
                added += 1;
            }
        }
    }
    let cal = recalibrate(journal_path, weight_kg, age);
    save_nights(journal_path, &nights).map_err(|e| e.to_string())?;
    let staging_metrics = retrain_staging(journal_path);
    let count = |f: fn(&Day) -> bool| days.iter().filter(|d| f(d)).count();
    let summary = json!({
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
        "files": files,
    });
    let _ = journal::set_setting(journal_path, "oura_import", &summary.to_string());
    Ok(json!({ "import": summary, "calibration": cal.report(), "staging": staging_report(staging_metrics.as_ref()) }))
}

pub(crate) fn staging_report_of(m: Option<&staging::StagingMetrics>) -> Value {
    staging_report(m)
}

/// The calibration screen's data: last import + calibration report.
pub fn status(journal_path: &str) -> Value {
    let import = journal::get_setting(journal_path, "oura_import")
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);
    let staging = load_staging(journal_path);
    json!({
        "import": import,
        "calibration": load_calibration(journal_path).report(),
        "staging": staging_report(staging.as_ref().map(|m| &m.metrics)),
        "staging_used": staging.as_ref().is_some_and(|m| m.good()),
    })
}

fn staging_report(m: Option<&staging::StagingMetrics>) -> Value {
    let r2 = |x: f64| (x * 1000.0).round() / 1000.0;
    match m {
        Some(m) => json!({
            "available": true,
            "nights_train": m.nights_train, "nights_test": m.nights_test,
            "accuracy": r2(m.accuracy), "kappa": r2(m.kappa), "baseline_accuracy": r2(m.baseline_accuracy),
            "deep_mae": r2(m.deep_mae), "rem_mae": r2(m.rem_mae), "light_mae": r2(m.light_mae), "awake_mae": r2(m.awake_mae),
            "confusion": m.confusion, "hmm": m.hmm,
        }),
        None => json!({ "available": false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_handles_semicolons_quotes_and_json_cells() {
        let text = "\u{feff}id;contributors;day;score\n1;\"{\"\"deep_sleep\"\": 80, \"\"timing\"\": 55}\";2024-03-01;81\n2;;2024-03-02;\n";
        let (h, rows) = parse_csv(text);
        assert_eq!(h, vec!["id", "contributors", "day", "score"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1], "{\"deep_sleep\": 80, \"timing\": 55}");
        let r = &rows_of(text)[0];
        assert_eq!(contributor(r, "deep_sleep", &[]), Some(80.0));
        assert_eq!(num(r, &["score"]), Some(81.0));
    }

    #[test]
    fn comma_csv_with_trends_headers() {
        let text =
            "date,Sleep Score,Deep Sleep Score,Total Sleep Duration\n2023-05-01,77,64,25200\n";
        let r = &rows_of(text)[0];
        assert_eq!(contributor(r, "deep_sleep", &["deep sleep"]), Some(64.0));
        assert_eq!(num(r, &["totalsleepduration"]), Some(25200.0));
    }

    #[test]
    fn timestamps_with_offsets() {
        let (naive, off) = parse_ts("2024-01-02T23:41:30.000+02:00").unwrap();
        assert_eq!(off, Some(7200.0));
        assert!((local_hour_of(naive) - (23.0 + 41.5 / 60.0)).abs() < 1e-6);
        assert_eq!(parse_ts("2024-01-02T07:00:00Z").unwrap().1, Some(0.0));
        assert_eq!(parse_ts("2024-01-02 07:00:00").unwrap().1, None);
        assert_eq!(
            parse_ts("2024-01-02T07:00:00-05:30").unwrap().1,
            Some(-19800.0)
        );
    }

    #[test]
    fn kinds_from_file_names() {
        assert_eq!(
            kind_of("App Data/dailysleep.csv", &[]),
            Some(Kind::DailySleep)
        );
        assert_eq!(
            kind_of("dailyreadiness_2024-01-01_2024-12-31.csv", &[]),
            Some(Kind::DailyReadiness)
        );
        assert_eq!(kind_of("App Data/sleepmodel.csv", &[]), Some(Kind::Sleep));
        assert_eq!(kind_of("App Data/sleeptime.csv", &[]), None);
        assert_eq!(kind_of("x/heartrate.csv", &[]), None);
        assert_eq!(
            kind_of("oura_trends.csv", &["date".into(), "sleepscore".into()]),
            Some(Kind::Trends)
        );
    }
}
