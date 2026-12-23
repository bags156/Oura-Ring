//! Automatic workout detection: finds sustained activity in the ring's minute data
//! and guesses what it was.
//!
//! A bout is a run of active minutes (gaps of up to 3 minutes allowed) lasting at
//! least 10 minutes. A minute counts as active when the ring's MET reading is 3.5 or
//! more, or — because a ring on a handlebar or a barbell barely moves — when heart
//! rate is well into your reserve while you're at least lightly moving.
//!
//! The guess uses three signals the ring records on its own:
//! * MET level (how hard the movement was),
//! * the ring's own step events (`real_step_event_feature_1`), which fire while
//!   you're on your feet, and
//! * heart rate against your resting and maximum heart rate.
//!
//! Running is sustained high MET; walking is moderate MET with steady stepping;
//! cycling is a raised heart rate with little stepping; anything with a raised heart
//! rate that fits none of those is left as "Other" for you to name.

use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Minute (local, minutes since the epoch) → value.
pub type Minutes = BTreeMap<i64, f64>;

pub const MIN_BOUT_MIN: i64 = 10;
const GAP_MIN: i64 = 3;
const ACTIVE_MET: f64 = 3.5;
const HR_ACTIVE_MET: f64 = 2.0;
const HR_ACTIVE_RESERVE: f64 = 0.45;

/// Median heart rate per local minute, from beat packets `(start_unix, ibis_ms)`.
/// Minutes with fewer than 5 plausible beats are left out.
pub fn minute_hr(beats: &[(f64, Vec<f64>)], tz: f64) -> Minutes {
    let mut by: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for (t0, ibis) in beats {
        let mut t = *t0;
        for ibi in ibis {
            if (270.0..=2000.0).contains(ibi) {
                let m = ((t + tz * 3600.0) / 60.0).floor() as i64;
                by.entry(m).or_default().push(60_000.0 / ibi);
            }
            t += ibi / 1000.0;
        }
    }
    by.into_iter()
        .filter(|(_, v)| v.len() >= 5)
        .map(|(m, mut v)| {
            v.sort_by(|a, b| a.total_cmp(b));
            (m, v[v.len() / 2])
        })
        .collect()
}

/// Ring step events per local minute.
pub fn minute_gait(times: &[f64], tz: f64) -> Minutes {
    let mut out = Minutes::new();
    for t in times {
        *out.entry(((t + tz * 3600.0) / 60.0).floor() as i64).or_default() += 1.0;
    }
    out
}

/// What a bout looked like.
#[derive(Debug, Clone, Default)]
pub struct Bout {
    pub start: i64,
    pub end: i64,
    pub mets: Vec<f64>,
    /// Share of minutes with heart rate readings that sit in your heart-rate reserve.
    pub reserve: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    /// Share of the bout's minutes with ring step events.
    pub stepping: Option<f64>,
}

impl Bout {
    pub fn minutes(&self) -> i64 {
        self.end - self.start + 1
    }
    pub fn avg_met(&self) -> f64 {
        if self.mets.is_empty() {
            0.0
        } else {
            self.mets.iter().sum::<f64>() / self.mets.len() as f64
        }
    }
}

/// `(kind, confidence 0–1)`. Kinds are the app's workout names in lowercase.
pub fn classify(b: &Bout) -> (&'static str, f64) {
    let met = b.avg_met();
    let mut sorted = b.mets.clone();
    sorted.sort_by(|a, c| a.total_cmp(c));
    let p75 = sorted.get(sorted.len() * 3 / 4).copied().unwrap_or(met);
    let reserve = b.reserve;
    let stepping = b.stepping;
    let hard_heart = reserve.is_some_and(|r| r >= 0.55);
    let raised_heart = reserve.is_some_and(|r| r >= HR_ACTIVE_RESERVE);
    let steps_known = stepping.is_some();
    let on_feet = stepping.is_some_and(|s| s >= 0.4);
    let few_steps = stepping.is_some_and(|s| s < 0.2);

    // Running: sustained high movement.
    if met >= 7.0 || (p75 >= 8.0 && met >= 6.0) {
        let c: f64 = 0.6 + if hard_heart { 0.2 } else { 0.0 } + if on_feet { 0.1 } else { 0.0 };
        return ("running", c.min(0.9));
    }
    // Cycling: heart working, ring barely moving and no stepping.
    if raised_heart && met < 5.5 && (few_steps || (!steps_known && met < 3.5)) {
        return ("cycling", if few_steps { 0.6 } else { 0.4 });
    }
    // Walking: moderate movement while on your feet, or moderate movement with a
    // relaxed heart when steps aren't known.
    if (3.0..7.0).contains(&met) && (on_feet || (!steps_known && !hard_heart)) {
        let mut c: f64 = if on_feet { 0.75 } else { 0.5 };
        if hard_heart {
            c -= 0.15;
        }
        if b.minutes() >= 75 && met >= 4.0 {
            return ("hiking", 0.45);
        }
        return ("walking", c);
    }
    if met >= 3.0 && !raised_heart && !few_steps {
        return ("walking", 0.4);
    }
    ("other", 0.3)
}

