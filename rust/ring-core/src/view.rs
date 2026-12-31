//! The app's view model: one JSON document the Android UI renders.
//!
//! Built on top of `oura_summary::build_summary` (the shared, tested open_health
//! "brain": nights, hypnograms, vitals, activity, sleep debt, symptom radar). This
//! module adds what the official app shows and the summary doesn't:
//!
//! * **Readiness** and **Activity** scores with Oura's contributor sets and the
//!   combiner weights open_oura recovered by calibration
//!   (`docs/algorithms/score-weights.md`), on transparent contributor curves.
//! * An **Oura-style Sleep score** (same 7 contributors / recovered weights).
//! * **Daytime stress**, **resilience**, bedtime guidance and detected activities,
//!   from minute-level MET and daytime heart beats.
//! * Journal data (tags, workouts, rest mode) joined onto each day.
//!
//! These are reconstructions, not Oura's exact numbers; every score carries its
//! contributors so the UI can show why.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use oura_summary::ring_time::RingClock;
use serde_json::{json, Value};

use crate::calib::{self, Day};
use crate::history;
use crate::journal;

// ── small helpers ────────────────────────────────────────────────────────────

/// Piecewise-linear interpolation through `pts` (sorted by x), clamped at both ends.
pub fn curve(x: f64, pts: &[(f64, f64)]) -> f64 {
    if pts.is_empty() || !x.is_finite() {
        return 0.0;
    }
    if x <= pts[0].0 {
        return pts[0].1;
    }
    for w in pts.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if x <= x1 {
            if (x1 - x0).abs() < f64::EPSILON {
                return y1;
            }
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
        }
    }
    pts[pts.len() - 1].1
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    Some(if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    })
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn local_day(unix: f64, tz: f64) -> i64 {
    ((unix + tz * 3600.0) / 86_400.0).floor() as i64
}

fn ymd_of_day(day: i64) -> String {
    let (y, m, d) = oura_summary::civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

fn day_of_ymd(ymd: &str) -> Option<i64> {
    let mut p = ymd.split('-');
    let y: i64 = p.next()?.parse().ok()?;
    let m: u32 = p.next()?.parse().ok()?;
    let d: u32 = p.next()?.parse().ok()?;
    Some(oura_summary::days_from_civil(y, m, d))
}

/// Local hours since local midnight of `unix`.
fn local_hour(unix: f64, tz: f64) -> f64 {
    let local = unix + tz * 3600.0;
    (local - (local / 86_400.0).floor() * 86_400.0) / 3600.0
}

fn label_score(score: f64, kind: &str) -> &'static str {
    match kind {
        "sleep" => {
            if score >= 85.0 {
                "Optimal"
            } else if score >= 70.0 {
                "Good"
            } else if score >= 60.0 {
                "Fair"
            } else {
                "Pay attention"
            }
        }
        _ => {
            if score >= 85.0 {
                "Optimal"
            } else if score >= 70.0 {
                "Good"
            } else {
                "Pay attention"
            }
        }
    }
}

/// One weighted contributor. `value` is numeric in a canonical unit (`unit`); the
/// app formats it for the user's locale/units.
#[derive(Clone, Debug)]
struct Contributor {
    key: &'static str,
    label: &'static str,
    weight: f64,
    score: Option<f64>,
    value: Option<f64>,
    unit: &'static str,
    note: String,
    /// scored on your calibrated curve (from your Oura history)
    calibrated: bool,
}

impl Contributor {
    fn new(key: &'static str, label: &'static str, weight: f64, unit: &'static str) -> Self {
        Self {
            key,
            label,
            weight,
            score: None,
            value: None,
            unit,
            note: String::new(),
            calibrated: false,
        }
    }
    fn set(mut self, score: Option<f64>, value: Option<f64>) -> Self {
        self.score = score.map(|s| s.clamp(0.0, 100.0).round());
        self.value = value;
        self
    }
    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }
    fn to_json(&self) -> Value {
        json!({
            "key": self.key,
            "label": self.label,
            "weight": self.weight,
            "score": self.score,
            "value": self.value.map(|v| (v * 100.0).round() / 100.0),
            "unit": self.unit,
            "note": self.note,
            "calibrated": self.calibrated,
        })
    }
}

/// `round(Σ wᵢ·cᵢ / Σ wᵢ)` over the contributors that have a score.
fn combine(cs: &[Contributor]) -> Option<f64> {
    let (num, den) = cs
        .iter()
        .filter_map(|c| c.score.map(|s| (s * c.weight, c.weight)))
        .fold((0.0, 0.0), |(n, d), (a, b)| (n + a, d + b));
    (den > 0.0).then(|| (num / den).round())
}

fn contributors_json(cs: &[Contributor]) -> Value {
    Value::Array(cs.iter().map(Contributor::to_json).collect())
}

// ── raw minute-level data pulled straight from the ring DB ───────────────────

/// Per-minute MET keyed by absolute local minute index (local unix / 60).
type MetMinutes = BTreeMap<i64, f64>;

/// Ring 5's raw pulse-waveform sampling rate (open_oura's measurement: about
/// 1,500 samples in a 10-second burst).
const CVA_FS: f64 = 140.0;

/// Daytime beats: `(unix, ibi_ms list)` per packet (good-quality beats only).
type BeatPackets = Vec<(f64, Vec<f64>)>;

fn clock_and_conn(db: &Path) -> Result<(RingClock, rusqlite::Connection), String> {
    let conn = rusqlite::Connection::open_with_flags(
        db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|e| e.to_string())?;
    let rows = crate::upstream::clock_rows(&conn)?;
    Ok((RingClock::from_events(&rows), conn))
}

fn plausible(unix: f64, now: f64) -> bool {
    unix.is_finite() && unix > 1_500_000_000.0 && unix < now + 3600.0
}

fn load_met_minutes(
    conn: &rusqlite::Connection,
    clock: &RingClock,
    tz: f64,
    now: f64,
    since_unix: f64,
) -> MetMinutes {
    let mut out = MetMinutes::new();
    let Ok(mut st) = conn.prepare(
        "SELECT ring_timestamp, captured_unix, decoded_json FROM events
         WHERE name = 'activity_information' AND decoded_json IS NOT NULL",
    ) else {
        return out;
    };
    let Ok(rows) = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return out;
    };
    for (ds, cu, js) in rows.flatten() {
        let t0 = clock.unix_s(ds, cu);
        if !plausible(t0, now) || t0 < since_unix {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&js) else {
            continue;
        };
        let Some(mets) = v["met"].as_array() else {
            continue;
        };
        // Same placement as oura-summary's activity aggregation: one sample a minute
        // forward from the packet stamp.
        for (i, m) in mets.iter().enumerate() {
            if let Some(met) = m.as_f64() {
                if (0.5..=25.0).contains(&met) {
                    let minute = ((t0 + i as f64 * 60.0 + tz * 3600.0) / 60.0).floor() as i64;
                    out.insert(minute, met);
                }
            }
        }
    }
    out
}

/// Daytime beats for stress: Ring 5's quality-gated green-LED IBIs, or — on rings
/// without that stream (Gen 3 / Ring 4) — the plausible beats of `ibi_and_amplitude`.
fn load_day_beats(
    conn: &rusqlite::Connection,
    clock: &RingClock,
    now: f64,
    since_unix: f64,
) -> BeatPackets {
    let green = load_beats_named(conn, clock, now, since_unix, "green_ibi_quality_event");
    if green.len() >= 50 {
        return green;
    }
    load_beats_named(conn, clock, now, since_unix, "ibi_and_amplitude_event")
}

fn load_beats_named(
    conn: &rusqlite::Connection,
    clock: &RingClock,
    now: f64,
    since_unix: f64,
    name: &str,
) -> BeatPackets {
    let mut out = BeatPackets::new();
    let Ok(mut st) = conn.prepare(
        "SELECT ring_timestamp, captured_unix, decoded_json FROM events
         WHERE name = ?1 AND decoded_json IS NOT NULL",
    ) else {
        return out;
    };
    let Ok(rows) = st.query_map([name], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return out;
    };
    for (ds, cu, js) in rows.flatten() {
        let t = clock.unix_s(ds, cu);
        if !plausible(t, now) || t < since_unix {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&js) else {
            continue;
        };
        let Some(ibi) = v["ibi_ms"].as_array() else {
            continue;
        };
        // green IBIs carry a per-beat quality flag (1 = good); amplitude IBIs don't
        let quality = v["quality"].as_array();
        let beats: Vec<f64> = ibi
            .iter()
            .enumerate()
            .filter(|(k, _)| {
                quality.map_or(true, |q| q.get(*k).and_then(|x| x.as_i64()) == Some(1))
            })
            .filter_map(|(_, i)| i.as_f64())
            .filter(|i| (300.0..=2000.0).contains(i))
            .collect();
        if beats.len() >= 3 {
            out.push((t, beats));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Finger temperature during the day (`temp_event`): `(unix, median °C)` per packet.
fn load_temps(
    conn: &rusqlite::Connection,
    clock: &RingClock,
    now: f64,
    since_unix: f64,
) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let Ok(mut st) = conn.prepare(
        "SELECT ring_timestamp, captured_unix, decoded_json FROM events
         WHERE name = 'temp_event' AND decoded_json IS NOT NULL",
    ) else {
        return out;
    };
    let Ok(rows) = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return out;
    };
    for (ds, cu, js) in rows.flatten() {
        let t = clock.unix_s(ds, cu);
        if !plausible(t, now) || t < since_unix {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&js) else {
            continue;
        };
        let temps: Vec<f64> = v["temps_c"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_f64())
                    .filter(|c| (20.0..=40.0).contains(c))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(m) = median(&temps) {
            out.push((t, m));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Ring-computed 5-minute heart rate and RMSSD (`hrv_event`): `(unix, bpm, ms)`.
/// Each packet's samples end at the packet's timestamp, 5 minutes apart.
fn load_hrv5(conn: &rusqlite::Connection, clock: &RingClock, now: f64, since_unix: f64) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    let Ok(mut st) = conn.prepare(
        "SELECT ring_timestamp, captured_unix, decoded_json FROM events
         WHERE name = 'hrv_event' AND decoded_json IS NOT NULL",
    ) else {
        return out;
    };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))) else {
        return out;
    };
    for (ds, cu, js) in rows.flatten() {
        let t = clock.unix_s(ds, cu);
        if !plausible(t, now) || t < since_unix {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&js) else { continue };
        let (Some(hr), Some(rm)) = (v["hr_bpm"].as_array(), v["rmssd_ms"].as_array()) else { continue };
        let n = hr.len().min(rm.len());
        for i in 0..n {
            let (Some(h), Some(r)) = (hr[i].as_f64(), rm[i].as_f64()) else { continue };
            if (30.0..=200.0).contains(&h) && (1.0..=300.0).contains(&r) {
                out.push((t - (n - 1 - i) as f64 * 300.0, h, r));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Times of the ring's `real_step` gait packets (Oura's Real Steps input; recorded
/// when the REAL_STEPS feature is on). Used only as a count per hour/day.
/// Overnight blood oxygen `(unix, percent)` from Ring 5's `spo2_r_pi_event` R-ratios
/// (same conversion as oura-summary). Samples in one event are spread over the gap
/// to the next event, at most a minute.
fn load_spo2(conn: &rusqlite::Connection, clock: &RingClock, now: f64, since_unix: f64) -> Vec<(f64, f64)> {
    let Ok(mut st) = conn.prepare(
        "SELECT ring_timestamp, captured_unix, decoded_json FROM events
         WHERE name = 'spo2_r_pi_event' AND decoded_json IS NOT NULL",
    ) else {
        return vec![];
    };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))) else {
        return vec![];
    };
    let mut ev: Vec<(f64, Vec<f64>)> = rows
        .flatten()
        .filter_map(|(ds, cu, js)| {
            let t = clock.unix_s(ds, cu);
            if !plausible(t, now) || t < since_unix {
                return None;
            }
            let v: Value = serde_json::from_str(&js).ok()?;
            let pcts: Vec<f64> = v["r"]
                .as_array()?
                .iter()
                .filter_map(|x| x.as_f64())
                .filter(|&x| x > 0.0)
                .map(|r| oura_analysis::ported::spo2::spo2_simple(r, 105.2, -5.1, -13.4).clamp(85.0, 100.0))
                .collect();
            (!pcts.is_empty()).then_some((t, pcts))
        })
        .collect();
    ev.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    for i in 0..ev.len() {
        let (t, ref p) = ev[i];
        let gap = ev.get(i + 1).map(|n| n.0 - t).filter(|g| *g > 0.0).unwrap_or(60.0).min(60.0);
        let step = gap / p.len() as f64;
        for (k, v) in p.iter().enumerate() {
            out.push((t + k as f64 * step, *v));
        }
    }
    out
}

/// Raw pulse-waveform records (`cva_raw_ppg_data`) as `(unix, body)`.
fn load_cva(conn: &rusqlite::Connection, clock: &RingClock, now: f64, since_unix: f64) -> Vec<(f64, Vec<u8>)> {
    let Ok(mut st) = conn.prepare("SELECT ring_timestamp, captured_unix, body FROM events WHERE name = 'cva_raw_ppg_data'") else {
        return vec![];
    };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Vec<u8>>(2)?))) else {
        return vec![];
    };
    rows.flatten()
        .map(|(ds, cu, body)| (clock.unix_s(ds, cu), body))
        .filter(|(t, _)| plausible(*t, now) && *t >= since_unix)
        .collect()
}

