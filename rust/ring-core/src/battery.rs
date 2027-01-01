//! Body battery: a 0–100 energy gauge that charges while you sleep (faster when the
//! night is calm: low heart rate, high HRV, deep sleep; less after a night with many
//! breathing disturbances, a raised temperature or fast breathing) and while you're
//! restored during the day, and drains with activity, stress and simply being awake.
//! Its settings can be refitted to your own energy check-ins ([`tune`]).
//!
//! Garmin made the idea popular (built on Firstbeat's HRV analysis); its formula
//! isn't public, so this one is the app's own. It runs as a pass over the finished
//! day JSON, so it reads the same fields in both modes:
//! * `sleep.start_unix` / `end_unix`, `sleep.hr` and `sleep.hrv_series`
//!   (`[unix, value]` points) and `sleep.stages_5min`;
//! * `activity.met_15min` (96 quarter-hours, local clock);
//! * `stress.timeline` (96 quarter-hours: stressed / engaged / relaxed / restored).
//!
//! The level carries over from day to day while the ring is worn. It only moves on
//! readings: with none there's no level, and after a long gap it starts again at the
//! next recorded sleep.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The gauge's settings. `Params::default()` is the built-in model; [`tune`] fits a
/// few of them to your own energy check-ins.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Params {
    /// Overnight charge per 5 minutes of typical sleep: a fixed part, so every hour of
    /// sleep counts (it tapers over the last 10 points)…
    pub sleep_lin: f64,
    /// …plus a part in proportion to the room left below 100, so a deeper hole refills
    /// faster (the sleep-debt term of the SAFTE fatigue model).
    pub sleep_rate: f64,
    /// Per awake quarter-hour with no stress reading (moving, or nothing measured).
    pub awake_drain: f64,
    /// Scales the stress drains and the restored charge below.
    pub stress: f64,
    /// Per MET-minute above 2.5 (light movement is part of the awake drain).
    pub activity: f64,
    /// How much a night's charge drops per breathing disturbance an hour above 5…
    pub breathing: f64,
    /// …per °C of body temperature above +0.1 from your usual…
    pub temp: f64,
    /// …and per breath a minute above your usual + 0.5.
    pub breath_rate: f64,
    /// How much the night's charge moves per bpm of heart rate in its first hours above
    /// your usual for those hours…
    #[serde(default = "default_recovery_hr")]
    pub recovery_hr: f64,
    /// …and per unit of ln(HRV / your usual) over the same hours.
    #[serde(default = "default_recovery_hrv")]
    pub recovery_hrv: f64,
}

fn default_recovery_hr() -> f64 {
    RECOVERY_HR
}
fn default_recovery_hrv() -> f64 {
    RECOVERY_HRV
}

impl Default for Params {
    fn default() -> Self {
        Params {
            sleep_lin: SLEEP_LIN,
            sleep_rate: SLEEP_RATE,
            awake_drain: 0.6,
            stress: 1.0,
            activity: 0.08,
            breathing: BREATHING,
            temp: TEMP,
            breath_rate: BREATH_RATE,
            recovery_hr: RECOVERY_HR,
            recovery_hrv: RECOVERY_HRV,
        }
    }
}

/// Checked on 22 days of Oura data (docs/ACCURACY.md). The built-in charge is all
/// "room left" (7½ hours of typical sleep takes you from 30 to about 85): a fixed part
/// that makes each hour count more matched Oura worse there, so it starts at 0 and
/// your check-ins decide. A night with 15 breathing disturbances an hour charges 12 %
/// less, +0.5 °C 16 % less, 2 breaths a minute faster than usual 12 % less.
const SLEEP_LIN: f64 = 0.0;
const SLEEP_RATE: f64 = 0.0171;
const BREATHING: f64 = 0.012;
const TEMP: f64 = 0.4;
const BREATH_RATE: f64 = 0.08;
/// The night's recovery, Polar-style: heart rate and HRV over the 4 hours from 30
/// minutes after you fall asleep, against the same hours of the 28 nights before. 6 bpm
/// above usual counts the night as 82 %, HRV 20 % below as 92 %; it stays within
/// 60–125 %. (Scoring each 5 minutes against the whole night's average instead made
/// early-night hours, when heart rate is always higher, count for almost nothing.)
const RECOVERY_HR: f64 = 0.03;
const RECOVERY_HRV: f64 = 0.35;
const RECOVERY_MIN: f64 = 0.6;
const RECOVERY_MAX: f64 = 1.25;
/// Per awake quarter-hour with a stress reading, at `stress` = 1: stressed costs 10 an
/// hour, engaged 3.2, relaxed 1.2, and restored gives back up to 3.2 (less as the gauge
/// fills). A desk day with Oura's typical 1½ stressed hours ends around 30–40.
const STRESSED_DRAIN: f64 = 2.5;
const ENGAGED_DRAIN: f64 = 0.8;
const RELAXED_DRAIN: f64 = 0.3;
const RESTORED_CHARGE: f64 = 0.8;
/// Where the gauge starts at bedtime when there's no earlier level (first night, or
/// after a gap): a typical evening. After 7½ hours of sleep it makes little difference:
/// starting at 20 or 50 wakes you about 6 points apart.
const BED_START: f64 = 35.0;
/// The longest stretch without readings that's bridged (3 hours); anything longer ends
/// the gauge until the next recorded sleep.
const GAP_MAX: i64 = 12;