/// Finds bouts since `since_minute`. `rhr` and `hrmax` enable heart-rate-led
/// minutes and the heart-rate part of the guess.
pub fn bouts(
    met: &Minutes,
    hr: &Minutes,
    gait: &Minutes,
    since_minute: i64,
    rhr: Option<f64>,
    hrmax: f64,
) -> Vec<Bout> {
    let reserve_of = |h: f64| rhr.map(|r| (h - r) / (hrmax - r).max(20.0));
    let active = |minute: i64, m: f64| {
        m >= ACTIVE_MET
            || (m >= HR_ACTIVE_MET
                && hr
                    .get(&minute)
                    .and_then(|h| reserve_of(*h))
                    .is_some_and(|r| r >= HR_ACTIVE_RESERVE))
    };
    let mut out = Vec::new();
    let mut cur: Option<Bout> = None;
    let finish = |b: Option<Bout>, out: &mut Vec<Bout>| {
        let Some(mut b) = b else { return };
        if b.minutes() < MIN_BOUT_MIN {
            return;
        }
        let hrs: Vec<f64> = (b.start..=b.end).filter_map(|m| hr.get(&m).copied()).collect();
        if hrs.len() >= 3 {
            b.avg_hr = Some(hrs.iter().sum::<f64>() / hrs.len() as f64);
            b.max_hr = hrs.iter().copied().fold(None, |a: Option<f64>, h| Some(a.map_or(h, |a| a.max(h))));
            if rhr.is_some() {
                let raised = hrs
                    .iter()
                    .filter(|h| reserve_of(**h).is_some_and(|r| r >= HR_ACTIVE_RESERVE))
                    .count();
                b.reserve = Some(raised as f64 / hrs.len() as f64);
                // also carry the average reserve when it's higher than the share
                if let Some(avg) = b.avg_hr.and_then(reserve_of) {
                    b.reserve = b.reserve.map(|s| s.max(avg));
                }
            }
        }
        if !gait.is_empty() {
            let gait_seen = gait.range(b.start - 120..=b.end + 120).next().is_some()
                || gait.range(..b.start).next_back().is_some_and(|(m, _)| b.start - m < 24 * 60);
            if gait_seen {
                let n = (b.start..=b.end).filter(|m| gait.get(m).is_some_and(|g| *g > 0.0)).count();
                b.stepping = Some(n as f64 / b.minutes() as f64);
            }
        }
        out.push(b);
    };
    for (&minute, &m) in met.range(since_minute..) {
        let on = active(minute, m);
        match (&mut cur, on) {
            (Some(b), true) if minute - b.end <= GAP_MIN => {
                b.end = minute;
                b.mets.push(m);
            }
            (Some(b), false) if minute - b.end <= GAP_MIN => {}
            _ => {
                finish(cur.take(), &mut out);
                if on {
                    cur = Some(Bout { start: minute, end: minute, mets: vec![m], ..Default::default() });
                }
            }
        }
    }
    finish(cur.take(), &mut out);
    out
}

/// Display name for a kind.
pub fn label(kind: &str) -> &'static str {
    match kind {
        "running" => "Running",
        "walking" => "Walking",
        "cycling" => "Cycling",
        "hiking" => "Hiking",
        _ => "Workout",
    }
}

