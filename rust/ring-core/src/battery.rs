//! Body battery: a 0–100 energy gauge that charges while you sleep (faster when the
//! night is calm: low heart rate, high HRV, deep sleep) and while you're restored
//! during the day, and drains with activity, stress and simply being awake.
//!
//! Garmin made the idea popular (built on Firstbeat's HRV analysis); its formula
//! isn't public, so this one is the app's own. It runs as a pass over the finished
//! day JSON, so it reads the same fields in both modes:
//! * `sleep.start_unix` / `end_unix`, `sleep.hr` and `sleep.hrv_series`
//!   (`[unix, value]` points) and `sleep.stages_5min`;
//! * `activity.met_15min` (96 quarter-hours, local clock);
//! * `stress.timeline` (96 quarter-hours: stressed / engaged / relaxed / restored).
//!
//! The level carries over from day to day, so the first day or two after a gap are
//! marked as settling.

use std::collections::BTreeMap;

use serde_json::{json, Value};

/// Overnight charge rate per 5 minutes of average-quality sleep, applied to the room
/// left below 100: 7½ hours takes you from 30 to about 85, a short restless night
/// from 30 to about 55.
const SLEEP_RATE_5MIN: f64 = 0.0171;
/// Drain per awake quarter-hour with no stress reading (moving, or nothing measured):
/// 2.4 an hour.
const AWAKE_DRAIN: f64 = 0.6;
/// Per awake quarter-hour with a stress reading: stressed costs 10 an hour, engaged 3.2,
/// relaxed 1.2, and restored gives back up to 3.2 (less as the gauge fills). A desk day
/// with Oura's typical 1½ stressed hours ends around 30–40 from a good morning.
const STRESSED_DRAIN: f64 = 2.5;
const ENGAGED_DRAIN: f64 = 0.8;
const RELAXED_DRAIN: f64 = 0.3;
const RESTORED_CHARGE: f64 = 0.8;
/// Drain per MET above 2.5 (light movement is part of the awake drain), per minute:
/// an hour at MET 4 is about −7, at MET 7 about −22.
const ACTIVITY_DRAIN: f64 = 0.08;
/// Where an unknown history starts.
const START: f64 = 60.0;

fn day_of_ymd(ymd: &str) -> Option<i64> {
    let p: Vec<i64> = ymd.get(..10)?.split('-').filter_map(|x| x.parse().ok()).collect();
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

fn near(series: &[(f64, f64)], t: f64, within: f64) -> Option<f64> {
    let i = series.partition_point(|p| p.0 < t);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter_map(|j| series.get(j))
        .filter(|p| (p.0 - t).abs() <= within)
        .min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))
        .map(|p| p.1)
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

/// How restful one 5-minute stretch of sleep is (0.05 – 1.6; 1 = a typical stretch
/// of your nights): lower heart rate and higher HRV than your usual sleep charge
/// faster, and deep sleep more than REM; awake stretches barely charge.
fn sleep_quality(hr: Option<f64>, hrv: Option<f64>, stage: Option<u64>, hr_base: f64, hrv_base: f64) -> f64 {
    let mut q = 1.0;
    if let Some(h) = hr {
        q -= 0.07 * (h - hr_base);
    }
    if let Some(r) = hrv.filter(|_| hrv_base > 0.0) {
        q += 0.8 * (r / hrv_base).ln();
    }
    q *= match stage {
        Some(1) => 1.15,
        Some(3) => 0.9,
        Some(4) => 0.15,
        _ => 1.0,
    };
    q.clamp(0.05, 1.6)
}