fn day_of_ymd(ymd: &str) -> Option<i64> {
    let p: Vec<i64> = ymd
        .get(..10)?
        .split('-')
        .filter_map(|x| x.parse().ok())
        .collect();
    if p.len() != 3 {
        return None;
    }
    let (y, m, d) = (p[0], p[1], p[2]);
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}

fn points(v: &Value) -> Vec<(f64, f64)> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?)))
                .filter(|(_, x)| x.is_finite() && *x > 0.0)
                .collect()
        })
        .unwrap_or_default()
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

#[derive(Clone, Copy, Default, Debug)]
struct Quarter {
    met: Option<f64>,
    stress: Option<&'static str>,
    /// 5-minute sleep epochs in this quarter (0–3) and their summed quality
    asleep: f64,
    quality: f64,
}

#[derive(Clone, Copy, Default, Debug)]
struct Tally {
    sleep: f64,
    rest: f64,
    activity: f64,
    stress: f64,
    awake: f64,
}

/// How much 5 minutes in a sleep stage charge: deep a little more, REM a little less,
/// awake in bed hardly at all.
fn stage_factor(stage: Option<u64>) -> f64 {
    match stage {
        Some(1) => 1.1,
        Some(3) => 0.95,
        Some(4) => 0.15,
        _ => 1.0,
    }
}

/// Mean heart rate and HRV over the 4 hours from 30 minutes after sleep onset.
fn early_window(s: &Value) -> (Option<f64>, Option<f64>) {
    let Some(start) = s["start_unix"].as_f64() else { return (None, None) };
    let first = s["stages_5min"]
        .as_array()
        .and_then(|a| a.iter().position(|v| v.as_u64().is_some_and(|c| c != 4)))
        .unwrap_or(0);
    let from = start + first as f64 * 300.0 + 1800.0;
    let to = from + 4.0 * 3600.0;
    let mean_in = |v: &Value| {
        let xs: Vec<f64> = points(v).into_iter().filter(|(t, x)| *t >= from && *t < to && *x > 0.0).map(|p| p.1).collect();
        (xs.len() >= 6).then(|| xs.iter().sum::<f64>() / xs.len() as f64)
    };
    (mean_in(&s["hr"]), mean_in(&s["hrv_series"]))
}

/// Add `body_battery` to each day (any order) and return the level now, if known.
pub fn attach(days: &mut [Value], tz: f64, now: f64) -> Option<Value> {
    attach_with(days, tz, now, &Params::default())
}