fn load_gait_times(conn: &rusqlite::Connection, clock: &RingClock, now: f64, since_unix: f64) -> Vec<f64> {
    let Ok(mut st) = conn.prepare(
        "SELECT ring_timestamp, captured_unix FROM events WHERE name = 'real_step_event_feature_1'",
    ) else {
        return vec![];
    };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) else { return vec![] };
    let mut out: Vec<f64> = rows
        .flatten()
        .map(|(ds, cu)| clock.unix_s(ds, cu))
        .filter(|t| plausible(*t, now) && *t >= since_unix)
        .collect();
    out.sort_by(|a, b| a.total_cmp(b));
    out
}

/// Ring motion per 30-second epoch: `motion_period` levels (0–3), else
/// `motion_event` motion-seconds. `(epoch start unix, amount)`.
fn load_motion30(conn: &rusqlite::Connection, clock: &RingClock, now: f64, since_unix: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for (name, levels) in [("motion_period", true), ("motion_event", false)] {
        let Ok(mut st) = conn.prepare(
            "SELECT ring_timestamp, captured_unix, decoded_json FROM events
             WHERE name = ?1 AND decoded_json IS NOT NULL",
        ) else {
            continue;
        };
        let Ok(rows) = st.query_map([name], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))) else {
            continue;
        };
        for (ds, cu, js) in rows.flatten() {
            let t = clock.unix_s(ds, cu);
            if !plausible(t, now) || t < since_unix {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&js) else { continue };
            if levels {
                if let Some(l) = v["motion_levels"].as_array() {
                    let n = l.len();
                    for (i, x) in l.iter().enumerate() {
                        if let Some(x) = x.as_f64() {
                            out.push((t - (n - i) as f64 * 30.0, x));
                        }
                    }
                }
            } else if let Some(m) = v["motion_seconds"].as_f64() {
                out.push((t, m));
            }
        }
        if !out.is_empty() {
            break; // motion_period is the finer stream; use motion_event only without it
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Per-epoch motion amounts for a night (max within each 30 s; nearest within
/// 2.5 min otherwise; 0 with no data).
fn night_motion(m: &[(f64, f64)], start: f64, epochs: usize) -> Vec<f64> {
    let lo = m.partition_point(|p| p.0 < start - 150.0);
    let hi = m.partition_point(|p| p.0 < start + epochs as f64 * 30.0 + 150.0);
    let pts = &m[lo..hi];
    (0..epochs)
        .map(|k| {
            let (a, b) = (start + k as f64 * 30.0, start + (k + 1) as f64 * 30.0);
            let inside: Vec<f64> = pts.iter().filter(|p| p.0 >= a && p.0 < b).map(|p| p.1).collect();
            if let Some(mx) = inside.iter().copied().reduce(f64::max) {
                return mx;
            }
            pts.iter()
                .filter(|p| (p.0 - (a + 15.0)).abs() <= 150.0)
                .min_by(|x, y| (x.0 - a).abs().total_cmp(&(y.0 - a).abs()))
                .map(|p| p.1)
                .unwrap_or(0.0)
        })
        .collect()
}

/// Stage statistics from 30-second codes (1 deep, 2 light, 3 REM, 4 awake).
struct StageStats {
    deep: f64,
    light: f64,
    rem: f64,
    awake: f64,
    latency: f64,
    waso: f64,
    awakenings: f64,
}

fn stage_stats(codes: &[u8]) -> StageStats {
    let c = |x: u8| codes.iter().filter(|&&v| v == x).count() as f64 * 0.5;
    let onset = codes.iter().position(|&v| v != 4).unwrap_or(codes.len());
    let last_sleep = codes.iter().rposition(|&v| v != 4).unwrap_or(0);
    let mid = if onset <= last_sleep { &codes[onset..=last_sleep] } else { &[][..] };
    let waso = mid.iter().filter(|&&v| v == 4).count() as f64 * 0.5;
    let mut awakenings = 0.0;
    let mut run = 0;
    for &v in mid {
        if v == 4 {
            run += 1;
            if run == 2 {
                awakenings += 1.0; // a minute or more awake
            }
        } else {
            run = 0;
        }
    }
    StageStats { deep: c(1), light: c(2), rem: c(3), awake: c(4), latency: onset as f64 * 0.5, waso, awakenings }
}

fn stages_5min(codes: &[u8]) -> Vec<u8> {
    codes
        .chunks(10)
        .map(|b| {
            let mut n = [0usize; 5];
            for &c in b {
                n[(c as usize).min(4)] += 1;
            }
            (1..=4).max_by_key(|&c| n[c]).unwrap_or(2) as u8
        })
        .collect()
}

// ── nights ───────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
struct NightRec {
    idx: usize,
    wake_ymd: String,
    start_unix: f64,
    end_unix: f64,
    in_bed_min: f64,
    total_min: Option<f64>,
    deep_min: Option<f64>,
    light_min: Option<f64>,
    rem_min: Option<f64>,
    awake_min: Option<f64>,
    efficiency: Option<f64>,
    latency_min: Option<f64>,
    waso_min: Option<f64>,
    awakenings: Option<f64>,
    lowest_hr: Option<f64>,
    hrv: Option<f64>,
    skin_temp: Option<f64>,
    spo2: Option<f64>,
    breath: Option<f64>,
    avg_hr: Option<f64>,
    hr_t: Vec<(f64, f64)>,
    staged: bool,
    // filled later
    score: Option<f64>,
    temp_dev: Option<f64>,
    recovery_h: [Option<f64>; 4],
    /// stages from your personal model (trained on your Oura history), if used
    model_stages: Option<Vec<u8>>,
}

fn f(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

fn parse_nights(summary: &Value) -> Vec<NightRec> {
    let mut out = Vec::new();
    let Some(nights) = summary["nights"].as_array() else {
        return out;
    };
    for (idx, n) in nights.iter().enumerate() {
        let (Some(start), Some(end)) = (f(&n["start_unix"]), f(&n["end_unix"])) else {
            continue;
        };
        let Some(wake_ymd) = n["wake_ymd"].as_str() else {
            continue;
        };
        let in_bed_min = (end - start) / 60.0;
        if in_bed_min < 20.0 {
            continue;
        }
        let stages: Vec<i64> = n["stages_full"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
            .unwrap_or_default();
        let staged = n["staging_complete"].as_bool().unwrap_or(false) && !stages.is_empty();
        let count = |code: i64| stages.iter().filter(|&&c| c == code).count() as f64 * 0.5;
        let (deep, light, rem, awake) = if staged {
            (
                Some(count(1)),
                Some(count(2)),
                Some(count(3)),
                Some(count(4)),
            )
        } else {
            let pct = |k: &str| f(&n[k]).map(|p| p / 100.0 * in_bed_min);
            (
                pct("deep_pct"),
                pct("light_pct"),
                pct("rem_pct"),
                pct("wake_pct"),
            )
        };
        let m = &n["metrics"];
        let total = f(&m["asleep_min"]).or_else(|| match (deep, light, rem) {
            (Some(a), Some(b), Some(c)) => Some(a + b + c),
            _ => None,
        });
        let hr_t: Vec<(f64, f64)> = n["series_t"]["hr"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| Some((f(&p[0])?, f(&p[1])?)))
                    .filter(|(_, v)| *v > 25.0)
                    .collect()
            })
            .unwrap_or_default();
        let mut rec = NightRec {
            idx,
            wake_ymd: wake_ymd.to_string(),
            start_unix: start,
            end_unix: end,
            in_bed_min,
            total_min: total,
            deep_min: deep,
            light_min: light,
            rem_min: rem,
            awake_min: awake,
            efficiency: f(&n["efficiency"]).or_else(|| total.map(|t| t / in_bed_min * 100.0)),
            latency_min: f(&m["sol_min"]),
            waso_min: f(&m["waso_min"]),
            awakenings: f(&m["awakenings"]),
            lowest_hr: f(&n["rhr"]),
            hrv: f(&n["hrv_ms"]),
            skin_temp: f(&n["skin_temp"]),
            spo2: f(&n["spo2_mean"]),
            breath: f(&n["breath_rate"]),
            avg_hr: mean(&hr_t.iter().map(|p| p.1).collect::<Vec<_>>()),
            hr_t,
            staged,
            ..Default::default()
        };
        for (i, tol) in calib::RECOVERY_TOLS.iter().enumerate() {
            rec.recovery_h[i] = calib::recovery_hours(&rec.hr_t, end, *tol);
        }
        out.push(rec);
    }
    out.sort_by(|a, b| a.end_unix.total_cmp(&b.end_unix));
    out
}

// ── activity ─────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
struct ActivityDay {
    worn_min: f64,
    inactive_min: f64,
    low_min: f64,
    medium_min: f64,
    high_min: f64,
    long_inactive: u32,
    met_minutes: f64,
    met_15: Vec<Option<f64>>,
    steps: Option<f64>,
    active_kcal: Option<f64>,
    total_kcal: Option<f64>,
    distance_m: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
fn activity_days(
    met: &MetMinutes,
    sleep_windows: &[(f64, f64)],
    tz: f64,
    summary: &Value,
    weight_kg: f64,
    height_m: Option<f64>,
    cadence: &[f64],
    kcal_factor: f64,
    gait_per_day: &HashMap<i64, f64>,
    per_gait: f64,
) -> BTreeMap<i64, ActivityDay> {
    let asleep_local: Vec<(i64, i64)> = sleep_windows
        .iter()
        .map(|(s, e)| {
            (
                ((s + tz * 3600.0) / 60.0) as i64,
                ((e + tz * 3600.0) / 60.0) as i64,
            )
        })
        .collect();
    let is_asleep = |minute: i64| {
        asleep_local
            .iter()
            .any(|(s, e)| minute >= *s && minute < *e)
    };
    let mut days: BTreeMap<i64, ActivityDay> = BTreeMap::new();
    let mut run: HashMap<i64, (u32, u32)> = HashMap::new(); // day -> (current run, long runs)
    let mut last_minute: Option<i64> = None;
    let mut sums: HashMap<i64, ([f64; 96], [u32; 96])> = HashMap::new();
    let mut basis: HashMap<i64, Vec<f64>> = HashMap::new();
    let mut met_kcal: HashMap<i64, f64> = HashMap::new();
    for (&minute, &m) in met {
        let day = minute.div_euclid(1440);
        let mod_min = minute.rem_euclid(1440);
        let d = days.entry(day).or_default();
        let e = sums.entry(day).or_insert(([0.0; 96], [0; 96]));
        e.0[(mod_min / 15) as usize] += m;
        e.1[(mod_min / 15) as usize] += 1;
        calib::met_basis_add(
            basis
                .entry(day)
                .or_insert_with(|| vec![0.0; calib::MET_KNOTS.len()]),
            m,
        );
        *met_kcal.entry(day).or_insert(0.0) += (m - 1.0).max(0.0) / 60.0;
        let r = run.entry(day).or_insert((0, 0));
        if last_minute.is_none_or(|l| minute - l > 2) {
            r.0 = 0; // a data gap breaks an inactivity run
        }
        last_minute = Some(minute);
        if is_asleep(minute) {
            r.0 = 0;
            continue;
        }
        d.worn_min += 1.0;
        if m < 1.5 {
            d.inactive_min += 1.0;
            // long inactive periods only count during the day (08:00–22:00)
            if (480..1320).contains(&mod_min) {
                r.0 += 1;
                if r.0 == 60 {
                    r.1 += 1;
                }
            }
        } else {
            r.0 = 0;
            if m < 3.0 {
                d.low_min += 1.0;
            } else if m < 6.0 {
                d.medium_min += 1.0;
            } else {
                d.high_min += 1.0;
            }
            if m >= 3.0 {
                d.met_minutes += m;
            }
        }
    }
    // resting energy: the summary's (Schofield BMR from your profile)
    let bmr = median(
        &summary["activity_daily"]
            .as_object()
            .map(|o| {
                o.values()
                    .filter_map(|a| Some(f(&a["total_kcal"])? - f(&a["active_kcal"])?))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    let stride = height_m
        .filter(|h| (1.2..=2.3).contains(h))
        .map(|h| h * 0.415)
        .unwrap_or(0.762);
    for (day, d) in days.iter_mut() {
        d.long_inactive = run.get(day).map(|r| r.1).unwrap_or(0);
        if let Some((s, c)) = sums.get(day) {
            d.met_15 = (0..96)
                .map(|i| (c[i] > 0).then(|| round1(s[i] / c[i] as f64)))
                .collect();
        }
        let steps = basis.get(day).map(|b| {
            let s = calib::steps_from_basis(b, cadence) + per_gait * gait_per_day.get(day).copied().unwrap_or(0.0);
            (s / 10.0).round() * 10.0
        });
        let active = met_kcal.get(day).map(|k| k * weight_kg * kcal_factor);
        d.steps = steps;
        d.active_kcal = active;
        d.total_kcal = match (bmr, active) {
            (Some(b), Some(a)) => Some(b + a),
            _ => None,
        };
        d.distance_m = steps.map(|s| s * stride);
    }
    days
}

// ── stress ───────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
struct StressDay {
    stressed: f64,
    engaged: f64,
    relaxed: f64,
    restored: f64,
    /// 96 quarter-hours: null / "stressed" / "engaged" / "relaxed" / "restored"
    timeline: Vec<Option<&'static str>>,
}

impl StressDay {
    /// Oura's rule (white paper): the most prominent level labels the day if at
    /// least 25 % of the captured readings fall in it; an even split of stressed and
    /// restored is a normal day.
    fn summary(&self) -> &'static str {
        let total = self.stressed + self.engaged + self.relaxed + self.restored;
        if total < 60.0 {
            return "Normal";
        }
        let (s, r) = (self.stressed / total, self.restored / total);
        if (s - r).abs() < 0.05 {
            "Normal"
        } else if s >= 0.25 && s > r {
            "Stressful"
        } else if r >= 0.25 && r > s {
            "Restored"
        } else {
            "Normal"
        }
    }
}

fn rmssd(beats: &[f64]) -> Option<f64> {
    if beats.len() < 3 {
        return None;
    }
    let d: Vec<f64> = beats.windows(2).map(|w| (w[1] - w[0]).powi(2)).collect();
    Some((d.iter().sum::<f64>() / d.len() as f64).sqrt())
}

/// Robust z-score against `base` (median / scaled MAD with a floor).
fn robust_z(x: f64, base: &[f64], floor: f64) -> Option<f64> {
    let m = median(base)?;
    let dev: Vec<f64> = base.iter().map(|v| (v - m).abs()).collect();
    let mad = (median(&dev)? * 1.4826).max(floor);
    Some((x - m) / mad)
}

struct StressOut {
    days: BTreeMap<i64, StressDay>,
    available: bool,
    calibrated: bool,
    baseline_days: usize,
}

/// Daytime stress, following Oura's published design: 15-minute readings while
/// awake, worn and still; heart rate, HRV (RMSSD) and finger temperature compared
/// with your own rolling baseline (≥ 5 days, updated daily); Stressed / Restored
/// are significant deviations, Engaged / Relaxed the neutral band. With an Oura
/// history, the thresholds are set so your typical day matches the stressed /
/// restored minutes Oura used to report for you.
fn stress_days(
    beats: &BeatPackets,
    met: &MetMinutes,
    temps: &[(f64, f64)],
    sleep_windows: &[(f64, f64)],
    tz: f64,
    target: Option<&calib::StressTarget>,
) -> StressOut {
    let awake = |t: f64| {
        !sleep_windows
            .iter()
            .any(|(s, e)| t >= *s - 600.0 && t <= *e + 600.0)
    };
    let mut buckets: BTreeMap<i64, (Vec<f64>, Vec<f64>, Vec<f64>)> = BTreeMap::new();
    for (t, b) in beats {
        if !awake(*t) {
            continue;
        }
        let q = ((t + tz * 3600.0) / 900.0).floor() as i64;
        let e = buckets.entry(q).or_default();
        e.0.extend(b.iter().copied());
        if let Some(r) = rmssd(b) {
            e.1.push(r);
        }
    }
    for (t, c) in temps {
        let q = ((t + tz * 3600.0) / 900.0).floor() as i64;
        if let Some(e) = buckets.get_mut(&q) {
            e.2.push(*c);
        }
    }
    // (quarter, hr, ln rmssd, temp)
    let mut feats: Vec<(i64, f64, f64, Option<f64>)> = Vec::new();
    for (q, (b, r, tc)) in &buckets {
        let mets: Vec<f64> = (0..15)
            .filter_map(|i| met.get(&(q * 15 + i)).copied())
            .collect();
        if mean(&mets).is_some_and(|m| m > 1.8) {
            continue; // moving: not a stress reading
        }
        let (Some(ibi), Some(rm)) = (median(b), median(r)) else {
            continue;
        };
        if rm <= 0.0 {
            continue;
        }
        feats.push((*q, 60_000.0 / ibi, rm.ln(), median(tc)));
    }
    let mut out = StressOut {
        days: BTreeMap::new(),
        available: false,
        calibrated: false,
        baseline_days: 0,
    };
    if feats.len() < 40 {
        return out;
    }
    // per-day index values, against the previous 14 days (≥ 5 days of readings)
    let by_day: BTreeMap<i64, Vec<usize>> =
        feats
            .iter()
            .enumerate()
            .fold(BTreeMap::new(), |mut m, (i, x)| {
                m.entry(x.0.div_euclid(96)).or_insert_with(Vec::new).push(i);
                m
            });
    out.baseline_days = by_day.len();
    let mut indexed: BTreeMap<i64, Vec<(i64, f64)>> = BTreeMap::new();
    for (&day, idxs) in &by_day {
        let base: Vec<&(i64, f64, f64, Option<f64>)> = by_day
            .range(day - 14..day)
            .flat_map(|(_, v)| v.iter().map(|&i| &feats[i]))
            .collect();
        let base_days = by_day.range(day - 14..day).count();
        if base_days < 5 || base.len() < 40 {
            continue;
        }
        let hrs: Vec<f64> = base.iter().map(|x| x.1).collect();
        let rms: Vec<f64> = base.iter().map(|x| x.2).collect();
        let tcs: Vec<f64> = base.iter().filter_map(|x| x.3).collect();
        for &i in idxs {
            let (q, hr, rm, tc) = feats[i];
            let (Some(zh), Some(zr)) = (robust_z(hr, &hrs, 1.0), robust_z(rm, &rms, 0.05)) else {
                continue;
            };
            // cooler fingers (vasoconstriction) read as more stressed
            let zt = tc
                .filter(|_| tcs.len() >= 40)
                .and_then(|t| robust_z(t, &tcs, 0.1));
            let idx = match zt {
                Some(zt) => 0.45 * zh - 0.45 * zr - 0.10 * zt,
                None => 0.5 * zh - 0.5 * zr,
            };
            indexed.entry(day).or_default().push((q, idx));
        }
    }
    if indexed.is_empty() {
        return out;
    }
    out.available = true;
    // thresholds: ±0.9 (≈ the outer fifth of a normal day), or matched to your Oura history
    let (mut t_s, mut t_r) = (0.9, 0.9);
    if let Some(tg) = target {
        if indexed.len() >= 7 {
            let median_minutes = |t: f64, stressed: bool| -> f64 {
                let per_day: Vec<f64> = indexed
                    .values()
                    .map(|v| {
                        v.iter()
                            .filter(|(_, x)| if stressed { *x >= t } else { *x <= -t })
                            .count() as f64
                            * 15.0
                    })
                    .collect();
                median(&per_day).unwrap_or(0.0)
            };
            let solve = |want: f64, stressed: bool| -> f64 {
                let (mut lo, mut hi) = (0.2, 3.0);
                for _ in 0..30 {
                    let mid = (lo + hi) / 2.0;
                    if median_minutes(mid, stressed) > want {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                (lo + hi) / 2.0
            };
            t_s = solve(tg.stressed_min, true);
            t_r = solve(tg.restored_min, false);
            out.calibrated = true;
        }
    }
    for (day, v) in indexed {
        let d = out.days.entry(day).or_insert_with(|| StressDay {
            timeline: vec![None; 96],
            ..Default::default()
        });
        for (q, x) in v {
            let class = if x >= t_s {
                "stressed"
            } else if x <= -t_r {
                "restored"
            } else if x > 0.0 {
                "engaged"
            } else {
                "relaxed"
            };
            d.timeline[q.rem_euclid(96) as usize] = Some(class);
            match class {
                "stressed" => d.stressed += 15.0,
                "restored" => d.restored += 15.0,
                "engaged" => d.engaged += 15.0,
                _ => d.relaxed += 15.0,
            }
        }
    }
    out
}

// ── detected activities ──────────────────────────────────────────────────────

// ── scoring with (calibrated) contributor curves ─────────────────────────────

/// `(value, unit, note)` shown next to a contributor.
type Display = (Option<f64>, &'static str, String);

fn score_from(
    cal: &calib::Calibration,
    score: &str,
    feats: &calib::Feats,
    display: impl Fn(&str) -> Display,
) -> (Option<f64>, Vec<Contributor>, bool) {
    let mut cs = Vec::new();
    let mut any = cal.weights.get(score).is_some_and(|w| w.used);
    for s in calib::specs_for(score) {
        let (sub, used) = cal.sub(score, s.key, feats);
        any |= used;
        let (value, unit, note) = display(s.key);
        let mut c = Contributor::new(s.key, s.label, cal.weight(score, s.key, s.weight), unit)
            .set(sub, value)
            .note(note);
        c.calibrated = used;
        cs.push(c);
    }
    (combine(&cs), cs, any)
}

/// The recovery-index feature calibration chose (default: stabilised within 2 bpm).
fn recovery_driver(cal: &calib::Calibration) -> usize {
    cal.contributors
        .get("readiness.recovery_index")
        .filter(|c| c.used)
        .and_then(|c| c.drivers.first())
        .and_then(|d| d.rsplit('_').next())
        .and_then(|t| t.parse::<f64>().ok())
        .and_then(|t| calib::RECOVERY_TOLS.iter().position(|x| *x == t))
        .unwrap_or(1)
}

fn training_driver(cal: &calib::Calibration) -> &'static str {
    match cal
        .contributors
        .get("activity.training_frequency")
        .filter(|c| c.used)
        .and_then(|c| c.drivers.first())
        .map(|s| s.as_str())
    {
        Some("train_days7_15") => "train_days7_15",
        Some("train_days7_45") => "train_days7_45",
        _ => "train_days7_30",
    }
}

fn local_bed_h(unix: f64, tz: f64) -> f64 {
    let h = local_hour(unix, tz);
    if h < 12.0 {
        h + 24.0
    } else {
        h
    }
}

// ── assembly ─────────────────────────────────────────────────────────────────

/// One date's day view, for browsing back to any date: the ring's data scored as
/// of that day if there is any, else the day from your imported Oura history (its
/// own scores, contributors and hypnogram).
pub fn day_detail(db: &Path, journal_path: &str, ymd: &str, tz: f64, real_now: f64) -> Value {
    let Some(day) = day_of_ymd(ymd) else { return json!({ "ymd": ymd, "empty": true }) };
    let today = local_day(real_now, tz);
    if day > today {
        return json!({ "ymd": ymd, "empty": true });
    }
    if db.exists() {
        let end = ((day + 1) * 86_400) as f64 - tz * 3600.0 - 1.0;
        let v = build_view(db, journal_path, &ViewOptions { tz_hours: tz, now_unix: end.min(real_now), max_days: 1 });
        if let Some(d) = v["days"].get(0).filter(|d| d["ymd"] == ymd && (!d["sleep"].is_null() || !d["activity"].is_null())) {
            let mut d = d.clone();
            d["is_today"] = json!(day == today);
            if let Some(a) = d.get_mut("activity").filter(|a| a.is_object()) {
                a["partial"] = json!(day == today);
            }
            d["source"] = json!("ring");
            return d;
        }
    }
    let history = history::load_history(journal_path);
    let Some(d) = history.iter().find(|d| d.day == day) else { return json!({ "ymd": ymd, "empty": true }) };
    let prev = history.iter().find(|p| p.day == day - 1);
    imported_day_json(d, prev, history::load_night(journal_path, day), journal_path, tz, ymd)
}

/// What a day screen needs besides the day itself (loaded once per view).
pub(crate) struct DayCtx {
    pub step_goal: f64,
    pub workouts: Vec<journal::Workout>,
    pub tags: Vec<Value>,
    /// (unix, bpm) heart-rate samples, when the source has them
    pub hr: Vec<(f64, f64)>,
}

impl DayCtx {
    pub(crate) fn load(journal_path: &str, hr: Vec<(f64, f64)>) -> Self {
        DayCtx {
            step_goal: journal::get_setting(journal_path, "step_goal").and_then(|s| s.parse().ok()).unwrap_or(8000.0),
            workouts: journal::workouts(journal_path).unwrap_or_default(),
            tags: journal::tags(journal_path).unwrap_or_default(),
            hr,
        }
    }
}

fn imported_day_json(d: &Day, prev: Option<&Day>, night: Option<(crate::staging::NightSignals, Vec<u8>)>, journal_path: &str, tz: f64, ymd: &str) -> Value {
    imported_day_ctx(d, prev, night, &DayCtx::load(journal_path, vec![]), tz, ymd)
}

/// A day from Oura's own numbers (an imported export, or your Oura account).
pub(crate) fn imported_day_ctx(d: &Day, prev: Option<&Day>, night: Option<(crate::staging::NightSignals, Vec<u8>)>, ctx: &DayCtx, tz: f64, ymd: &str) -> Value {
    let o = |k: &str| d.oura.get(k).copied();
    let contributors = |score: &str, val: &dyn Fn(&str) -> (Option<f64>, &'static str)| -> Value {
        Value::Array(
            calib::specs_for(score)
                .map(|s| {
                    let (v, unit) = val(s.key);
                    let mut c = Contributor::new(s.key, s.label, s.weight, unit).set(o(&format!("{score}.{}", s.key)), v);
                    c.calibrated = false;
                    c.to_json()
                })
                // only what Oura reports (its API has no nighttime-breathing contributor)
                .filter(|c| !(c["key"] == "nighttime_breathing" && c["score"].is_null()))
                .collect(),
        )
    };
    // naive local seconds → unix
    let to_unix = |t: f64| t - tz * 3600.0;
    let sleep = (d.total_sleep_min.is_some() || o("sleep").is_some()).then(|| {
        let (sig, labels) = night.clone().unzip();
        let labels = labels.unwrap_or_default();
        let st = (!labels.is_empty()).then(|| stage_stats(&labels));
        let hr: Vec<Value> = sig.as_ref().map(|s| s.hr.iter().map(|p| json!([to_unix(p.0), p.1])).collect()).unwrap_or_default();
        let hrv: Vec<Value> = sig.as_ref().map(|s| s.rmssd.iter().map(|p| json!([to_unix(p.0), p.1])).collect()).unwrap_or_default();
        let avg_hr = sig.as_ref().and_then(|s| mean(&s.hr.iter().map(|p| p.1).collect::<Vec<_>>()));
        json!({
            "score": o("sleep"),
            "label": o("sleep").map(|s| label_score(s, "sleep")),
            "calibrated": false,
            "contributors": contributors("sleep", &|k| match k {
                "total_sleep" => (d.total_sleep_min, "min"),
                "efficiency" => (d.efficiency, "pct"),
                "restfulness" => (st.as_ref().map(|s| s.waso), "min"),
                "rem_sleep" => (d.rem_min, "min"),
                "deep_sleep" => (d.deep_min, "min"),
                "latency" => (d.latency_min, "min"),
                _ => (d.bed_start_h.zip(d.in_bed_min).map(|(b, m)| (b + m / 120.0) % 24.0), "hour"),
            }),
            "start_unix": sig.as_ref().map(|s| to_unix(s.start)),
            "end_unix": sig.as_ref().map(|s| to_unix(s.end)),
            "in_bed_min": d.in_bed_min.map(f64::round),
            "total_min": d.total_sleep_min.map(f64::round),
            "total_with_naps_min": d.total_sleep_min.map(f64::round),
            "efficiency": d.efficiency.map(f64::round),
            "latency_min": d.latency_min.map(f64::round),
            "waso_min": st.as_ref().map(|s| s.waso.round()),
            "awakenings": st.as_ref().map(|s| s.awakenings),
            "deep_min": d.deep_min.map(f64::round),
            "light_min": d.light_min.map(f64::round),
            "rem_min": d.rem_min.map(f64::round),
            "awake_min": d.awake_min.map(f64::round),
            "lowest_hr": d.lowest_hr,
            "avg_hr": avg_hr.map(f64::round),
            "hrv": d.avg_hrv,
            "breath": d.breath.map(round1),
            "spo2": o("spo2").map(round1),
            "breathing_disturbance": o("bdi").map(round1),
            "skin_temp": null,
            "temp_dev": d.temp_dev,
            "recovery_h": d.recovery_h[1].map(round1),
            "staged": !labels.is_empty(),
            "staging_source": "oura",
            "stages_5min": stages_5min(&labels),
            "stages_30s": labels,
            "hr": hr,
            "hrv_series": hrv,
            "motion": [],
            "spo2_series": [],
            "autonomic": null,
            "metrics": {},
            "naps": [],
        })
    });
    let readiness = o("readiness").map(|r| {
        json!({
            "score": r,
            "label": label_score(r, "readiness"),
            "provisional": false,
            "calibrated": false,
            "rest_mode": false,
            "contributors": contributors("readiness", &|k| match k {
                "resting_heart_rate" => (d.lowest_hr, "bpm"),
                "previous_night" => (o("sleep"), "score"),
                "hrv_balance" => (d.avg_hrv, "ms"),
                "body_temperature" => (d.temp_dev, "c_delta"),
                "previous_day_activity" => (prev.and_then(|p| p.active_kcal), "kcal"),
                "recovery_index" => (d.recovery_h[1], "h"),
                _ => (None, ""),
            }),
        })
    });
    let step_goal = ctx.step_goal;
    let activity = (d.active_kcal.is_some() || o("activity").is_some()).then(|| {
        json!({
            "score": o("activity"),
            "label": o("activity").map(|s| label_score(s, "activity")),
            "calibrated": false,
            "rest_mode": false,
            "contributors": contributors("activity", &|k| match k {
                "stay_active" => (d.inactive_min, "min"),
                "move_every_hour" => (d.long_inactive, "count"),
                _ => (None, ""),
            }),
            "goal_kcal": d.target_kcal,
            "goal_pct": d.active_kcal.zip(d.target_kcal).map(|(a, g)| (a / g * 100.0).round()),
            "step_goal": step_goal,
            "steps": d.steps,
            "steps_calibrated": false,
            "active_kcal": d.active_kcal.map(f64::round),
            "total_kcal": d.total_kcal.map(f64::round),
            "distance_m": o("distance_m").or(d.steps.map(|s| s * 0.762)).map(f64::round),
            "inactive_min": d.inactive_min,
            "low_min": o("low_min").map(f64::round),
            "medium_min": d.medium_min,
            "high_min": d.high_min,
            "long_inactive": d.long_inactive,
            "worn_min": null,
            "met_15min": d.met_15,
            "partial": false,
        })
    });
    let stress = d.stressed_min.map(|s| {
        json!({
            "stressed_min": s, "restored_min": d.restored_min,
            "engaged_min": null, "relaxed_min": null,
            "summary": match o("stress_summary") { Some(x) if x >= 3.0 => "Stressful", Some(x) if x <= 1.0 => "Restored", _ => "Normal" },
            "summary_final": true,
            "timeline": vec![Value::Null; 96],
        })
    });
    let day_start = (d.day * 86_400) as f64 - tz * 3600.0;
    let day_end = day_start + 86_400.0;
    let workouts: Vec<Value> = ctx
        .workouts
        .iter()
        .filter(|w| (w.start_unix as f64) >= day_start && (w.start_unix as f64) < day_end)
        .map(|w| w.to_json())
        .collect();
    let tags: Vec<Value> = ctx
        .tags
        .iter()
        .filter(|t| t["unix"].as_f64().is_some_and(|u| u >= day_start && u < day_end))
        .cloned()
        .collect();
    json!({
        "ymd": ymd,
        "is_today": false,
        "source": "oura",
        "readiness": readiness,
        "sleep": sleep,
        "activity": activity,
        "stress": stress,
        "heart_hours": crate::cloud::heart_hours(&ctx.hr, d.day, tz),
        "workouts": workouts,
        "tags": tags,
    })
}

pub struct ViewOptions {
    pub tz_hours: f64,
    pub now_unix: f64,
    /// Days of history to include in `days` (newest first).
    pub max_days: usize,
}

pub fn build_view(db: &Path, journal_path: &str, opts: &ViewOptions) -> Value {
    match build_view_inner(db, journal_path, opts) {
        Ok(v) => v,
        Err(e) => json!({ "error": e, "has_data": false }),
    }
}

fn build_view_inner(db: &Path, journal_path: &str, opts: &ViewOptions) -> Result<Value, String> {
    let tz = opts.tz_hours;
    let now = opts.now_unix;
    let summary = oura_summary::build_summary(db, tz, &oura_summary::NoModelRunner)
        .map_err(|e| e.to_string())?;
    let (clock, conn) = clock_and_conn(db)?;
    let since = now - 120.0 * 86_400.0;
    let met = load_met_minutes(&conn, &clock, tz, now, since);
    let beats = load_day_beats(&conn, &clock, now, now - 45.0 * 86_400.0);
    let temps = load_temps(&conn, &clock, now, now - 45.0 * 86_400.0);
    let hrv5 = load_hrv5(&conn, &clock, now, since);
    let motion30 = load_motion30(&conn, &clock, now, since);
    let gait = load_gait_times(&conn, &clock, now, since);
    let spo2_samples = load_spo2(&conn, &clock, now, now - 45.0 * 86_400.0);
    let cva_records = load_cva(&conn, &clock, now, now - 60.0 * 86_400.0);
    // battery readings the app stores on each connection (the ring's own debug_data
    // battery log feeds the summary's history; merge both)
    let app_battery: Vec<(f64, f64)> = conn
        .prepare("SELECT captured_unix, value FROM readings WHERE kind = 'battery_percent' AND captured_unix > ?1 ORDER BY captured_unix")
        .and_then(|mut st| {
            st.query_map([now as i64 - 14 * 86_400], |r| Ok((r.get::<_, i64>(0)? as f64, r.get::<_, f64>(1)?)))
                .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    drop(conn);

    let cal = history::load_calibration(journal_path);
    let imported = history::load_history(journal_path);

    let profile = &summary["profile"];
    let weight = f(&profile["weight_kg"]).unwrap_or(75.0);
    let age = f(&profile["age"]).unwrap_or(40.0);
    let height = f(&profile["height_m"]);
    let female = profile["sex"]
        .as_str()
        .map(|s| s.eq_ignore_ascii_case("f"))
        .unwrap_or(false);
    let need_h = f(&summary["sleep_debt"]["need_h"]).unwrap_or_else(|| history::sleep_need_h(age));

    // journal
    let workouts = journal::workouts(journal_path).unwrap_or_default();
    let tags = journal::tags(journal_path).unwrap_or_default();
    let rests = journal::rest_periods(journal_path).unwrap_or_default();
    let dismissed = journal::dismissed(journal_path).unwrap_or_default();
    let user_goal: Option<f64> =
        journal::get_setting(journal_path, "activity_goal_kcal").and_then(|s| s.parse().ok());
    let base_goal = user_goal
        .or(cal.goal.as_ref().map(|g| (g.base / 10.0).round() * 10.0))
        .unwrap_or(450.0);
    let step_goal: f64 = journal::get_setting(journal_path, "step_goal")
        .and_then(|s| s.parse().ok())
        .unwrap_or(8000.0);
    let in_rest = |unix: f64| {
        rests
            .iter()
            .any(|(s, e)| unix >= *s as f64 && e.is_none_or(|e| unix < e as f64))
    };
    // Oura raises your target on high-readiness days and lowers it on low ones;
    // with an import, by exactly as much as it used to for you.
    let goal_for = |readiness: Option<f64>| -> f64 {
        let g = match (user_goal, &cal.goal) {
            (None, Some(g)) if g.n >= 14 => g.base + g.slope * (readiness.unwrap_or(75.0) - 75.0),
            _ => {
                let adj = match readiness {
                    Some(s) if s >= 85.0 => 1.15,
                    Some(s) if s < 70.0 => 0.75,
                    _ => 1.0,
                };
                base_goal * adj
            }
        };
        (g.clamp(100.0, 2000.0) / 10.0).round() * 10.0
    };

    // nights → main night per wake date, naps
    let mut nights = parse_nights(&summary);
    // Personal staging model (trained on your Oura hypnograms): restage each night
    // from the ring's own 5-minute HR/HRV and 30-second motion.
    let staging_pref = journal::get_setting(journal_path, "staging_source").unwrap_or_else(|| "auto".into());
    let staging_model = history::load_staging(journal_path).filter(|m| match staging_pref.as_str() {
        "ring" => false,
        "personal" => true,
        _ => m.good(),
    });
    if let Some(model) = &staging_model {
        let per_night: Vec<(usize, Vec<f64>)> = nights
            .iter()
            .enumerate()
            .filter(|(_, n)| n.in_bed_min >= 60.0)
            .map(|(i, n)| (i, night_motion(&motion30, n.start_unix, (n.in_bed_min * 2.0) as usize)))
            .collect();
        let all_motion: Vec<f64> = per_night.iter().flat_map(|(_, m)| m.iter().copied()).collect();
        for (i, motion) in per_night {
            let n = &nights[i];
            let lo = hrv5.partition_point(|p| p.0 < n.start_unix - 300.0);
            let hi = hrv5.partition_point(|p| p.0 <= n.end_unix + 300.0);
            let sig = crate::staging::NightSignals {
                start: n.start_unix,
                end: n.end_unix,
                clock_start_h: local_hour(n.start_unix, tz),
                hr: hrv5[lo..hi].iter().map(|p| (p.0, p.1)).collect(),
                rmssd: hrv5[lo..hi].iter().map(|p| (p.0, p.2)).collect(),
                movement: crate::staging::motion_classes(&motion, &all_motion, &model.movement_share),
            };
            if let Some(codes) = model.stage(&sig) {
                let st = stage_stats(&codes);
                let n = &mut nights[i];
                n.deep_min = Some(st.deep);
                n.light_min = Some(st.light);
                n.rem_min = Some(st.rem);
                n.awake_min = Some(st.awake);
                n.total_min = Some(st.deep + st.light + st.rem);
                n.efficiency = Some((st.deep + st.light + st.rem) / n.in_bed_min * 100.0);
                n.latency_min = Some(st.latency);
                n.waso_min = Some(st.waso);
                n.awakenings = Some(st.awakenings);
                n.staged = true;
                n.model_stages = Some(codes);
            }
        }
    }
    let mut by_wake: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, n) in nights.iter().enumerate() {
        by_wake.entry(n.wake_ymd.clone()).or_default().push(i);
    }
    let mut main_of: BTreeMap<String, usize> = BTreeMap::new();
    for (ymd, idxs) in &by_wake {
        if let Some(&best) = idxs
            .iter()
            .max_by(|&&a, &&b| nights[a].in_bed_min.total_cmp(&nights[b].in_bed_min))
        {
            if nights[best].in_bed_min >= 150.0 {
                main_of.insert(ymd.clone(), best);
            }
        }
    }
    let mains: Vec<usize> = main_of.values().copied().collect();
    let mut mains_sorted = mains.clone();
    mains_sorted.sort_by(|&a, &b| nights[a].end_unix.total_cmp(&nights[b].end_unix));
    // temperature deviation against your own prior nights
    for (k, &i) in mains_sorted.iter().enumerate() {
        let temps: Vec<f64> = mains_sorted[..k]
            .iter()
            .rev()
            .take(30)
            .filter_map(|&j| nights[j].skin_temp)
            .collect();
        nights[i].temp_dev = match (nights[i].skin_temp, median(&temps)) {
            (Some(t), Some(b)) if temps.len() >= 3 => Some(round1(t - b) + 0.0),
            _ => None,
        };
    }
    let main_by_day: BTreeMap<i64, usize> = main_of
        .iter()
        .filter_map(|(ymd, &i)| Some((day_of_ymd(ymd)?, i)))
        .collect();

    // nighttime breathing (last 45 nights with beats), scaled to your Oura history's
    // typical breathing disturbance index once there's enough of both
    let breath_nights: BTreeMap<i64, crate::breathing::NightBreathing> = main_by_day
        .iter()
        .filter(|(_, &i)| nights[i].end_unix > now - 45.0 * 86_400.0)
        .map(|(&d, &i)| (d, crate::breathing::night(&beats, &spo2_samples, nights[i].start_unix, nights[i].end_unix)))
        .collect();
    let app_raw: Vec<f64> = breath_nights.values().filter_map(|b| b.raw()).collect();
    let oura_bdi: Vec<f64> = imported
        .iter()
        .rev()
        .take(180)
        .filter_map(|d| d.oura.get("bdi").copied())
        .collect();
    let bdi_scale = crate::breathing::anchor(&app_raw, &oura_bdi);
    let bdi_of = |d: i64| breath_nights.get(&d).and_then(|b| b.raw()).map(|r| r * bdi_scale.unwrap_or(1.0));
    // blood oxygen: the ring's red/infrared ratio is turned into a percentage with a
    // generic calibration, so line your nightly average up with your Oura history's
    // (median difference over your first 14 nights here; needs 3 of them and 7 Oura
    // nights) — the same idea as the heart-rate and HRV bridge
    let spo2_shift = {
        let own: Vec<f64> = main_by_day.values().take(14).filter_map(|&i| nights[i].spo2).collect();
        let oura: Vec<f64> = imported.iter().rev().take(30).filter_map(|d| d.oura.get("spo2").copied()).collect();
        match (median(&own), median(&oura)) {
            (Some(a), Some(o)) if own.len() >= 3 && oura.len() >= 7 => Some((o - a).clamp(-6.0, 6.0)),
            _ => None,
        }
    };
    let spo2_of = |v: Option<f64>| v.map(|x| ((x + spo2_shift.unwrap_or(0.0)).min(100.0) * 10.0).round() / 10.0);

    // cardiovascular age from overnight pulse-shape bursts (needs the ring's cva_ppg
    // feature), lined up with your Oura history's cardiovascular age when there is one
    let cva_nights: BTreeMap<i64, (f64, usize)> = if cva_records.is_empty() {
        BTreeMap::new()
    } else {
        let bursts = crate::cva::bursts(&cva_records);
        main_by_day
            .iter()
            .filter_map(|(&d, &i)| {
                let (s0, e0) = (nights[i].start_unix, nights[i].end_unix);
                let mine: Vec<(f64, Vec<f64>)> = bursts.iter().filter(|(t, _)| *t >= s0 && *t <= e0).cloned().collect();
                crate::cva::night(&mine, CVA_FS).map(|r| (d, r))
            })
            .collect()
    };
    let cva_raw: Vec<(i64, f64)> = cva_nights.iter().map(|(d, (agi, _))| (*d, crate::cva::age_of(*agi))).collect();
    let oura_cva: Vec<(i64, f64)> = imported
        .iter()
        .filter_map(|d| d.oura.get("vascular_age").map(|v| (d.day, *v)))
        .collect();
    let cva_offset = crate::cva::anchor_offset(
        &cva_raw.iter().take(14).map(|x| x.1).collect::<Vec<_>>(),
        &oura_cva.iter().rev().take(12).map(|x| x.1).collect::<Vec<_>>(),
    );
    let cva_of = |d: i64| cva_offset.and_then(|off| cva_raw.iter().find(|x| x.0 == d).map(|x| x.1 + off));

    // activity + stress, by local calendar day
    let sleep_windows: Vec<(f64, f64)> =
        nights.iter().map(|n| (n.start_unix, n.end_unix)).collect();
    // steps: your phone's step counter (Health Connect) as the answer key, when it
    // beats the Oura-export / default cadence on held-out days
    let mut gait_per_day: HashMap<i64, f64> = HashMap::new();
    let mut gait_per_hour: HashMap<i64, f64> = HashMap::new();
    for t in &gait {
        let local = t + tz * 3600.0;
        *gait_per_day.entry((local / 86_400.0).floor() as i64).or_insert(0.0) += 1.0;
        *gait_per_hour.entry((local / 3600.0).floor() as i64).or_insert(0.0) += 1.0;
    }
    let base_cadence = cal.cadence();
    let phone_model = {
        let phone = journal::phone_steps(journal_path, since as i64);
        let hours: Vec<calib::PhoneHour> = phone
            .iter()
            .filter_map(|&(h, steps)| {
                let lh = ((h as f64 + tz * 3600.0) / 3600.0).floor() as i64;
                let mins: Vec<f64> = met.range(lh * 60..(lh + 1) * 60).map(|(_, m)| *m).collect();
                if mins.len() < 50 {
                    return None; // ring not worn most of that hour
                }
                let mut basis = vec![0.0; calib::MET_KNOTS.len()];
                for m in &mins {
                    calib::met_basis_add(&mut basis, *m);
                }
                Some(calib::PhoneHour { basis, gait: gait_per_hour.get(&lh).copied().unwrap_or(0.0), steps, day: lh.div_euclid(24) })
            })
            .collect();
        calib::fit_phone_steps(&hours, &base_cadence)
    };
    let (cadence, per_gait) = match &phone_model {
        Some(m) if m.used => (m.cadence.clone(), m.per_gait_packet),
        _ => (base_cadence, 0.0),
    };
    let act = activity_days(
        &met,
        &sleep_windows,
        tz,
        &summary,
        weight,
        height,
        &cadence,
        cal.kcal_factor(),
        &gait_per_day,
        per_gait,
    );
    let stress_out = stress_days(
        &beats,
        &met,
        &temps,
        &sleep_windows,
        tz,
        cal.stress.as_ref(),
    );
    let stress = &stress_out.days;

    // one Day record per date: this app's measurements, preceded by your imported
    // Oura history (which matures every baseline from the first night)
    let staged_deep: Vec<f64> = mains
        .iter()
        .filter(|&&i| nights[i].staged && nights[i].model_stages.is_none())
        .filter_map(|&i| nights[i].deep_min)
        .collect();
    let staged_rem: Vec<f64> = mains
        .iter()
        .filter(|&&i| nights[i].staged && nights[i].model_stages.is_none())
        .filter_map(|&i| nights[i].rem_min)
        .collect();
    let aligned = |x: Option<f64>, ours: &[f64], deep: bool| -> Option<f64> {
        let x = x?;
        Some(match &cal.staging {
            Some(s) => calib::align(x, ours, if deep { &s.deep } else { &s.rem }),
            None => x,
        })
    };
    let mut own: BTreeMap<i64, Day> = BTreeMap::new();
    for (&day, &i) in &main_by_day {
        let n = &nights[i];
        let d = own.entry(day).or_insert_with(|| Day {
            day,
            ..Default::default()
        });
        d.total_sleep_min = n.total_min;
        d.efficiency = n.efficiency;
        d.in_bed_min = Some(n.in_bed_min);
        d.bed_start_h = Some(local_bed_h(n.start_unix, tz));
        d.bed_end_h = Some(local_hour(n.end_unix, tz));
        d.lowest_hr = n.lowest_hr;
        d.avg_hrv = n.hrv;
        d.temp_dev = n.temp_dev;
        d.breath = n.breath;
        d.recovery_h = n.recovery_h;
        if n.model_stages.is_some() {
            // already on Oura's scale: the model was trained on Oura's stages
            d.rem_min = n.rem_min;
            d.deep_min = n.deep_min;
            d.light_min = n.light_min;
            d.latency_min = n.latency_min;
            d.awake_min = n.awake_min;
            d.waso_min = n.waso_min;
            d.awakenings = n.awakenings;
        } else if n.staged {
            d.rem_min = aligned(n.rem_min, &staged_rem, false);
            d.deep_min = aligned(n.deep_min, &staged_deep, true);
            d.light_min = n.light_min;
            d.latency_min = n.latency_min;
            d.awake_min = n.awake_min;
            d.waso_min = n.waso_min;
            d.awakenings = n.awakenings;
        }
    }
    for (&day, a) in &act {
        let d = own.entry(day).or_insert_with(|| Day {
            day,
            ..Default::default()
        });
        d.active_kcal = a.active_kcal;
        d.steps = a.steps;
        d.inactive_min = Some(a.inactive_min);
        d.long_inactive = Some(a.long_inactive as f64);
        d.medium_min = Some(a.medium_min);
        d.high_min = Some(a.high_min);
        d.train_met_min = Some(a.met_minutes);
    }
    for (&day, s) in stress {
        let d = own.entry(day).or_insert_with(|| Day {
            day,
            ..Default::default()
        });
        d.stressed_min = Some(s.stressed);
        d.restored_min = Some(s.restored);
    }
    let first_own = own.keys().next().copied();
    // line this app's own nightly readings up with the Oura history they follow, so the
    // baselines (resting HR, HRV balance) don't read a change of method as a change in you
    let bridge = {
        let before: Vec<&Day> = imported
            .iter()
            .filter(|d| d.imported && first_own.is_none_or(|f0| d.day < f0))
            .collect();
        let mine: Vec<&Day> = own.values().collect();
        calib::Bridge::fit(&before, &mine)
    };
    for d in own.values_mut() {
        bridge.apply(d);
    }
    let mut all: BTreeMap<i64, Day> = imported
        .into_iter()
        .filter(|d| first_own.is_none_or(|f0| d.day < f0))
        .map(|d| (d.day, d))
        .collect();
    let imported_days: Vec<i64> = all.keys().copied().collect();
    all.extend(own);
    let mut days_vec: Vec<Day> = all.into_values().collect();
    let pos: HashMap<i64, usize> = days_vec
        .iter()
        .enumerate()
        .map(|(i, d)| (d.day, i))
        .collect();

    // sleep scores -------------------------------------------------------------
    let feats = calib::engineer(&days_vec, need_h);
    let mut sleep_scores: BTreeMap<i64, (Option<f64>, Vec<Contributor>, bool)> = BTreeMap::new();
    for (&day, &i) in &main_by_day {
        let fe = &feats[pos[&day]];
        let n = &nights[i];
        let d = &days_vec[pos[&day]];
        let oura_scale = |raw: Option<f64>, adj: Option<f64>| match (raw, adj) {
            (Some(r), Some(a)) if (a - r).abs() >= 5.0 => {
                format!("≈{} min on Oura's scale", a.round())
            }
            _ => String::new(),
        };
        let (score, mut cs, calibrated) = score_from(&cal, "sleep", fe, |k| match k {
            "total_sleep" => (n.total_min, "min", String::new()),
            "efficiency" => (n.efficiency, "pct", String::new()),
            "restfulness" => (
                n.waso_min,
                "min",
                n.awakenings
                    .map(|a| format!("{a:.0} awakenings"))
                    .unwrap_or_default(),
            ),
            "rem_sleep" => (n.rem_min, "min", oura_scale(n.rem_min, d.rem_min)),
            "deep_sleep" => (n.deep_min, "min", oura_scale(n.deep_min, d.deep_min)),
            "latency" => (n.latency_min, "min", String::new()),
            _ => (fe.get("mid_h").copied(), "hour", "midpoint".into()),
        });
        // without a hypnogram only duration / efficiency / timing are real
        let score = if n.staged {
            score
        } else {
            cs = cs
                .into_iter()
                .map(|c| {
                    if matches!(c.key, "total_sleep" | "timing" | "efficiency") {
                        c
                    } else {
                        c.set(None, None)
                    }
                })
                .collect();
            None
        };
        sleep_scores.insert(day, (score, cs, calibrated));
    }
    for (&day, (score, _, _)) in &sleep_scores {
        days_vec[pos[&day]].sleep_score = *score;
        nights[main_by_day[&day]].score = *score;
    }

    // readiness ---------------------------------------------------------------
    // Previous-day activity needs the previous day's goal, which depends on that
    // day's readiness: score once with neutral goals, set goals, score again.
    let rec_k = recovery_driver(&cal);
    for &day in act.keys() {
        days_vec[pos[&day]].target_kcal = Some(goal_for(None));
    }
    let mut readiness: BTreeMap<i64, (Option<f64>, Vec<Contributor>, bool, bool)> = BTreeMap::new();
    for _pass in 0..2 {
        let feats = calib::engineer(&days_vec, need_h);
        readiness.clear();
        for (&day, &i) in &main_by_day {
            let fe = &feats[pos[&day]];
            let n = &nights[i];
            let prior_nights = days_vec[..pos[&day]]
                .iter()
                .filter(|d| d.lowest_hr.is_some())
                .count();
            let g = |k: &str| fe.get(k).copied();
            let prev_kcal = pos.get(&(day - 1)).and_then(|&j| days_vec[j].active_kcal);
            let (score, cs, calibrated) = score_from(&cal, "readiness", fe, |k| match k {
                "resting_heart_rate" => (
                    n.lowest_hr,
                    "bpm",
                    g("rhr_delta")
                        .map(|d| format!("{:+.0} bpm vs your average", d))
                        .unwrap_or_default(),
                ),
                "previous_night" => (n.score, "score", String::new()),
                "hrv_balance" => (
                    n.hrv,
                    "ms",
                    g("hrv_bal_pct")
                        .map(|p| format!("2-week trend {:+.0}% vs 3 months", p))
                        .unwrap_or_default(),
                ),
                "body_temperature" => (n.temp_dev, "c_delta", String::new()),
                "sleep_balance" => (
                    g("sleep_bal_h").map(|h| h * 60.0),
                    "min",
                    "2-week average".into(),
                ),
                "previous_day_activity" => (prev_kcal, "kcal", String::new()),
                "recovery_index" => (
                    n.recovery_h[rec_k],
                    "h",
                    "after your heart rate stabilised".into(),
                ),
                "activity_balance" => (g("act_bal_ratio"), "ratio", "2 weeks vs 2 months".into()),
                "nighttime_breathing" => (g("bdi"), "per_h", "breathing disturbances".into()),
                _ => (
                    g("regularity_h").map(|h| h * 60.0),
                    "min",
                    "typical shift in bed/wake times".into(),
                ),
            });
            readiness.insert(day, (score, cs, prior_nights < 14, calibrated));
        }
        for (&day, (score, ..)) in &readiness {
            days_vec[pos[&day]].readiness_score = *score;
        }
        for &day in act.keys() {
            let r = readiness.get(&day).and_then(|r| r.0);
            days_vec[pos[&day]].target_kcal = Some(goal_for(r));
        }
    }

    // activity score ------------------------------------------------------------
    let feats = calib::engineer(&days_vec, need_h);
    let train_key = training_driver(&cal);
    let mut activity_scores: BTreeMap<i64, (Option<f64>, Vec<Contributor>, f64, bool)> =
        BTreeMap::new();
    for (&day, a) in &act {
        let mut fe = feats[pos[&day]].clone();
        if a.worn_min < 180.0 {
            fe.remove("inactive_h");
            fe.remove("long_inactive");
        }
        let goal = days_vec[pos[&day]].target_kcal.unwrap_or(base_goal);
        let g = |k: &str| fe.get(k).copied();
        let (score, cs, calibrated) = score_from(&cal, "activity", &fe, |k| match k {
            "stay_active" => (
                g("inactive_h").map(|h| h * 60.0),
                "min",
                "inactive time".into(),
            ),
            "move_every_hour" => (
                g("long_inactive"),
                "count",
                "hour-long inactive stretches".into(),
            ),
            "meet_daily_targets" => (g("target_days7"), "days7", String::new()),
            "training_frequency" => (g(train_key), "days7", String::new()),
            "training_volume" => (g("volume7"), "met_min", "past 7 days".into()),
            _ => (g("easy_days7"), "count", "easy days this week".into()),
        });
        let rest = in_rest(((day * 86_400) as f64) - tz * 3600.0 + 43_200.0);
        activity_scores.insert(day, (if rest { None } else { score }, cs, goal, calibrated));
    }

    // per-day hourly heart rate
    let mut hourly: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Ok(h) = oura_summary::hourly_hr::hourly_hr(db, tz, 0) {
        if let Some(hours) = h["hours"].as_array() {
            for hr in hours {
                if let Some(ymd) = hr["ymd"].as_str() {
                    hourly.entry(ymd.to_string()).or_default().push(json!({
                        "hour": hr["hour"], "low": hr["low"], "high": hr["high"],
                        "median": hr["median"], "count": hr["count"],
                    }));
                }
            }
        }
    }

    // the set of days to show
    let today = local_day(now, tz);
    let mut day_set: HashSet<i64> = act.keys().copied().collect();
    for ymd in by_wake.keys() {
        if let Some(d) = day_of_ymd(ymd) {
            day_set.insert(d);
        }
    }
    if !day_set.is_empty() {
        day_set.insert(today);
    }
    let mut all_days: Vec<i64> = day_set.into_iter().filter(|d| *d <= today).collect();
    all_days.sort();
    let sleep_total_by_day: HashMap<i64, f64> = by_wake
        .iter()
        .filter_map(|(ymd, idxs)| {
            let d = day_of_ymd(ymd)?;
            let total: f64 = idxs
                .iter()
                .filter_map(|&i| nights[i].total_min.or(Some(nights[i].in_bed_min * 0.9)))
                .sum();
            Some((d, total))
        })
        .collect();

    // assemble days, newest first
    let mut days_json = Vec::new();
    for &day in all_days.iter().rev().take(opts.max_days.max(1)) {
        let ymd = ymd_of_day(day);
        let detailed = today - day <= 45;
        let rest = in_rest(((day * 86_400) as f64) - tz * 3600.0 + 43_200.0);
        let sleep = main_by_day.get(&day).map(|&i| {
            let n = &nights[i];
            let src = &summary["nights"][n.idx];
            let (score, cs, calibrated) =
                sleep_scores
                    .get(&day)
                    .cloned()
                    .unwrap_or((None, vec![], false));
            let naps: Vec<Value> =
                by_wake
                    .get(&ymd)
                    .map(|idxs| {
                        idxs.iter()
                        .filter(|&&j| j != i)
                        .map(|&j| json!({
                            "start_unix": nights[j].start_unix, "end_unix": nights[j].end_unix,
                            "total_min": nights[j].total_min.map(f64::round),
                        }))
                        .collect()
                    })
                    .unwrap_or_default();
            let series = |k: &str| -> Value {
                if !detailed {
                    return json!([]);
                }
                src["series_t"][k].clone()
            };
            json!({
                "score": score,
                "label": score.map(|s| label_score(s, "sleep")),
                "calibrated": calibrated,
                "contributors": contributors_json(&cs),
                "start_unix": n.start_unix,
                "end_unix": n.end_unix,
                "in_bed_min": n.in_bed_min.round(),
                "total_min": n.total_min.map(f64::round),
                "total_with_naps_min": sleep_total_by_day.get(&day).map(|x| x.round()),
                "efficiency": n.efficiency.map(f64::round),
                "latency_min": n.latency_min.map(f64::round),
                "waso_min": n.waso_min.map(f64::round),
                "awakenings": n.awakenings,
                "deep_min": n.deep_min.map(f64::round),
                "light_min": n.light_min.map(f64::round),
                "rem_min": n.rem_min.map(f64::round),
                "awake_min": n.awake_min.map(f64::round),
                "lowest_hr": n.lowest_hr,
                "avg_hr": n.avg_hr.map(f64::round),
                "hrv": n.hrv,
                "breath": n.breath,
                "spo2": spo2_of(n.spo2),
                "breathing_disturbance": bdi_of(day).map(round1),
                "breathing": breath_nights.get(&day).map(|b| json!({
                    "surges_per_h": b.surges_per_h.map(round1),
                    "dips_per_h": b.dips_per_h.map(round1),
                    "low_spo2": b.low_spo2.map(f64::round),
                    "below90_min": b.below90_min,
                    "anchored": bdi_scale.is_some(),
                })),
                "skin_temp": n.skin_temp,
                "temp_dev": n.temp_dev,
                "recovery_h": n.recovery_h[rec_k].map(round1),
                "staged": n.staged,
                "staging_source": if n.model_stages.is_some() { json!("personal") } else { src["staging_source"].clone() },
                "stages_5min": match &n.model_stages { Some(c) => json!(stages_5min(c)), None => src["stages_5min"].clone() },
                "stages_30s": if !detailed { json!([]) } else if let Some(c) = &n.model_stages { json!(c) } else { src["stages_full"].clone() },
                "hr": series("hr"),
                "hrv_series": series("hrv"),
                "motion": series("motion"),
                "spo2_series": series("spo2"),
                "autonomic": src["autonomic"],
                "metrics": src["metrics"],
                "naps": naps,
            })
        });
        let readiness_json = readiness
            .get(&day)
            .map(|(score, cs, provisional, calibrated)| {
                json!({
                    "score": score,
                    "label": score.map(|s| label_score(s, "readiness")),
                    "provisional": provisional,
                    "calibrated": calibrated,
                    "rest_mode": rest,
                    "contributors": contributors_json(cs),
                })
            });
        let activity_json = act.get(&day).map(|a| {
            let (score, cs, goal, calibrated) =
                activity_scores
                    .get(&day)
                    .cloned()
                    .unwrap_or((None, vec![], base_goal, false));
            json!({
                "score": score,
                "label": score.map(|s| label_score(s, "activity")),
                "calibrated": calibrated,
                "rest_mode": rest,
                "contributors": contributors_json(&cs),
                "goal_kcal": goal,
                "goal_pct": a.active_kcal.map(|k| (k / goal * 100.0).round()),
                "step_goal": step_goal,
                "steps": a.steps.map(f64::round),
                "steps_calibrated": cal.steps.as_ref().is_some_and(|s| s.used) || phone_model.as_ref().is_some_and(|m| m.used),
                "active_kcal": a.active_kcal.map(f64::round),
                "total_kcal": a.total_kcal.map(f64::round),
                "distance_m": a.distance_m.map(f64::round),
                "inactive_min": a.inactive_min,
                "low_min": a.low_min,
                "medium_min": a.medium_min,
                "high_min": a.high_min,
                "long_inactive": a.long_inactive,
                "worn_min": a.worn_min,
                "met_15min": a.met_15,
                "partial": day == today,
            })
        });
        let stress_json = stress.get(&day).map(|s| {
            json!({
                "stressed_min": s.stressed, "engaged_min": s.engaged,
                "relaxed_min": s.relaxed, "restored_min": s.restored,
                "summary": s.summary(), "timeline": s.timeline,
                // Oura shows the day's label in the evening
                "summary_final": day < today || local_hour(now, tz) >= 18.0,
            })
        });
        let day_start = (day * 86_400) as f64 - tz * 3600.0;
        let day_end = day_start + 86_400.0;
        let day_workouts: Vec<Value> = workouts
            .iter()
            .filter(|w| (w.start_unix as f64) >= day_start && (w.start_unix as f64) < day_end)
            .map(|w| w.to_json())
            .collect();
        let day_tags: Vec<Value> = tags
            .iter()
            .filter(|t| {
                t["unix"]
                    .as_f64()
                    .is_some_and(|u| u >= day_start && u < day_end)
            })
            .cloned()
            .collect();
        days_json.push(json!({
            "ymd": ymd,
            "is_today": day == today,
            "readiness": readiness_json,
            "sleep": sleep,
            "activity": activity_json,
            "stress": stress_json,
            "heart_hours": hourly.get(&ymd).cloned().unwrap_or_default(),
            "workouts": day_workouts,
            "tags": day_tags,
        }));
    }

    let battery_now = crate::battery::attach(&mut days_json, tz, now);

    // trends (oldest → newest): your imported Oura history (last year), then this app
    let mut trends: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut push = |k: &'static str, ymd: &str, v: Option<f64>| {
        if let Some(v) = v.filter(|x| x.is_finite()) {
            trends
                .entry(k)
                .or_default()
                .push(json!([ymd, (v * 10.0).round() / 10.0]));
        }
    };
    for &day in imported_days.iter().filter(|d| **d > today - 365) {
        let d = &days_vec[pos[&day]];
        let ymd = ymd_of_day(day);
        let o = |k: &str| d.oura.get(k).copied();
        push("readiness", &ymd, o("readiness"));
        push("activity", &ymd, o("activity"));
        push("sleep", &ymd, o("sleep"));
        push("rhr", &ymd, d.lowest_hr);
        push("hrv", &ymd, d.avg_hrv);
        push("temp_dev", &ymd, d.temp_dev);
        push("breath", &ymd, d.breath);
        push("bdi", &ymd, o("bdi"));
        push("vascular_age", &ymd, o("vascular_age"));
        push("total_sleep_min", &ymd, d.total_sleep_min);
        push("deep_min", &ymd, d.deep_min);
        push("rem_min", &ymd, d.rem_min);
        push("efficiency", &ymd, d.efficiency);
        push("bedtime_h", &ymd, d.bed_start_h);
        push("steps", &ymd, d.steps);
        push("active_kcal", &ymd, d.active_kcal);
        push("inactive_min", &ymd, d.inactive_min);
        push("stressed_min", &ymd, d.stressed_min);
        push("restored_min", &ymd, d.restored_min);
    }
    for &day in &all_days {
        let ymd = ymd_of_day(day);
        push("readiness", &ymd, readiness.get(&day).and_then(|r| r.0));
        push(
            "activity",
            &ymd,
            activity_scores.get(&day).and_then(|a| a.0),
        );
        if let Some(&i) = main_by_day.get(&day) {
            let n = &nights[i];
            push("sleep", &ymd, n.score);
            push("rhr", &ymd, n.lowest_hr);
            push("hrv", &ymd, n.hrv);
            push("temp_dev", &ymd, n.temp_dev);
            push("spo2", &ymd, spo2_of(n.spo2));
            push("breath", &ymd, n.breath);
            push("bdi", &ymd, bdi_of(day));
            push("vascular_age", &ymd, cva_of(day));
            push(
                "total_sleep_min",
                &ymd,
                sleep_total_by_day.get(&day).copied(),
            );
            push("deep_min", &ymd, n.deep_min);
            push("rem_min", &ymd, n.rem_min);
            push("efficiency", &ymd, n.efficiency);
            push("bedtime_h", &ymd, Some(local_bed_h(n.start_unix, tz)));
        }
        if let Some(a) = act.get(&day) {
            push("steps", &ymd, a.steps);
            push("active_kcal", &ymd, a.active_kcal);
            push("inactive_min", &ymd, Some(a.inactive_min));
        }
        if let Some(s) = stress.get(&day) {
            push("stressed_min", &ymd, Some(s.stressed));
            push("restored_min", &ymd, Some(s.restored));
        }
    }

    // resilience (white paper: Sleep recovery, Daytime recovery, Stress; 14-day
    // recency-weighted; ≥ 5 days of each) ---------------------------------------
    let resilience = {
        let mut nightly: BTreeMap<i64, f64> = BTreeMap::new();
        for d in &days_vec {
            if d.imported {
                let v: Vec<f64> = [
                    "sleep",
                    "readiness.resting_heart_rate",
                    "readiness.hrv_balance",
                    "readiness.recovery_index",
                ]
                .iter()
                .filter_map(|k| d.oura.get(*k).copied())
                .collect();
                if v.len() >= 3 {
                    nightly.insert(d.day, mean(&v).unwrap_or(0.0));
                }
            }
        }
        for (&day, (_, cs, _, _)) in &readiness {
            let mut v: Vec<f64> = cs
                .iter()
                .filter(|c| {
                    matches!(
                        c.key,
                        "resting_heart_rate" | "hrv_balance" | "recovery_index"
                    )
                })
                .filter_map(|c| c.score)
                .collect();
            if let Some(s) = sleep_scores.get(&day).and_then(|s| s.0) {
                v.push(s);
            }
            if v.len() >= 3 {
                nightly.insert(day, mean(&v).unwrap_or(0.0));
            }
        }
        let fe = pos.get(&today).map(|&i| &feats[i]).or_else(|| feats.last());
        let sr_raw = calib::sleep_recovery_series(&nightly, today)
            .or_else(|| calib::sleep_recovery_series(&nightly, today - 1));
        let r14 = fe.and_then(|f| f.get("restored14w").copied());
        let s14 = fe.and_then(|f| f.get("stressed14w").copied());
        let model = cal.resilience.as_ref();
        let pick = |fitted: Option<&calib::Fitted>,
                    x: Option<f64>,
                    default: &dyn Fn(f64) -> f64|
         -> Option<f64> {
            let x = x?;
            Some(match fitted {
                Some(m) => m.curve.predict(&[x]),
                None => default(x).clamp(0.0, 100.0),
            })
        };
        let sr = pick(
            model.and_then(|m| m.sleep_recovery.as_ref()),
            sr_raw,
            &|x| x,
        );
        let dr = pick(model.and_then(|m| m.daytime_recovery.as_ref()), r14, &|x| {
            curve(
                x,
                &[(0.0, 20.0), (30.0, 50.0), (60.0, 75.0), (120.0, 100.0)],
            )
        });
        let sl = pick(model.and_then(|m| m.stress.as_ref()), s14, &|x| {
            curve(
                x,
                &[
                    (0.0, 100.0),
                    (60.0, 80.0),
                    (120.0, 60.0),
                    (240.0, 30.0),
                    (360.0, 10.0),
                ],
            )
        });
        let stress_days_14 = (today - 13..=today)
            .filter(|d| stress.contains_key(d))
            .count();
        match (sr, dr, sl) {
            (Some(sr), Some(dr), Some(sl)) if stress_days_14 >= 5 => {
                let (w, cuts) = model
                    .filter(|m| m.n >= 20)
                    .map(|m| (m.weights, m.cuts))
                    .unwrap_or(([0.45, 0.25, 0.30], [50.0, 63.0, 75.0, 85.0]));
                let combined = w[0] * sr + w[1] * dr + w[2] * sl;
                json!({
                    "available": true,
                    "level": calib::LEVELS[calib::level_of(combined, &cuts)],
                    "score": combined.round(),
                    "sleep_recovery": sr.round(), "daytime_recovery": dr.round(), "stress_load": sl.round(),
                    "days": stress_days_14,
                    "calibrated": model.is_some_and(|m| m.n >= 20),
                })
            }
            _ => json!({ "available": false, "days": stress_days_14 }),
        }
    };

    // VO₂max: anchored to your last Oura (or manually entered) value -------------
    let fitness = {
        let own_rhr: Vec<f64> = mains_sorted
            .iter()
            .rev()
            .take(14)
            .filter_map(|&i| nights[i].lowest_hr)
            .collect();
        let rhr_now = (own_rhr.len() >= 5).then(|| median(&own_rhr)).flatten();
        let hrmax_seen = workouts
            .iter()
            .filter_map(|w| w.max_hr)
            .filter(|h| (120.0..=220.0).contains(h))
            .fold(None, |m: Option<f64>, h| Some(m.map_or(h, |m| m.max(h))));
        let manual: Option<calib::Vo2Anchor> = journal::get_setting(journal_path, "vo2max_manual")
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| {
                let vo2 = f(&v["vo2"])?;
                let day = v["day"].as_i64()?;
                let near: Vec<f64> = days_vec
                    .iter()
                    .filter(|d| (d.day - day).abs() <= 14)
                    .filter_map(|d| d.lowest_hr)
                    .collect();
                Some(calib::Vo2Anchor {
                    vo2,
                    rhr: median(&near).unwrap_or(0.0),
                    day,
                })
            });
        let anchor = match (&manual, &cal.vo2) {
            (Some(m), Some(o)) => Some(if m.day >= o.day { m.clone() } else { o.clone() }),
            (Some(m), None) => Some(m.clone()),
            (None, o) => o.clone(),
        };
        let non_exercise = f(&summary["fitness"]["vo2max"]);
        let (vo2, method) = calib::vo2_estimate(
            age,
            female,
            rhr_now,
            hrmax_seen,
            non_exercise,
            anchor.as_ref().filter(|a| a.rhr > 30.0),
        );
        json!({
            "vo2max": vo2.map(|v| (v * 10.0).round() / 10.0),
            "method": method,
            "anchor": anchor.as_ref().map(|a| json!({ "vo2": a.vo2, "ymd": ymd_of_day(a.day), "manual": manual.as_ref().is_some_and(|m| m.day == a.day) })),
            "rhr_now": rhr_now,
            "age": age, "female": female,
        })
    };

    // every date with data, for the calendar: [ymd, readiness, sleep, "r" ring | "o" Oura]
    let calendar: Vec<Value> = days_vec
        .iter()
        .map(|d| {
            let (r, sl) = if d.imported {
                (d.oura.get("readiness").copied(), d.oura.get("sleep").copied())
            } else {
                (readiness.get(&d.day).and_then(|r| r.0), sleep_scores.get(&d.day).and_then(|s| s.0))
            };
            json!([ymd_of_day(d.day), r, sl, if d.imported { "o" } else { "r" }])
        })
        .collect();

    // bedtime guidance: when you sleep best
    let bedtime = {
        let recent: Vec<&NightRec> = mains_sorted.iter().rev().take(30).map(|&i| &nights[i]).filter(|n| n.score.is_some()).collect();
        if recent.len() >= 7 {
            let scores: Vec<f64> = recent.iter().filter_map(|n| n.score).collect();
            let med = median(&scores).unwrap_or(0.0);
            let starts: Vec<f64> = recent
                .iter()
                .filter(|n| n.score.unwrap_or(0.0) >= med)
                .map(|n| local_bed_h(n.start_unix, tz))
                .collect();
            median(&starts).map(|m| {
                json!({ "available": true, "window_start_h": (m - 0.25) % 24.0, "window_end_h": (m + 0.5) % 24.0, "nights": recent.len() })
            })
        } else {
            None
        }
    }
    .unwrap_or_else(|| json!({ "available": false }));

    // detected activities from the last 14 days that are not already logged
    let detected: Vec<Value> =
        {
            let own_rhr: Vec<f64> = mains_sorted
                .iter()
                .rev()
                .take(14)
                .filter_map(|&i| nights[i].lowest_hr)
                .collect();
            let rhr = (own_rhr.len() >= 3).then(|| median(&own_rhr)).flatten();
            let hrmax = workouts
                .iter()
                .filter_map(|w| w.max_hr)
                .filter(|h| (120.0..=220.0).contains(h))
                .fold(208.0 - 0.7 * age, f64::max);
            crate::detect::detect(
                &met,
                &crate::detect::minute_hr(&beats, tz),
                &crate::detect::minute_gait(&gait, tz),
                (today - 13) * 1440,
                tz,
                weight,
                cal.kcal_factor(),
                rhr,
                hrmax,
            )
        }
            .into_iter()
            .filter(|a| !a["key"].as_str().is_some_and(|k| dismissed.contains(k)))
            .filter(|a| {
                let (s, e) = (
                    a["start_unix"].as_f64().unwrap_or(0.0),
                    a["end_unix"].as_f64().unwrap_or(0.0),
                );
                !workouts
                    .iter()
                    .any(|w| (w.start_unix as f64) < e && (w.end_unix as f64) > s)
            })
            .collect();

    let rest_active = rests.iter().any(|(_, e)| e.is_none());
    let rest_since = rests.iter().find(|(_, e)| e.is_none()).map(|(s, _)| *s);
    let device = &summary["device"];
    let mut battery_history: Vec<(f64, f64)> = device["battery_history"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some((f(&p[0])?, f(&p[1])?)))
                .collect()
        })
        .unwrap_or_default();
    battery_history.extend(app_battery.iter().copied());
    battery_history.sort_by(|a, b| a.0.total_cmp(&b.0));
    battery_history.dedup_by(|a, b| (a.0 - b.0).abs() < 60.0);
    let (battery_pct, battery_at) = match (f(&device["battery_pct"]), app_battery.last()) {
        (_, Some(&(t, p))) => (Some(p), Some(t)),
        (Some(p), None) => (Some(p), None),
        _ => (None, None),
    };
    let cardio_age = {
        // shown only once lined up with an Oura value, and as a range: the method is
        // a population relation (r = 0.80), so a single number would overstate it
        let recent: Vec<f64> = cva_raw.iter().filter(|x| x.0 > today - 14).map(|x| x.1).collect();
        let latest_oura = oura_cva.last().map(|x| json!({ "day": x.0, "age": x.1 }));
        match (cva_offset, recent.len() >= 3) {
            (Some(off), true) => {
                let (mid, low, high) = crate::cva::range(&recent, off).unwrap_or_default();
                json!({
                    "available": true,
                    "source": "app",
                    "experimental": true,
                    "age": mid,
                    "low": low,
                    "high": high,
                    "nights": recent.len(),
                    "anchored": true,
                    "chronological": age.round(),
                    "oura_latest": latest_oura,
                })
            }
            (anchor, enough) => json!({
                "available": false,
                "source": "app",
                "experimental": true,
                "nights": recent.len(),
                "needed": 3,
                "waiting_for_oura": enough && anchor.is_none(),
                "recording": !cva_records.is_empty(),
                "chronological": age.round(),
                "oura_latest": latest_oura,
            }),
        }
    };
    Ok(json!({
        "has_data": !days_json.is_empty(),
        "generated_at": now,
        "tz_hours": tz,
        "digest": summary["digest"],
        "device": {
            "serial": device["serial"], "firmware": device["firmware"], "mac": device["mac"],
            "battery_pct": battery_pct, "battery_at_unix": battery_at,
            "battery_history": battery_history.iter().map(|(t, p)| json!([t, p])).collect::<Vec<_>>(),
            "synced": device["synced"], "synced_hm": device["synced_hm"], "fresh_hours": device["fresh_hours"],
            "days_of_data": device["days_of_data"], "measuring": device["measuring"],
            "streams": device["streams"], "insights": device["insights"], "total_events": device["total_events"],
        },
        "latest_hr": summary["vitals"]["hr"],
        "profile": summary["profile"],
        "goals": { "activity_kcal": base_goal, "steps": step_goal, "activity_kcal_auto": user_goal.is_none() && cal.goal.is_some() },
        "days": days_json,
        "body_battery": battery_now,
        "trends": trends,
        "calendar": calendar,
        "history": {
            "imported_days": imported_days.len(),
            "through_ymd": imported_days.last().map(|d| ymd_of_day(*d)),
        },
        "calibration": {
            "active": cal.days > 0,
            "days": cal.days,
            "sleep": cal.is_calibrated("sleep"),
            "readiness": cal.is_calibrated("readiness"),
            "activity": cal.is_calibrated("activity"),
            "steps": cal.steps.as_ref().is_some_and(|s| s.used),
            "stress": stress_out.calibrated,
            "staging": cal.staging.is_some() && staged_deep.len() >= 21,
            "personal_staging": staging_model.is_some(),
            "phone_steps": phone_model.as_ref().map(|m| json!({
                "used": m.used, "hours": m.hours, "days": m.days,
                "mape": (m.mape * 10.0).round() / 10.0, "base_mape": (m.base_mape * 10.0).round() / 10.0,
                "per_gait_packet": (m.per_gait_packet * 10.0).round() / 10.0,
            })),
            "gait_packets": gait.len(),
            "staging_preference": staging_pref,
            "bridge": {
                "nights": bridge.nights,
                "of": calib::BRIDGE_NIGHTS,
                "oura_nights": bridge.oura_nights,
                "lowest_hr": bridge.shift.get("lowest_hr"),
                "hrv_ratio": bridge.shift.get("avg_hrv"),
                "breath": bridge.shift.get("breath"),
            },
        },
        "sleep_debt": summary["sleep_debt"],
        "symptoms": summary["symptoms"],
        "cardio_age": cardio_age,
        "breathing_meta": {
            "app_nights": app_raw.len(),
            "anchored": bdi_scale.is_some(),
            "estimated": breath_nights.keys().any(|d| *d > today - 30),
        },
        "fitness": fitness,
        "resilience": resilience,
        "bedtime": bedtime,
        "stress_available": stress_out.available,
        "stress_baseline_days": stress_out.baseline_days,
        "detected_activities": detected,
        "rest_mode": { "active": rest_active, "since_unix": rest_since },
        "clock_warnings": summary["clock"]["warnings"],
        "undated_nights": summary["clock"]["undated_nights"].as_array().map(|a| a.len()).unwrap_or(0),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_interpolates_and_clamps() {
        let pts = [(0.0, 0.0), (10.0, 100.0)];
        assert_eq!(curve(-5.0, &pts), 0.0);
        assert_eq!(curve(5.0, &pts), 50.0);
        assert_eq!(curve(50.0, &pts), 100.0);
    }

    #[test]
    fn combine_renormalizes_missing_contributors() {
        let cs = vec![
            Contributor::new("a", "A", 30.0, "").set(Some(80.0), None),
            Contributor::new("b", "B", 10.0, "").set(None, None),
        ];
        assert_eq!(combine(&cs), Some(80.0));
    }

    #[test]
    fn rmssd_matches_definition() {
        assert_eq!(rmssd(&[1000.0, 1010.0, 1000.0]), Some(10.0));
        assert_eq!(rmssd(&[1000.0]), None);
    }
}