/// Detected workouts as the view's JSON.
#[allow(clippy::too_many_arguments)]
pub fn detect(
    met: &Minutes,
    hr: &Minutes,
    gait: &Minutes,
    since_minute: i64,
    tz: f64,
    weight_kg: f64,
    kcal_factor: f64,
    rhr: Option<f64>,
    hrmax: f64,
) -> Vec<Value> {
    bouts(met, hr, gait, since_minute, rhr, hrmax)
        .into_iter()
        .map(|b| {
            let (kind, confidence) = classify(&b);
            let dur = b.minutes() as f64;
            let avg = b.avg_met();
            let unix_s = (b.start as f64 * 60.0) - tz * 3600.0;
            let kcal = b.mets.iter().map(|m| (m - 1.0).max(0.0)).sum::<f64>() * weight_kg * kcal_factor / 60.0;
            json!({
                "key": format!("auto:{}", b.start),
                "start_unix": unix_s,
                "end_unix": unix_s + dur * 60.0,
                "duration_min": dur,
                "avg_met": (avg * 10.0).round() / 10.0,
                "intensity": if avg >= 6.0 || b.reserve.is_some_and(|r| r >= 0.6) { "vigorous" } else { "moderate" },
                "kcal": kcal.round(),
                "kind": kind,
                "kind_label": label(kind),
                "confidence": (confidence * 100.0).round() / 100.0,
                "avg_hr": b.avg_hr.map(f64::round),
                "max_hr": b.max_hr.map(f64::round),
                "stepping": b.stepping.map(|s| (s * 100.0).round() / 100.0),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(map: &mut Minutes, from: i64, n: i64, v: f64) {
        for m in from..from + n {
            map.insert(m, v);
        }
    }

    #[test]
    fn tells_walks_runs_and_rides_apart() {
        let (rhr, hrmax) = (Some(55.0), 185.0);
        let mut met = Minutes::new();
        let mut hr = Minutes::new();
        let mut gait = Minutes::new();
        // quiet morning
        fill(&mut met, 0, 60, 1.2);
        // 30-minute walk: MET 4, stepping, HR ~100
        fill(&mut met, 60, 30, 4.0);
        fill(&mut hr, 60, 30, 100.0);
        fill(&mut gait, 60, 30, 3.0);
        fill(&mut met, 90, 60, 1.3);
        // 25-minute run: MET 9.5, HR 160
        fill(&mut met, 150, 25, 9.5);
        fill(&mut hr, 150, 25, 160.0);
        fill(&mut gait, 150, 25, 6.0);
        fill(&mut met, 175, 60, 1.3);
        // 40-minute ride: MET 2.6 at the ring, HR 140, no steps
        fill(&mut met, 235, 40, 2.6);
        fill(&mut hr, 235, 40, 140.0);
        fill(&mut met, 275, 60, 1.2);

        let found = bouts(&met, &hr, &gait, 0, rhr, hrmax);
        let kinds: Vec<&str> = found.iter().map(|b| classify(b).0).collect();
        assert_eq!(kinds, vec!["walking", "running", "cycling"], "{found:?}");
        assert_eq!(found[2].minutes(), 40);

        let v = detect(&met, &hr, &gait, 0, 0.0, 75.0, 1.0, rhr, hrmax);
        assert_eq!(v[0]["kind_label"], "Walking");
        assert_eq!(v[1]["intensity"], "vigorous");
        assert!(v[2]["confidence"].as_f64().unwrap() >= 0.5);
    }

    #[test]
    fn short_or_light_movement_is_not_a_workout() {
        let mut met = Minutes::new();
        fill(&mut met, 0, 8, 5.0); // too short
        fill(&mut met, 30, 40, 2.2); // light, no heart data
        assert!(bouts(&met, &Minutes::new(), &Minutes::new(), 0, Some(55.0), 185.0).is_empty());
    }

    #[test]
    fn without_heart_or_steps_it_still_guesses_from_movement() {
        let mut met = Minutes::new();
        fill(&mut met, 0, 35, 4.2);
        fill(&mut met, 100, 30, 8.5);
        let found = bouts(&met, &Minutes::new(), &Minutes::new(), 0, None, 185.0);
        let kinds: Vec<&str> = found.iter().map(|b| classify(b).0).collect();
        assert_eq!(kinds, vec!["walking", "running"]);
    }

    #[test]
    fn minute_heart_rate_and_steps_line_up_with_local_time() {
        // 10 beats at 1 s → 60 bpm in minute 0 (UTC), local tz −6 h
        let beats = vec![(6.0 * 3600.0, vec![1000.0; 10])];
        let hr = minute_hr(&beats, -6.0);
        assert_eq!(hr.get(&0), Some(&60.0));
        let g = minute_gait(&[6.0 * 3600.0 + 30.0, 6.0 * 3600.0 + 50.0], -6.0);
        assert_eq!(g.get(&0), Some(&2.0));
    }
}