/// [`attach`] with your own settings.
pub fn attach_with(days: &mut [Value], tz: f64, now: f64, p: &Params) -> Option<Value> {
    let mut order: Vec<(i64, usize)> = days
        .iter()
        .enumerate()
        .filter_map(|(i, d)| Some((day_of_ymd(d["ymd"].as_str()?)?, i)))
        .collect();
    order.sort();
    let (&(first, _), &(last, _)) = (order.first()?, order.last()?);

    // your usual sleeping heart rate, HRV and breathing rate: the 28 nights before each
    // night (all nights while there are fewer than 3 before it)
    let series = |f: &dyn Fn(&Value) -> Option<f64>| -> Vec<Option<f64>> {
        order.iter().map(|&(_, i)| f(&days[i]["sleep"]).filter(|v| v.is_finite() && *v > 0.0)).collect()
    };
    let early: Vec<(Option<f64>, Option<f64>)> = order.iter().map(|&(_, i)| early_window(&days[i]["sleep"])).collect();
    let ehr_n: Vec<Option<f64>> = early.iter().map(|e| e.0).collect();
    let ehrv_n: Vec<Option<f64>> = early.iter().map(|e| e.1).collect();
    let rr_n = series(&|s| s["breath"].as_f64());
    let usual = |v: &[Option<f64>], k: usize| -> Option<f64> {
        let before: Vec<f64> = v[k.saturating_sub(28)..k].iter().flatten().copied().collect();
        if before.len() >= 3 {
            median(before)
        } else {
            median(v.iter().flatten().copied().collect())
        }
    };

    let off = tz * 3600.0;
    let qn = |t: f64| ((t + off) / 900.0).floor() as i64;
    let mut quarters: BTreeMap<i64, Quarter> = BTreeMap::new();
    // which day each sleep quarter belongs to (a night belongs to the day you wake)
    let mut sleep_day: BTreeMap<i64, i64> = BTreeMap::new();
    // per day: the main night's recovery factor, early heart rate vs usual, HRV ratio
    let mut night_info: BTreeMap<i64, (f64, Option<f64>, Option<f64>)> = BTreeMap::new();
    let mut night_factors: BTreeMap<i64, f64> = BTreeMap::new();
    for (k_day, &(day, i)) in order.iter().enumerate() {
        let d = &days[i];
        // the night's recovery: its first hours against the same hours of earlier nights
        let hr_dev = ehr_n[k_day].zip(usual(&ehr_n, k_day)).map(|(a, u)| a - u);
        let hrv_ratio = ehrv_n[k_day].zip(usual(&ehrv_n, k_day)).filter(|(_, u)| *u > 0.0).map(|(a, u)| a / u);
        let recovery = (1.0 - p.recovery_hr * hr_dev.unwrap_or(0.0) + p.recovery_hrv * hrv_ratio.map_or(0.0, f64::ln))
            .clamp(RECOVERY_MIN, RECOVERY_MAX);
        night_info.insert(day, (recovery, hr_dev, hrv_ratio));
        // the main night's charge drops with breathing disturbances, a raised temperature
        // and faster breathing than usual (illness, alcohol, a rough night)
        let night_factor = {
            let s = &d["sleep"];
            let bdi = s["breathing_disturbance"].as_f64().unwrap_or(0.0);
            let temp = s["temp_dev"].as_f64().unwrap_or(0.0);
            let rr = s["breath"].as_f64().zip(usual(&rr_n, k_day)).map(|(r, u)| r - u).unwrap_or(0.0);
            (1.0 - p.breathing * (bdi - 5.0).max(0.0)).clamp(0.7, 1.0)
                * (1.0 - p.temp * (temp - 0.1).max(0.0)).clamp(0.6, 1.0)
                * (1.0 - p.breath_rate * (rr - 0.5).max(0.0)).clamp(0.75, 1.0)
        };
        night_factors.insert(day, night_factor);
        if let Some(m) = d["activity"]["met_15min"].as_array() {
            for (k, v) in m.iter().enumerate().take(96) {
                if let Some(x) = v.as_f64() {
                    quarters.entry(day * 96 + k as i64).or_default().met = Some(x);
                }
            }
        }
        if let Some(tl) = d["stress"]["timeline"].as_array() {
            for (k, v) in tl.iter().enumerate().take(96) {
                let class = match v.as_str() {
                    Some("stressed") => "stressed",
                    Some("engaged") => "engaged",
                    Some("relaxed") => "relaxed",
                    Some("restored") => "restored",
                    _ => continue,
                };
                quarters.entry(day * 96 + k as i64).or_default().stress = Some(class);
            }
        }
        let s = &d["sleep"];
        let mut periods: Vec<(f64, f64, &Value)> = Vec::new();
        if let (Some(a), Some(b)) = (s["start_unix"].as_f64(), s["end_unix"].as_f64()) {
            periods.push((a, b, s));
        }
        for nap in s["naps"].as_array().into_iter().flatten() {
            if let (Some(a), Some(b)) = (nap["start_unix"].as_f64(), nap["end_unix"].as_f64()) {
                periods.push((a, b, nap));
            }
        }
        for (n, (start, end, sp)) in periods.into_iter().enumerate() {
            if !(end > start && end - start < 16.0 * 3600.0) {
                continue;
            }
            let main = n == 0 && s["start_unix"].as_f64() == Some(start);
            let factor = if main { night_factor * recovery } else { 1.0 };
            let stages = sp["stages_5min"].as_array();
            let mut t = start;
            let mut k = 0usize;
            while t < end {
                let stage = stages.and_then(|a| a.get(k)).and_then(|v| v.as_u64());
                let q = stage_factor(stage);
                sleep_day.insert(qn(t), day);
                let e = quarters.entry(qn(t)).or_default();
                e.asleep = (e.asleep + 1.0).min(3.0);
                e.quality += q * factor;
                t += 300.0;
                k += 1;
            }
        }
    }

    // run the gauge forward, quarter by quarter, up to now — only on readings. A quarter
    // with no reading (ring off, or not synced yet) has no level. A short gap (a shower,
    // charging) is costed at the plain awake rate once readings resume; a longer one ends
    // the gauge, and it starts again at the next recorded sleep from your usual bedtime
    // level (a full night's readings decide most of the morning level).
    let now_q = qn(now);
    let worn = |x: &Quarter| x.met.is_some() || x.stress.is_some() || x.asleep > 0.0;
    let mut level: Option<f64> = None;
    let mut started = false;
    let mut gap = 0i64;
    let mut last_worn: Option<i64> = None;
    let mut bed_levels: Vec<f64> = Vec::new();
    let mut prev_asleep = false;
    let mut restarts: BTreeMap<i64, bool> = BTreeMap::new(); // day → first start?
                                                             // per day: levels, tally, low, high
    type DayRun = (Vec<Value>, Tally, Option<f64>, Option<f64>);
    let mut out: BTreeMap<i64, DayRun> = BTreeMap::new();
    let mut at: BTreeMap<i64, f64> = BTreeMap::new();
    for q in first * 96..(last + 1) * 96 {
        let day = q.div_euclid(96);
        let slot = out
            .entry(day)
            .or_insert_with(|| (Vec::with_capacity(96), Tally::default(), None, None));
        if q > now_q {
            slot.0.push(Value::Null);
            continue;
        }
        let x = quarters.get(&q).copied().unwrap_or_default();
        if !worn(&x) {
            slot.0.push(Value::Null);
            gap += 1;
            if gap > GAP_MAX {
                level = None;
            }
            prev_asleep = false;
            continue;
        }
        last_worn = Some(q);
        let asleep = (x.asleep / 3.0).clamp(0.0, 1.0);
        let mut lv = match level {
            Some(l) => {
                // a short gap just ended: the time without readings costs the awake rate
                let cost = (gap as f64 * p.awake_drain).min(l);
                slot.1.awake += cost;
                l - cost
            }
            None if asleep > 0.0 => {
                restarts.insert(sleep_day.get(&q).copied().unwrap_or(day), !started);
                started = true;
                median(bed_levels.clone())
                    .filter(|_| bed_levels.len() >= 3)
                    .unwrap_or(BED_START)
            }
            None => {
                slot.0.push(Value::Null);
                gap = 0;
                continue;
            }
        };
        gap = 0;
        if asleep > 0.0 && !prev_asleep && level.is_some() {
            bed_levels.push(lv);
        }
        prev_asleep = asleep > 0.0;
        if asleep > 0.0 {
            let mean_q = x.quality / x.asleep.max(1.0);
            let epochs = 3.0 * asleep * mean_q;
            let room = 100.0 - lv;
            let gain = (epochs * (p.sleep_lin * (room / 10.0).clamp(0.0, 1.0) + p.sleep_rate * room)).min(room);
            lv += gain;
            slot.1.sleep += gain;
        }
        let awake = 1.0 - asleep;
        if awake > 0.0 {
            let act = x
                .met
                .map(|m| p.activity * (m - 2.5).max(0.0) * 15.0 * awake)
                .unwrap_or(0.0);
            let (base, stress, rest) = match x.stress {
                Some("stressed") => (0.0, p.stress * STRESSED_DRAIN * awake, 0.0),
                Some("engaged") => (0.0, p.stress * ENGAGED_DRAIN * awake, 0.0),
                Some("relaxed") => (p.stress * RELAXED_DRAIN * awake, 0.0, 0.0),
                Some("restored") => (
                    0.0,
                    0.0,
                    p.stress * RESTORED_CHARGE * awake * ((100.0 - lv) / 60.0).min(1.0),
                ),
                _ => (p.awake_drain * awake, 0.0, 0.0),
            };
            let before = lv;
            lv = (lv - base - act - stress + rest).clamp(0.0, 100.0);
            // split what was actually taken in proportion (the floor at 0 can swallow some)
            let wanted = base + act + stress;
            let taken = (before + rest - lv).max(0.0);
            let k = if wanted > 0.0 { taken / wanted } else { 0.0 };
            slot.1.awake += base * k;
            slot.1.activity += act * k;
            slot.1.stress += stress * k;
            slot.1.rest += rest;
        }
        let lv = lv.clamp(0.0, 100.0);
        level = Some(lv);
        slot.0.push(json!((lv * 10.0).round() / 10.0));
        at.insert(q, lv);
        slot.2 = Some(slot.2.map_or(lv, |m: f64| m.min(lv)));
        slot.3 = Some(slot.3.map_or(lv, |m: f64| m.max(lv)));
    }

    let r = |x: f64| x.round();
    let hm = |q: i64| {
        let m = q.rem_euclid(96) * 15;
        format!("{:02}:{:02}", m / 60, m % 60)
    };
    for &(day, i) in &order {
        let Some((levels, t, low, high)) = out.remove(&day) else {
            continue;
        };
        // the main sleep that ended this morning: level just before it, and on waking
        let wake = days[i]["sleep"]["end_unix"]
            .as_f64()
            .map(qn)
            .filter(|w| *w <= now_q)
            .and_then(|w| at.get(&w).copied());
        let bed = days[i]["sleep"]["start_unix"]
            .as_f64()
            .map(qn)
            .and_then(|b| at.get(&(b - 1)).copied());
        let end_q = levels.iter().rposition(|v| v.is_number());
        // quarter-hour ranges [from, to) within the day, for the chart: asleep, moving at
        // MET 3 or more, and no reading (up to now)
        let ranges = |hit: &dyn Fn(i64) -> bool| -> Vec<[usize; 2]> {
            let mut out: Vec<[usize; 2]> = Vec::new();
            for k in 0..96usize {
                if hit(day * 96 + k as i64) {
                    match out.last_mut() {
                        Some(r) if r[1] == k => r[1] = k + 1,
                        _ => out.push([k, k + 1]),
                    }
                }
            }
            out
        };
        let get = |q: i64| quarters.get(&q).copied().unwrap_or_default();
        let sleep_ranges = ranges(&|q| get(q).asleep > 0.0);
        let active_ranges =
            ranges(&|q| get(q).asleep == 0.0 && get(q).met.is_some_and(|m| m >= 3.0));
        let off_ranges = ranges(&|q| q <= now_q && !worn(&get(q)));
        let restart = restarts.get(&day).copied();
        days[i]["body_battery"] = json!({
            "levels": levels,
            "end": end_q.and_then(|k| levels[k].as_f64()).map(r),
            "end_hm": end_q.map(|k| hm(k as i64 + 1)),
            "end_q": end_q,
            "wake": wake.map(r),
            "before_sleep": bed.map(r),
            "night_charge": wake.zip(bed).map(|(w, b)| r(w - b)),
            "high": high.map(r),
            "low": low.map(r),
            "charged": r(t.sleep + t.rest),
            "charged_sleep": r(t.sleep),
            "charged_rest": r(t.rest),
            "drained": r(t.activity + t.stress + t.awake),
            "drained_activity": r(t.activity),
            "drained_stress": r(t.stress),
            "drained_awake": r(t.awake),
            // started this day from a guessed bedtime level: first ever, or after a gap
            "settling": restart == Some(true),
            "restarted": restart == Some(false),
            "sleep_ranges": sleep_ranges,
            "active_ranges": active_ranges,
            "off_ranges": off_ranges,
            // how much last night counted, against a typical night of the same length
            "night": night_info.get(&day).filter(|_| days[i]["sleep"]["start_unix"].is_number()).map(|(rec, hr, hrv)| json!({
                "counted_pct": ((rec * night_factors.get(&day).copied().unwrap_or(1.0)) * 100.0).round(),
                "recovery_pct": (rec * 100.0).round(),
                "other_pct": (night_factors.get(&day).copied().unwrap_or(1.0) * 100.0).round(),
                "early_hr_vs_usual": hr.map(|h| (h * 10.0).round() / 10.0),
                "early_hrv_vs_usual_pct": hrv.map(|r| ((r - 1.0) * 100.0).round()),
            })),
            "has_stress": days[i]["stress"]["timeline"].as_array().is_some_and(|a| a.iter().any(|v| v.is_string())),
        });
    }
    // now: the level at your last reading, never run forward past it; none if that was
    // more than three hours ago, or if the gauge is waiting for a night
    let last = last_worn?;
    let since = ((last + 1) * 900) as f64 - off;
    let fresh = now_q - last <= GAP_MAX;
    let lv = at.get(&last).copied().filter(|_| fresh);
    Some(json!({
        "level": lv.map(r),
        "as_of_unix": since,
        "as_of_hm": hm(last + 1),
        "as_of_day_offset": (last + 1).div_euclid(96) - now_q.div_euclid(96),
        "stale": lv.is_none(),
        "reason": if !fresh { "no_readings" } else if lv.is_none() { "needs_night" } else { "ok" },
        "settling": restarts.get(&now_q.div_euclid(96)) == Some(&true),
    }))
}