/// Add `body_battery` to each day (any order) and return the level now, if known.
pub fn attach(days: &mut [Value], tz: f64, now: f64) -> Option<Value> {
    let mut order: Vec<(i64, usize)> = days
        .iter()
        .enumerate()
        .filter_map(|(i, d)| Some((day_of_ymd(d["ymd"].as_str()?)?, i)))
        .collect();
    order.sort();
    let (&(first, _), &(last, _)) = (order.first()?, order.last()?);

    // your usual sleeping heart rate and HRV
    let hr_base = median(
        days.iter()
            .filter_map(|d| d["sleep"]["avg_hr"].as_f64().or_else(|| d["sleep"]["lowest_hr"].as_f64().map(|l| l + 6.0)))
            .collect(),
    )
    .unwrap_or(60.0);
    let hrv_base = median(days.iter().filter_map(|d| d["sleep"]["hrv"].as_f64()).filter(|v| *v > 0.0).collect())
        .unwrap_or(0.0);

    let off = tz * 3600.0;
    let qn = |t: f64| ((t + off) / 900.0).floor() as i64;
    let mut quarters: BTreeMap<i64, Quarter> = BTreeMap::new();
    for &(day, i) in &order {
        let d = &days[i];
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
        for (start, end, p) in periods {
            if !(end > start && end - start < 16.0 * 3600.0) {
                continue;
            }
            let hr = points(&p["hr"]);
            let hrv = points(&p["hrv_series"]);
            let stages = p["stages_5min"].as_array();
            let mut t = start;
            let mut k = 0usize;
            while t < end {
                let stage = stages.and_then(|a| a.get(k)).and_then(|v| v.as_u64());
                let q = sleep_quality(near(&hr, t + 150.0, 450.0), near(&hrv, t + 150.0, 450.0), stage, hr_base, hrv_base);
                let e = quarters.entry(qn(t)).or_default();
                e.asleep = (e.asleep + 1.0).min(3.0);
                e.quality += q;
                t += 300.0;
                k += 1;
            }
        }
    }

    // run the gauge forward, quarter by quarter, up to now
    let now_q = qn(now);
    let mut level = START;
    let mut out: BTreeMap<i64, (Vec<Value>, Tally, f64, f64)> = BTreeMap::new();
    let mut last_data = first * 96 - 1;
    let mut now_level = None;
    let mut at: BTreeMap<i64, f64> = BTreeMap::new();
    for q in first * 96..(last + 1) * 96 {
        let day = q.div_euclid(96);
        let slot = out.entry(day).or_insert_with(|| (Vec::with_capacity(96), Tally::default(), 100.0, 0.0));
        if q > now_q {
            slot.0.push(Value::Null);
            continue;
        }
        let x = quarters.get(&q).copied().unwrap_or_default();
        if x.met.is_some() || x.stress.is_some() || x.asleep > 0.0 {
            last_data = q;
        }
        let asleep = (x.asleep / 3.0).clamp(0.0, 1.0);
        if asleep > 0.0 {
            let mean_q = x.quality / x.asleep.max(1.0);
            let gain = (100.0 - level) * (1.0 - (-SLEEP_RATE_5MIN * 3.0 * asleep * mean_q).exp());
            level += gain;
            slot.1.sleep += gain;
        }
        let awake = 1.0 - asleep;
        if awake > 0.0 {
            let act = x.met.map(|m| ACTIVITY_DRAIN * (m - 2.5).max(0.0) * 15.0 * awake).unwrap_or(0.0);
            let (base, stress, rest) = match x.stress {
                Some("stressed") => (0.0, STRESSED_DRAIN * awake, 0.0),
                Some("engaged") => (0.0, ENGAGED_DRAIN * awake, 0.0),
                Some("relaxed") => (RELAXED_DRAIN * awake, 0.0, 0.0),
                Some("restored") => (0.0, 0.0, RESTORED_CHARGE * awake * ((100.0 - level) / 60.0).min(1.0)),
                _ => (AWAKE_DRAIN * awake, 0.0, 0.0),
            };
            let before = level;
            level = (level - base - act - stress + rest).clamp(0.0, 100.0);
            // split what was actually taken in proportion (the floor at 0 can swallow some)
            let wanted = base + act + stress;
            let taken = (before + rest - level).max(0.0);
            let k = if wanted > 0.0 { taken / wanted } else { 0.0 };
            slot.1.awake += base * k;
            slot.1.activity += act * k;
            slot.1.stress += stress * k;
            slot.1.rest += rest;
        }
        level = level.clamp(0.0, 100.0);
        slot.0.push(json!((level * 10.0).round() / 10.0));
        at.insert(q, level);
        slot.2 = slot.2.min(level);
        slot.3 = slot.3.max(level);
        if q == now_q {
            now_level = Some(level);
        }
    }

    for &(day, i) in &order {
        let Some((levels, t, low, high)) = out.remove(&day) else { continue };
        // the main sleep that ended this morning: level just before it, and on waking
        let wake = days[i]["sleep"]["end_unix"].as_f64().map(qn).filter(|w| *w <= now_q).and_then(|w| at.get(&w).copied());
        let bed = days[i]["sleep"]["start_unix"].as_f64().map(qn).and_then(|b| at.get(&(b - 1)).copied());
        let known: Vec<f64> = levels.iter().filter_map(|v| v.as_f64()).collect();
        if known.is_empty() {
            continue;
        }
        // quarter-hour ranges [from, to) within the day, for the chart: asleep, and moving
        // at MET 3 or more
        let ranges = |hit: &dyn Fn(&Quarter) -> bool| -> Vec<[usize; 2]> {
            let mut out: Vec<[usize; 2]> = Vec::new();
            for k in 0..96usize {
                if quarters.get(&(day * 96 + k as i64)).is_some_and(hit) {
                    match out.last_mut() {
                        Some(r) if r[1] == k => r[1] = k + 1,
                        _ => out.push([k, k + 1]),
                    }
                }
            }
            out
        };
        let sleep_ranges = ranges(&|q: &Quarter| q.asleep > 0.0);
        let active_ranges = ranges(&|q: &Quarter| q.asleep == 0.0 && q.met.is_some_and(|m| m >= 3.0));
        let r = |x: f64| x.round();
        days[i]["body_battery"] = json!({
            "levels": levels,
            "end": known.last().copied().map(r),
            "wake": wake.map(r),
            "before_sleep": bed.map(r),
            "night_charge": wake.zip(bed).map(|(w, b)| r(w - b)),
            "high": r(high),
            "low": r(low),
            "charged": r(t.sleep + t.rest),
            "charged_sleep": r(t.sleep),
            "charged_rest": r(t.rest),
            "drained": r(t.activity + t.stress + t.awake),
            "drained_activity": r(t.activity),
            "drained_stress": r(t.stress),
            "drained_awake": r(t.awake),
            // the start level is a guess until a night or two has run through
            "settling": day < first + 2,
            "sleep_ranges": sleep_ranges,
            "active_ranges": active_ranges,
            "has_stress": days[i]["stress"]["timeline"].as_array().is_some_and(|a| a.iter().any(|v| v.is_string())),
        });
    }
    let stale = now_q - last_data > 8;
    now_level.map(|l| json!({ "level": l.round(), "stale": stale, "settling": now_q.div_euclid(96) < first + 2 }))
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
        let pts = |v: f64| -> Vec<Value> { (0..96).map(|k| json!([start + k as f64 * 300.0, v])).collect() };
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
        let (wake, end, low) = (b["wake"].as_f64().unwrap(), b["end"].as_f64().unwrap(), b["low"].as_f64().unwrap());
        assert!((70.0..=95.0).contains(&wake), "a typical night recharges well: {b}");
        assert!(end < wake - 15.0 && end > 10.0, "a day drains: {b}");
        assert!(low <= end && b["charged_sleep"].as_f64().unwrap() > 30.0);
        assert_eq!(now_level["level"].as_f64().unwrap(), end);
        assert_eq!(days[0]["body_battery"]["settling"], true);
        // asleep 00:00–07:00 of this day (the night started at 23:00 the evening before)
        assert_eq!(b["sleep_ranges"][0], json!([0, 28]), "{}", b["sleep_ranges"]);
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
        assert!(r["wake"].as_f64().unwrap() < c["wake"].as_f64().unwrap() - 15.0, "{c} {r}");
        // four stressed hours would cost 48; the gauge runs dry first
        assert!(r["drained_stress"].as_f64().unwrap() >= 20.0, "{r}");
        assert!(r["low"].as_f64().unwrap() < 5.0, "{r}");
        assert!(r["end"].as_f64().unwrap() < c["end"].as_f64().unwrap() - 30.0, "{c} {r}");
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
        let a = hard[2]["body_battery"]["drained_activity"].as_f64().unwrap() - easy[2]["body_battery"]["drained_activity"].as_f64().unwrap();
        assert!((15.0..=25.0).contains(&a), "an hour at MET 7 costs about 20: {a}");
        let levels = hard[2]["body_battery"]["levels"].as_array().unwrap();
        assert!(levels[72].is_number() && levels[73].is_null(), "nothing after now");
    }
}
