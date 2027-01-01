//! Health Radar: a long-term look at three areas, each against your own history.
//!
//! * **Short-term strain** — the symptom radar (temperature, resting heart rate and
//!   HRV over the last few days).
//! * **Nighttime breathing** — breathing disturbances per hour over 30 nights
//!   (Oura's index from your history, or this app's estimate, see `breathing`).
//! * **Heart strain** — 30-day resting heart rate and HRV against your usual, plus
//!   any blood-pressure readings you enter from a cuff.
//!
//! None of this diagnoses anything; each area says when a pattern is worth watching
//! or worth raising with a doctor.

use crate::journal::Measure;
use serde_json::{json, Value};

pub const OK: &str = "ok";
pub const WATCH: &str = "watch";
pub const ATTENTION: &str = "attention";

fn rank(s: &str) -> u8 {
    match s {
        ATTENTION => 2,
        WATCH => 1,
        _ => 0,
    }
}

fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    Some(if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 })
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// `[[ymd, value], …]` → `(day, value)`.
pub fn points(trend: &Value) -> Vec<(i64, f64)> {
    trend
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let ymd = p[0].as_str()?;
                    let mut it = ymd.split('-');
                    let y: i64 = it.next()?.parse().ok()?;
                    let m: u32 = it.next()?.parse().ok()?;
                    let d: u32 = it.next()?.parse().ok()?;
                    Some((oura_summary::days_from_civil(y, m, d), p[1].as_f64()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn window(p: &[(i64, f64)], from: i64, to: i64) -> Vec<f64> {
    p.iter().filter(|(d, _)| *d > from && *d <= to).map(|x| x.1).collect()
}

pub fn bdi_band(v: f64) -> &'static str {
    if v < 5.0 {
        "Few disturbances"
    } else if v < 15.0 {
        "Some disturbances"
    } else if v < 30.0 {
        "Frequent disturbances"
    } else {
        "Very frequent disturbances"
    }
}

/// 30 nights of breathing disturbances per hour. `estimated` says the values are the
/// app's own (anchored to your Oura history when `anchored`).
pub fn breathing(bdi: &[(i64, f64)], today: i64, estimated: bool, anchored: bool) -> Value {
    let recent = window(bdi, today - 30, today);
    if recent.len() < 7 {
        return json!({ "available": false, "nights": recent.len(), "needed": 7 });
    }
    let med = median(&recent).unwrap_or(0.0);
    let frequent = recent.iter().filter(|v| **v >= 15.0).count();
    let very = recent.iter().filter(|v| **v >= 30.0).count();
    let share = frequent as f64 / recent.len() as f64;
    let status = if (med >= 15.0 && recent.len() >= 14) || very as f64 / recent.len() as f64 >= 0.3 {
        ATTENTION
    } else if med >= 5.0 || share >= 0.2 {
        WATCH
    } else {
        OK
    };
    let before = window(bdi, today - 90, today - 30);
    let trend = median(&before).filter(|_| before.len() >= 14).map(|b| {
        if med >= b + 3.0 && med >= b * 1.3 {
            "rising"
        } else if med <= b - 3.0 && med <= b * 0.7 {
            "falling"
        } else {
            "steady"
        }
    });
    let summary = match status {
        ATTENTION => "Breathing disturbances have been frequent on most nights. If you also snore loudly, wake up gasping or feel sleepy during the day, it's worth asking a doctor about a sleep evaluation.",
        WATCH => "Some nights show more breathing disturbances than is typical. Alcohol, a cold, allergies or sleeping on your back can raise it; keep an eye on whether it settles.",
        _ => "Your breathing has been steady through the night.",
    };
    json!({
        "available": true,
        "status": status,
        "median": r1(med),
        "band": bdi_band(med),
        "nights": recent.len(),
        "frequent_nights": frequent,
        "trend": trend,
        "summary": summary,
        "estimated": estimated,
        "experimental": estimated,
        "anchored": anchored,
        "series": bdi.iter().filter(|(d, _)| *d > today - 30).map(|(d, v)| json!([d, r1(*v)])).collect::<Vec<_>>(),
    })
}

/// Blood-pressure category of an average reading (2017 ACC/AHA categories).
pub fn bp_category(sys: f64, dia: f64) -> (&'static str, &'static str) {
    if sys >= 140.0 || dia >= 90.0 {
        ("stage2", "High (stage 2)")
    } else if sys >= 130.0 || dia >= 80.0 {
        ("stage1", "High (stage 1)")
    } else if sys >= 120.0 {
        ("elevated", "Elevated")
    } else {
        ("normal", "Normal")
    }
}

/// Resting heart rate and HRV over 30 days against days 31–180, plus cuff readings.
pub fn heart(rhr: &[(i64, f64)], hrv: &[(i64, f64)], bp: &[Measure], today: i64, now_unix: f64) -> Value {
    let rhr_now = window(rhr, today - 30, today);
    let rhr_base = window(rhr, today - 180, today - 30);
    let hrv_now = window(hrv, today - 30, today);
    let hrv_base = window(hrv, today - 180, today - 30);
    // rounded as shown, so a value on the screen and its flag always agree
    let rhr_delta = (rhr_now.len() >= 10 && rhr_base.len() >= 14)
        .then(|| median(&rhr_now).zip(median(&rhr_base)).map(|(a, b)| r1(a - b)))
        .flatten();
    let hrv_pct = (hrv_now.len() >= 10 && hrv_base.len() >= 14)
        .then(|| median(&hrv_now).zip(median(&hrv_base)).filter(|(_, b)| *b > 0.0).map(|(a, b)| ((a / b - 1.0) * 100.0).round()))
        .flatten();

    let mut signals: Vec<String> = Vec::new();
    let mut status = OK;
    if let Some(d) = rhr_delta.filter(|d| *d >= 3.0) {
        signals.push(format!("Resting heart rate has been {} bpm above your usual for the past month.", d.round()));
        status = WATCH;
    }
    if let Some(p) = hrv_pct.filter(|p| *p <= -15.0) {
        signals.push(format!("HRV has been {}% below your usual for the past month.", (-p).round()));
        status = if status == WATCH { ATTENTION } else { WATCH };
    }

    let recent: Vec<&Measure> = bp
        .iter()
        .filter(|m| m.kind == "bp" && m.value2.is_some() && (m.unix as f64) > now_unix - 30.0 * 86_400.0)
        .collect();
    let bp_json = if recent.is_empty() {
        Value::Null
    } else {
        let sys = recent.iter().map(|m| m.value).sum::<f64>() / recent.len() as f64;
        let dia = recent.iter().filter_map(|m| m.value2).sum::<f64>() / recent.len() as f64;
        let (key, label) = bp_category(sys, dia);
        let enough = recent.len() >= 3;
        if enough {
            match key {
                "stage2" => {
                    signals.push(format!("Your cuff readings average {}/{} mmHg, in the high (stage 2) range. Share them with a doctor.", sys.round(), dia.round()));
                    status = ATTENTION;
                }
                "stage1" => {
                    signals.push(format!("Your cuff readings average {}/{} mmHg, in the high (stage 1) range.", sys.round(), dia.round()));
                    if rank(status) < 1 {
                        status = WATCH;
                    }
                }
                "elevated" => {
                    signals.push(format!("Your cuff readings average {}/{} mmHg, slightly above normal.", sys.round(), dia.round()));
                    if rank(status) < 1 {
                        status = WATCH;
                    }
                }
                _ => {}
            }
        }
        let severe = recent.iter().any(|m| m.value >= 180.0 || m.value2.is_some_and(|d| d >= 120.0));
        if severe {
            status = ATTENTION;
        }
        json!({
            "readings": recent.len(),
            "avg_sys": sys.round(),
            "avg_dia": dia.round(),
            "category": if enough { key } else { "too_few" },
            "label": if enough { label } else { "Add a few more readings" },
            "severe": severe,
            "latest": recent.last().map(|m| m.to_json()),
        })
    };

    let available = rhr_delta.is_some() || hrv_pct.is_some() || !bp_json.is_null();
    if !available {
        return json!({ "available": false, "needed": "About 6 weeks of nights, or a few cuff readings" });
    }
    let summary = match status {
        ATTENTION => "Several signs point to your heart working harder than usual. Worth raising with a doctor, especially with high cuff readings.",
        WATCH => "One sign has moved away from your usual. Poor sleep, stress, illness, alcohol or a training block can do this; see whether it settles.",
        _ => "Resting heart rate and HRV are in line with your usual.",
    };
    json!({
        "available": true,
        "status": status,
        "rhr_delta": rhr_delta,
        "rhr_now": median(&rhr_now).map(r1),
        "hrv_pct": hrv_pct,
        "hrv_now": median(&hrv_now).map(r1),
        "signals": signals,
        "summary": summary,
        "bp": bp_json,
    })
}

fn symptom_status(s: &Value) -> Option<&'static str> {
    if !s["available"].as_bool().unwrap_or(false) {
        return None;
    }
    Some(match s["status"].as_str().unwrap_or("") {
        "MAJOR_SIGNS" => ATTENTION,
        "MINOR_SIGNS" => WATCH,
        _ => OK,
    })
}

/// The whole radar. `trends` is the view's trends object (`rhr`, `hrv`, `bdi`).
pub fn build(trends: &Value, symptoms: &Value, bp: &[Measure], today: i64, now_unix: f64, breathing_estimated: bool, breathing_anchored: bool) -> Value {
    let b = breathing(&points(&trends["bdi"]), today, breathing_estimated, breathing_anchored);
    let h = heart(&points(&trends["rhr"]), &points(&trends["hrv"]), bp, today, now_unix);
    let s = symptom_status(symptoms);
    let statuses: Vec<&str> = [s, b["status"].as_str(), h["status"].as_str()].into_iter().flatten().collect();
    let overall = statuses.iter().copied().max_by_key(|x| rank(x));
    let headline = match overall {
        Some(ATTENTION) => "Something is worth a closer look",
        Some(WATCH) => "One area is worth watching",
        Some(_) => "No patterns worth noting",
        None => "Still learning your baselines",
    };
    json!({
        "status": overall,
        "headline": headline,
        "strain": { "available": s.is_some(), "status": s, "symptom_status": symptoms["status"] },
        "breathing": b,
        "heart": h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(today: i64, days: i64, f: impl Fn(i64) -> f64) -> Vec<(i64, f64)> {
        (0..days).map(|i| (today - i, f(i))).collect()
    }

    #[test]
    fn breathing_levels() {
        let t = 20_000;
        let calm = breathing(&series(t, 30, |_| 3.0), t, false, false);
        assert_eq!(calm["status"], OK);
        let some = breathing(&series(t, 30, |i| if i % 3 == 0 { 20.0 } else { 8.0 }), t, false, false);
        assert_eq!(some["status"], WATCH);
        assert_eq!(some["band"], "Some disturbances");
        let many = breathing(&series(t, 30, |_| 22.0), t, true, true);
        assert_eq!(many["status"], ATTENTION);
        assert_eq!(many["estimated"], true);
        assert_eq!(breathing(&series(t, 5, |_| 3.0), t, false, false)["available"], false);
        // rising against the two months before
        let rising = breathing(&series(t, 90, |i| if i < 30 { 12.0 } else { 4.0 }), t, false, false);
        assert_eq!(rising["trend"], "rising");
    }

    #[test]
    fn heart_strain_signals_and_cuff_readings() {
        let t = 20_000;
        let rhr = series(t, 120, |i| if i < 30 { 60.0 } else { 55.0 });
        let hrv = series(t, 120, |i| if i < 30 { 40.0 } else { 50.0 });
        let h = heart(&rhr, &hrv, &[], t, 0.0);
        assert_eq!(h["status"], ATTENTION);
        assert_eq!(h["rhr_delta"], 5.0);
        assert_eq!(h["hrv_pct"], -20.0);
        assert_eq!(h["signals"].as_array().unwrap().len(), 2);

        let steady = series(t, 120, |_| 55.0);
        let now = (t * 86_400) as f64;
        let bp: Vec<Measure> = (0..4)
            .map(|i| Measure { unix: now as i64 - i * 86_400, kind: "bp".into(), value: 134.0, value2: Some(84.0), ..Default::default() })
            .collect();
        let h2 = heart(&steady, &series(t, 120, |_| 50.0), &bp, t, now);
        assert_eq!(h2["status"], WATCH);
        assert_eq!(h2["bp"]["category"], "stage1");
        assert_eq!(bp_category(118.0, 76.0).0, "normal");
        assert_eq!(bp_category(125.0, 78.0).0, "elevated");
        assert_eq!(bp_category(150.0, 85.0).0, "stage2");

        assert_eq!(heart(&[], &[], &[], t, now)["available"], false);
    }

    #[test]
    fn the_radar_takes_the_worst_area() {
        let t = 20_000;
        let ymd = |d: i64| {
            let (y, m, dd) = oura_summary::civil(d);
            format!("{y:04}-{m:02}-{dd:02}")
        };
        let tr = |f: &dyn Fn(i64) -> f64| Value::Array((0..60).map(|i| json!([ymd(t - i), f(i)])).collect());
        let trends = json!({ "bdi": tr(&|_| 9.0), "rhr": tr(&|_| 55.0), "hrv": tr(&|_| 50.0) });
        let v = build(&trends, &json!({ "available": true, "status": "NO_SIGNS" }), &[], t, (t * 86_400) as f64, false, false);
        assert_eq!(v["status"], WATCH);
        assert_eq!(v["breathing"]["status"], WATCH);
        assert_eq!(v["strain"]["status"], OK);
        let none = build(&json!({}), &json!({}), &[], t, 0.0, false, false);
        assert_eq!(none["headline"], "Still learning your baselines");
    }
}