/// How the gauge was fitted to your energy check-ins (1–5).
#[derive(Clone, Debug, Serialize)]
pub struct Tuning {
    pub params: Params,
    /// check-ins that had a level to compare with, and on how many days
    pub n: usize,
    pub days: usize,
    /// correlation of the level at each check-in with your rating, tuned and built-in
    pub r: Option<f64>,
    pub default_r: Option<f64>,
    /// held-out error in rating points (each day predicted from the other days)
    pub mae: Option<f64>,
    pub default_mae: Option<f64>,
    pub used: bool,
}

/// Check-ins needed before tuning, and the days they must span.
pub const TUNE_MIN_CHECKINS: usize = 14;
pub const TUNE_MIN_DAYS: usize = 7;

/// The settings tried: how much each hour of sleep counts, the plain awake drain, and
/// how hard stress and activity hit.
fn candidates() -> Vec<Params> {
    let d = Params::default();
    let mut out = vec![d];
    for (lin, rate) in [(0.0, 0.0171), (0.1, 0.013), (0.2, 0.0095)] {
        for awake in [0.4, 0.6, 0.9] {
            for stress in [0.5, 1.0, 1.6] {
                for activity in [0.05, 0.08, 0.12] {
                    let p = Params { sleep_lin: lin, sleep_rate: rate, awake_drain: awake, stress, activity, ..d };
                    if p != d {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

/// The level at `t` from days that already carry `body_battery` (the quarter-hour it
/// falls in, or up to half an hour before).
fn level_at(days: &[Value], index: &BTreeMap<i64, usize>, tz: f64, t: f64) -> Option<f64> {
    let local = t + tz * 3600.0;
    let day = (local / 86_400.0).floor() as i64;
    let q = ((local - day as f64 * 86_400.0) / 900.0).floor() as usize;
    let levels = days[*index.get(&day)?]["body_battery"]["levels"].as_array()?;
    (q.saturating_sub(2)..=q.min(95)).rev().find_map(|k| levels.get(k)?.as_f64())
}

fn fit_line(x: &[f64], y: &[f64]) -> Option<(f64, f64)> {
    let n = x.len() as f64;
    if n < 3.0 {
        return None;
    }
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
    let b = if sxx > 1e-9 { sxy / sxx } else { 0.0 };
    Some((my - b * mx, b))
}

fn corr(x: &[f64], y: &[f64]) -> Option<f64> {
    let n = x.len() as f64;
    if n < 3.0 {
        return None;
    }
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
    let syy: f64 = y.iter().map(|v| (v - my).powi(2)).sum();
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
    (sxx > 1e-9 && syy > 1e-9).then(|| sxy / (sxx * syy).sqrt())
}

/// Fit the gauge to your energy check-ins (`(unix, rating 1–5)`): each candidate setting
/// runs over your days, and the one whose level best predicts your ratings wins — used
/// only if, predicting each day from the other days, it beats the built-in setting by
/// 5 %. `days` are left without `body_battery` changes (a copy is used).
pub fn tune(days: &[Value], tz: f64, now: f64, checkins: &[(f64, f64)]) -> Tuning {
    let base = Tuning {
        params: Params::default(),
        n: 0,
        days: 0,
        r: None,
        default_r: None,
        mae: None,
        default_mae: None,
        used: false,
    };
    let index: BTreeMap<i64, usize> =
        days.iter().enumerate().filter_map(|(i, d)| Some((day_of_ymd(d["ymd"].as_str()?)?, i))).collect();
    let cands = candidates();
    // levels at each check-in, per candidate
    let mut rows: Vec<Vec<Option<f64>>> = Vec::with_capacity(cands.len());
    for p in &cands {
        let mut copy = days.to_vec();
        attach_with(&mut copy, tz, now, p);
        rows.push(checkins.iter().map(|&(t, _)| level_at(&copy, &index, tz, t)).collect());
    }
    // the check-ins every candidate can score (a level under the built-in setting)
    let keep: Vec<usize> = (0..checkins.len()).filter(|&k| rows.iter().all(|r| r[k].is_some())).collect();
    let day_of = |k: usize| ((checkins[k].0 + tz * 3600.0) / 86_400.0).floor() as i64;
    let mut day_list: Vec<i64> = keep.iter().map(|&k| day_of(k)).collect();
    day_list.sort();
    day_list.dedup();
    let mut t = Tuning { n: keep.len(), days: day_list.len(), ..base };
    if keep.len() < TUNE_MIN_CHECKINS || day_list.len() < TUNE_MIN_DAYS {
        let x: Vec<f64> = keep.iter().filter_map(|&k| rows[0][k]).collect();
        let y: Vec<f64> = keep.iter().map(|&k| checkins[k].1).collect();
        t.default_r = corr(&x, &y);
        return t;
    }
    let xy = |c: usize, ks: &[usize]| -> (Vec<f64>, Vec<f64>) {
        (ks.iter().map(|&k| rows[c][k].unwrap_or(0.0)).collect(), ks.iter().map(|&k| checkins[k].1).collect())
    };
    let sse = |c: usize, ks: &[usize]| -> f64 {
        let (x, y) = xy(c, ks);
        match fit_line(&x, &y) {
            Some((a, b)) => x.iter().zip(&y).map(|(xi, yi)| (a + b * xi - yi).powi(2)).sum(),
            None => f64::MAX,
        }
    };
    // leave one day out: pick the best candidate on the other days, predict the day
    let (mut err_t, mut err_d) = (0.0, 0.0);
    for &d in &day_list {
        let (test, train): (Vec<usize>, Vec<usize>) = keep.iter().partition(|&&k| day_of(k) == d);
        let best = (0..cands.len()).min_by(|&a, &b| sse(a, &train).total_cmp(&sse(b, &train))).unwrap_or(0);
        for (c, err) in [(best, &mut err_t), (0, &mut err_d)] {
            let (x, y) = xy(c, &train);
            let (a, b) = fit_line(&x, &y).unwrap_or((y.iter().sum::<f64>() / y.len().max(1) as f64, 0.0));
            let (xt, yt) = xy(c, &test);
            *err += xt.iter().zip(&yt).map(|(xi, yi)| (a + b * xi - yi).abs()).sum::<f64>();
        }
    }
    let n = keep.len() as f64;
    let best = (0..cands.len()).min_by(|&a, &b| sse(a, &keep).total_cmp(&sse(b, &keep))).unwrap_or(0);
    let (xb, y) = xy(best, &keep);
    let (xd, _) = xy(0, &keep);
    t.r = corr(&xb, &y);
    t.default_r = corr(&xd, &y);
    t.mae = Some(err_t / n);
    t.default_mae = Some(err_d / n);
    t.used = best != 0 && err_t < err_d * 0.95;
    if t.used {
        t.params = cands[best];
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd(day: i64) -> String {
        // inverse of day_of_ymd, for tests only
        let z = day + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// A day: asleep 23:00 (previous evening) → 07:00 with the given sleeping HR/HRV,
    /// awake at MET `met`, with `stressed` quarter-hours in the afternoon.
    fn day(d: i64, hr: f64, hrv: f64, met: f64, stressed: usize) -> Value {
        let tz = 0.0;
        let start = (d * 86_400) as f64 - 3600.0 + tz;
        let end = start + 8.0 * 3600.0;
        let pts = |v: f64| -> Vec<Value> {
            (0..96)
                .map(|k| json!([start + k as f64 * 300.0, v]))
                .collect()
        };
        let mut tl = vec![Value::Null; 96];
        for item in tl.iter_mut().skip(56).take(stressed) {
            *item = json!("stressed");
        }
        json!({
            "ymd": ymd(d),
            "sleep": { "start_unix": start, "end_unix": end, "hr": pts(hr), "hrv_series": pts(hrv), "avg_hr": hr, "hrv": hrv, "stages_5min": [] },
            "activity": { "met_15min": (0..96).map(|k| if (28..92).contains(&k) { json!(met) } else { Value::Null }).collect::<Vec<_>>() },
            "stress": { "timeline": tl },
        })
    }

    #[test]
    fn charges_overnight_and_drains_through_the_day() {
        let d0 = 20_000;
        let mut days: Vec<Value> = (0..5).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 4)).collect();
        let now = ((d0 + 5) * 86_400) as f64 - 1.0;
        let now_level = attach(&mut days, 0.0, now).unwrap();
        let b = &days[4]["body_battery"];
        let (wake, end, low) = (
            b["wake"].as_f64().unwrap(),
            b["end"].as_f64().unwrap(),
            b["low"].as_f64().unwrap(),
        );
        assert!(
            (70.0..=95.0).contains(&wake),
            "a typical night recharges well: {b}"
        );
        assert!(end < wake - 15.0 && end > 10.0, "a day drains: {b}");
        assert!(low <= end && b["charged_sleep"].as_f64().unwrap() > 30.0);
        assert_eq!(now_level["level"].as_f64().unwrap(), end);
        assert_eq!(days[0]["body_battery"]["settling"], true);
        // asleep 00:00–07:00 of this day (the night started at 23:00 the evening before)
        assert_eq!(
            b["sleep_ranges"][0],
            json!([0, 28]),
            "{}",
            b["sleep_ranges"]
        );
        assert_eq!(days[4]["body_battery"]["settling"], false);
    }

    #[test]
    fn a_rough_night_and_a_stressful_day_cost_more() {
        let d0 = 20_000;
        let mut calm: Vec<Value> = (0..4).map(|i| day(d0 + i, 58.0, 45.0, 1.6, 0)).collect();
        let mut rough: Vec<Value> = (0..4).map(|i| day(d0 + i, 58.0, 45.0, 1.6, 0)).collect();
        rough[3] = day(d0 + 3, 72.0, 18.0, 1.6, 16); // high HR, low HRV, 4 h stressed
        let now = ((d0 + 4) * 86_400) as f64 - 1.0;
        attach(&mut calm, 0.0, now);
        attach(&mut rough, 0.0, now);
        let (c, r) = (&calm[3]["body_battery"], &rough[3]["body_battery"]);
        // a rough night counts for less, but a full night still charges (at least 60 %)
        assert!(r["wake"].as_f64().unwrap() < c["wake"].as_f64().unwrap() - 8.0, "{c} {r}");
        assert!(r["charged_sleep"].as_f64().unwrap() > 0.6 * c["charged_sleep"].as_f64().unwrap(), "{c} {r}");
        assert_eq!(r["night"]["recovery_pct"], 60.0, "{r}");
        // four stressed hours cost 40 from a lower start
        assert!(r["drained_stress"].as_f64().unwrap() >= 30.0, "{r}");
        assert!(r["low"].as_f64().unwrap() < 20.0, "{r}");
        assert!(
            r["end"].as_f64().unwrap() < c["end"].as_f64().unwrap() - 30.0,
            "{c} {r}"
        );
    }

    #[test]
    fn exercise_drains_and_future_quarters_stay_empty() {
        let d0 = 20_000;
        let mut easy: Vec<Value> = (0..3).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 0)).collect();
        let mut hard = easy.clone();
        if let Some(m) = hard[2]["activity"]["met_15min"].as_array_mut() {
            for v in m.iter_mut().skip(40).take(4) {
                *v = json!(7.0); // an hour at MET 7
            }
        }
        // now = 18:00 on the last day
        let now = ((d0 + 2) * 86_400) as f64 + 18.0 * 3600.0;
        attach(&mut easy, 0.0, now);
        attach(&mut hard, 0.0, now);
        let a = hard[2]["body_battery"]["drained_activity"]
            .as_f64()
            .unwrap()
            - easy[2]["body_battery"]["drained_activity"]
                .as_f64()
                .unwrap();
        assert!(
            (15.0..=25.0).contains(&a),
            "an hour at MET 7 costs about 20: {a}"
        );
        let levels = hard[2]["body_battery"]["levels"].as_array().unwrap();
        assert!(
            levels[72].is_number() && levels[73].is_null(),
            "nothing after now"
        );
    }

    /// Take the ring off from `from` (quarter of day index `di`) onwards: no activity,
    /// stress or sleep after it.
    fn ring_off(days: &mut [Value], di: usize, from: usize) {
        for d in days.iter_mut().skip(di + 1) {
            d["sleep"] = json!({});
            d["activity"]["met_15min"] = json!(vec![Value::Null; 96]);
            d["stress"]["timeline"] = json!(vec![Value::Null; 96]);
        }
        for k in from..96 {
            days[di]["activity"]["met_15min"][k] = Value::Null;
            days[di]["stress"]["timeline"][k] = Value::Null;
        }
    }

    #[test]
    fn a_night_without_the_ring_has_no_level_and_it_starts_again_the_next_night() {
        let d0 = 20_000;
        // ring off at 16:45 on day 2, not worn overnight; now 07:30 on day 3
        let mut days: Vec<Value> = (0..4).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 4)).collect();
        ring_off(&mut days, 2, 67);
        let now = ((d0 + 3) * 86_400) as f64 + 7.5 * 3600.0;
        let n = attach(&mut days, 0.0, now).unwrap();
        assert!(
            n["level"].is_null(),
            "no reading for 15 hours, so no level: {n}"
        );
        assert_eq!(n["reason"], "no_readings");
        assert_eq!(n["as_of_hm"], "16:45");
        assert_eq!(n["as_of_day_offset"], -1);
        let b2 = &days[2]["body_battery"];
        assert_eq!(b2["end_hm"], "16:45", "{b2}");
        assert_eq!(b2["off_ranges"], json!([[67, 96]]));
        assert!(b2["levels"][66].is_number() && b2["levels"][67].is_null());
        let end2 = b2["end"].as_f64().unwrap();
        let b3 = &days[3]["body_battery"];
        assert!(
            b3["levels"].as_array().unwrap().iter().all(Value::is_null),
            "nothing drained while it was off: {b3}"
        );
        assert_eq!(b3["drained"], 0.0);
        assert_eq!(b3["off_ranges"], json!([[0, 31]]));

        // the ring goes back on that evening and the night is recorded: it starts again
        let mut days: Vec<Value> = (0..5).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 4)).collect();
        ring_off(&mut days, 2, 67);
        days[4] = day(d0 + 4, 60.0, 40.0, 1.6, 4);
        for k in 80..92 {
            days[3]["activity"]["met_15min"][k] = json!(1.6); // back on at 20:00
        }
        let now = ((d0 + 4) * 86_400) as f64 + 12.0 * 3600.0;
        let n = attach(&mut days, 0.0, now).unwrap();
        let b3 = &days[3]["body_battery"];
        assert!(
            b3["levels"][85].is_null(),
            "back on in the evening, but no level until a night: {b3}"
        );
        let b4 = &days[4]["body_battery"];
        assert_eq!(b4["restarted"], true);
        let wake = b4["wake"].as_f64().unwrap();
        assert!(
            (75.0..=95.0).contains(&wake),
            "a full night's readings decide the morning: {b4}"
        );
        assert!(
            n["level"].as_f64().unwrap() < wake && n["reason"] == "ok",
            "{n}"
        );
        assert!(end2 > 0.0);
    }

    #[test]
    fn a_short_gap_costs_the_awake_rate_and_carries_on() {
        let d0 = 20_000;
        let mut on: Vec<Value> = (0..3).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 0)).collect();
        let mut off = on.clone();
        for k in 52..56 {
            off[2]["activity"]["met_15min"][k] = Value::Null; // an hour charging at 13:00
        }
        let now = ((d0 + 2) * 86_400) as f64 + 18.0 * 3600.0;
        attach(&mut on, 0.0, now);
        let n = attach(&mut off, 0.0, now).unwrap();
        let (a, b) = (&on[2]["body_battery"], &off[2]["body_battery"]);
        assert!(b["levels"][53].is_null() && b["levels"][56].is_number());
        assert_eq!(b["off_ranges"], json!([[52, 56]]));
        assert!(
            (a["end"].as_f64().unwrap() - b["end"].as_f64().unwrap()).abs() <= 1.0,
            "{a} {b}"
        );
        assert_eq!(n["reason"], "ok");
    }

    #[test]
    fn now_is_the_level_at_the_last_reading() {
        let d0 = 20_000;
        let mut days: Vec<Value> = (0..3).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 0)).collect();
        ring_off(&mut days, 2, 67); // last reading 16:30–16:45
        let now = ((d0 + 2) * 86_400) as f64 + 18.0 * 3600.0;
        let n = attach(&mut days, 0.0, now).unwrap();
        let b = &days[2]["body_battery"];
        assert_eq!(n["level"], b["end"], "{n} {b}");
        assert_eq!(n["as_of_hm"], "16:45");
        assert_eq!(n["as_of_day_offset"], 0);
        assert!(
            b["levels"][68].is_null(),
            "not run forward past the last reading"
        );
    }

    /// Days with different amounts of stress and sleep, and check-ins that follow the
    /// gauge only when stress hits harder than the built-in setting.
    fn varied_days(d0: i64, n: i64) -> Vec<Value> {
        (0..n)
            .map(|i| {
                let mut d = day(d0 + i, 58.0 + (i % 3) as f64 * 3.0, 40.0 - (i % 4) as f64 * 4.0, 1.6, ((i * 5) % 17) as usize);
                if i % 3 == 0 {
                    // a short night
                    let s = d["sleep"]["start_unix"].as_f64().unwrap();
                    d["sleep"]["start_unix"] = json!(s + 2.5 * 3600.0);
                }
                d
            })
            .collect()
    }

    #[test]
    fn check_ins_tune_the_gauge_once_there_are_enough() {
        let d0 = 20_000;
        let days = varied_days(d0, 16);
        let now = ((d0 + 16) * 86_400) as f64 - 60.0;
        // ratings from a gauge where stress costs 60 % more and being awake 50 % more
        let truth = Params { stress: 1.6, awake_drain: 0.9, ..Params::default() };
        let mut t_days = days.clone();
        attach_with(&mut t_days, 0.0, now, &truth);
        let index: BTreeMap<i64, usize> = t_days.iter().enumerate().map(|(i, d)| (day_of_ymd(d["ymd"].as_str().unwrap()).unwrap(), i)).collect();
        let mut checkins = vec![];
        for i in 1..16 {
            for h in [9.0, 17.5] {
                let t = ((d0 + i) * 86_400) as f64 + h * 3600.0;
                let l = level_at(&t_days, &index, 0.0, t).unwrap();
                checkins.push((t, 1.0 + l / 25.0));
            }
        }
        let few = tune(&days, 0.0, now, &checkins[..10]);
        assert!(!few.used && few.n == 10, "not enough check-ins yet: {few:?}");
        let t = tune(&days, 0.0, now, &checkins);
        assert_eq!(t.n, 30);
        assert!(t.used, "{t:?}");
        assert!(t.params.stress > 1.0 && t.params.awake_drain > 0.6, "{t:?}");
        assert!(t.r.unwrap() > t.default_r.unwrap() && t.mae.unwrap() < t.default_mae.unwrap(), "{t:?}");
        // and ratings that follow the built-in gauge leave it alone
        let mut d_days = days.clone();
        attach(&mut d_days, 0.0, now);
        let same: Vec<(f64, f64)> = checkins.iter().map(|&(t, _)| (t, 1.0 + level_at(&d_days, &index, 0.0, t).unwrap() / 25.0)).collect();
        let t = tune(&days, 0.0, now, &same);
        assert!(!t.used, "{t:?}");
    }

    #[test]
    fn a_rough_night_charges_less() {
        let d0 = 20_000;
        let mut calm: Vec<Value> = (0..4).map(|i| day(d0 + i, 60.0, 40.0, 1.6, 4)).collect();
        let mut rough = calm.clone();
        rough[3]["sleep"]["breathing_disturbance"] = json!(20.0);
        rough[3]["sleep"]["temp_dev"] = json!(0.6);
        let now = ((d0 + 3) * 86_400) as f64 + 9.0 * 3600.0;
        attach(&mut calm, 0.0, now);
        attach(&mut rough, 0.0, now);
        let (a, b) = (calm[3]["body_battery"]["night_charge"].as_f64().unwrap(), rough[3]["body_battery"]["night_charge"].as_f64().unwrap());
        assert!(b < a * 0.85, "breathing disturbances and a raised temperature: {b} vs {a}");
    }
}
