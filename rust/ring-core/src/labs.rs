//! Lab results you enter, and glucose readings from a glucose monitor (through
//! Health Connect) or entered by hand.
//!
//! Lab ranges are typical adult reference ranges in US units; every lab prints its
//! own range on the report, and that one wins. Glucose follows the international
//! consensus on continuous glucose monitoring (Battelino et al., Diabetes Care 2019):
//! time in range 70–180 mg/dL, time below 70, time above 180, glucose management
//! indicator (Bergenstal et al., 2018) and coefficient of variation.

use crate::journal::Measure;
use serde_json::{json, Value};

pub struct Marker {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub group: &'static str,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

const fn m(key: &'static str, label: &'static str, unit: &'static str, group: &'static str, low: Option<f64>, high: Option<f64>) -> Marker {
    Marker { key, label, unit, group, low, high }
}

/// Default ranges. Markers whose range differs for men and women are listed in
/// [`by_sex`] (these defaults are then the span of both, for when sex isn't known).
pub const MARKERS: &[Marker] = &[
    m("ldl", "LDL cholesterol", "mg/dL", "Heart", None, Some(99.0)),
    m("hdl", "HDL cholesterol", "mg/dL", "Heart", Some(40.0), None),
    m("total_chol", "Total cholesterol", "mg/dL", "Heart", None, Some(199.0)),
    m("triglycerides", "Triglycerides", "mg/dL", "Heart", None, Some(149.0)),
    m("apob", "ApoB", "mg/dL", "Heart", None, Some(89.0)),
    m("lpa", "Lp(a)", "mg/dL", "Heart", None, Some(29.0)),
    m("hscrp", "hs-CRP", "mg/L", "Heart", None, Some(2.9)),
    m("glucose_fasting", "Fasting glucose", "mg/dL", "Metabolic", Some(70.0), Some(99.0)),
    m("hba1c", "HbA1c", "%", "Metabolic", None, Some(5.6)),
    m("insulin", "Fasting insulin", "µIU/mL", "Metabolic", Some(2.6), Some(24.9)),
    m("alt", "ALT", "U/L", "Liver & kidney", None, Some(44.0)),
    m("ast", "AST", "U/L", "Liver & kidney", None, Some(40.0)),
    m("creatinine", "Creatinine", "mg/dL", "Liver & kidney", Some(0.59), Some(1.35)),
    m("egfr", "eGFR", "mL/min/1.73m²", "Liver & kidney", Some(60.0), None),
    m("hemoglobin", "Hemoglobin", "g/dL", "Blood & hormones", Some(11.6), Some(16.6)),
    m("ferritin", "Ferritin", "ng/mL", "Blood & hormones", Some(11.0), Some(336.0)),
    m("vitd", "Vitamin D (25-OH)", "ng/mL", "Blood & hormones", Some(30.0), Some(100.0)),
    m("tsh", "TSH", "mIU/L", "Blood & hormones", Some(0.4), Some(4.5)),
];

/// Sex-specific ranges `(men, women)`: HDL per the AHA/NCEP cut-offs, the rest
/// Mayo Clinic Laboratories' adult reference ranges.
fn by_sex(key: &str) -> Option<((Option<f64>, Option<f64>), (Option<f64>, Option<f64>))> {
    Some(match key {
        "hdl" => ((Some(40.0), None), (Some(50.0), None)),
        "creatinine" => ((Some(0.74), Some(1.35)), (Some(0.59), Some(1.04))),
        "hemoglobin" => ((Some(13.2), Some(16.6)), (Some(11.6), Some(15.0))),
        "ferritin" => ((Some(24.0), Some(336.0)), (Some(11.0), Some(307.0))),
        _ => return None,
    })
}

/// Other units a marker can be entered in, with their range. Lp(a) is reported
/// either by mass (mg/dL) or by particle count (nmol/L); the two don't convert
/// exactly, so each keeps its own cut-off (30 mg/dL, 75 nmol/L).
fn alt_units(key: &str) -> &'static [(&'static str, Option<f64>, Option<f64>)] {
    match key {
        "lpa" => &[("nmol/L", None, Some(74.0))],
        _ => &[],
    }
}

pub fn marker(key: &str) -> Option<&'static Marker> {
    MARKERS.iter().find(|m| m.key == key)
}

/// `(low, high, unit)` for a marker, a unit it was entered in and your sex
/// (`Some(true)` = female, `None` = unknown).
pub fn range(m: &Marker, unit: &str, female: Option<bool>) -> (Option<f64>, Option<f64>, &'static str) {
    if let Some(&(u, l, h)) = alt_units(m.key).iter().find(|(u, _, _)| *u == unit) {
        return (l, h, u);
    }
    match (by_sex(m.key), female) {
        (Some((men, _)), Some(false)) => (men.0, men.1, m.unit),
        (Some((_, women)), Some(true)) => (women.0, women.1, m.unit),
        _ => (m.low, m.high, m.unit),
    }
}

fn range_text(low: Option<f64>, high: Option<f64>, unit: &str) -> String {
    let f = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x}") };
    match (low, high) {
        (Some(l), Some(h)) => format!("{}–{} {}", f(l), f(h), unit),
        (None, Some(h)) => format!("up to {} {}", f(h), unit),
        (Some(l), None) => format!("{} or more {}", f(l), unit),
        _ => String::new(),
    }
}

fn status(low: Option<f64>, high: Option<f64>, v: f64) -> &'static str {
    if high.is_some_and(|h| v > h) {
        "high"
    } else if low.is_some_and(|l| v < l) {
        "low"
    } else {
        "in_range"
    }
}

/// Lab results grouped by marker. Ranges follow the unit of each result and, where
/// they differ, your sex (`female`: `None` when unknown).
pub fn labs(rows: &[Measure], female: Option<bool>) -> Value {
    let mut out = Vec::new();
    for mk in MARKERS {
        let kind = format!("lab:{}", mk.key);
        let mut hist: Vec<&Measure> = rows.iter().filter(|r| r.kind == kind).collect();
        if hist.is_empty() {
            continue;
        }
        hist.sort_by_key(|r| r.unix);
        let unit_of = |r: &Measure| if r.unit.is_empty() { mk.unit.to_string() } else { r.unit.clone() };
        let last = hist[hist.len() - 1];
        let (lo, hi, unit) = range(mk, &unit_of(last), female);
        // change only between results in the same unit
        let prev = hist[..hist.len() - 1].iter().rev().find(|r| unit_of(r) == unit_of(last)).copied();
        out.push(json!({
            "key": mk.key,
            "label": mk.label,
            "unit": unit,
            "group": mk.group,
            "range": range_text(lo, hi, unit),
            "sex_specific": by_sex(mk.key).is_some() && female.is_some(),
            "latest": last.value,
            "unix": last.unix,
            "status": status(lo, hi, last.value),
            "previous": prev.map(|p| p.value),
            "change": prev.map(|p| ((last.value - p.value) * 100.0).round() / 100.0),
            "history": hist
                .iter()
                .map(|r| {
                    let (l, h, u) = range(mk, &unit_of(r), female);
                    json!({ "id": r.id, "unix": r.unix, "value": r.value, "unit": u, "status": status(l, h, r.value) })
                })
                .collect::<Vec<_>>(),
        }));
    }
    let catalog: Vec<Value> = MARKERS
        .iter()
        .map(|m| {
            let (lo, hi, u) = range(m, m.unit, female);
            let units: Vec<Value> = std::iter::once(json!({ "unit": m.unit, "range": range_text(lo, hi, u) }))
                .chain(alt_units(m.key).iter().map(|(u, l, h)| json!({ "unit": u, "range": range_text(*l, *h, u) })))
                .collect();
            json!({ "key": m.key, "label": m.label, "unit": m.unit, "group": m.group, "range": range_text(lo, hi, u), "units": units })
        })
        .collect();
    let flagged = out.iter().filter(|v| v["status"] != "in_range").count();
    json!({ "markers": out, "catalog": catalog, "flagged": flagged, "sex_known": female.is_some() })
}

/// Glucose over the last 14 days. `meals` are `(unix, label)` of tags that mention a
/// meal, for the rise after each.
pub fn glucose(rows: &[Measure], meals: &[(f64, String)], tz: f64, now: f64) -> Value {
    let since = now - 14.0 * 86_400.0;
    let mut g: Vec<(f64, f64)> = rows
        .iter()
        .filter(|r| r.kind == "glucose" && (r.unix as f64) >= since && (20.0..=600.0).contains(&r.value))
        .map(|r| (r.unix as f64, r.value))
        .collect();
    g.sort_by(|a, b| a.0.total_cmp(&b.0));
    g.dedup_by(|a, b| (a.0 - b.0).abs() < 1.0);
    if g.is_empty() {
        return json!({ "available": false });
    }
    let vals: Vec<f64> = g.iter().map(|x| x.1).collect();
    let n = vals.len() as f64;
    let mean = vals.iter().sum::<f64>() / n;
    let sd = (vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
    // a monitor reads every 1–15 minutes; finger sticks are a handful a day
    let span_h = (g[g.len() - 1].0 - g[0].0) / 3600.0;
    let continuous = g.len() >= 96 && n / span_h.max(1.0) >= 2.0;
    let pct = |f: &dyn Fn(f64) -> bool| (vals.iter().filter(|v| f(**v)).count() as f64 / n * 100.0).round();
    let local_day = |t: f64| ((t + tz * 3600.0) / 86_400.0).floor() as i64;
    let today = local_day(now);
    // today's curve as 15-minute means, local minutes since midnight
    let mut curve: std::collections::BTreeMap<i64, (f64, u32)> = std::collections::BTreeMap::new();
    for (t, v) in g.iter().filter(|(t, _)| local_day(*t) == today) {
        let minute = (((t + tz * 3600.0).rem_euclid(86_400.0)) / 60.0) as i64;
        let e = curve.entry(minute / 15 * 15).or_default();
        e.0 += v;
        e.1 += 1;
    }
    // per day: mean and time in range
    let mut days: std::collections::BTreeMap<i64, Vec<f64>> = std::collections::BTreeMap::new();
    for (t, v) in &g {
        days.entry(local_day(*t)).or_default().push(*v);
    }
    let daily: Vec<Value> = days
        .iter()
        .map(|(d, v)| {
            let m = v.iter().sum::<f64>() / v.len() as f64;
            let tir = v.iter().filter(|x| (70.0..=180.0).contains(*x)).count() as f64 / v.len() as f64 * 100.0;
            json!({ "day": d, "mean": m.round(), "tir": tir.round(), "n": v.len() })
        })
        .collect();
    // rise after meals: peak in the 2 hours after vs. the 30 minutes before
    let responses: Vec<Value> = meals
        .iter()
        .filter(|(t, _)| *t >= since && *t <= now - 2.0 * 3600.0)
        .filter_map(|(t, label)| {
            let before: Vec<f64> = g.iter().filter(|(x, _)| *x >= t - 1800.0 && *x <= *t).map(|x| x.1).collect();
            let after: Vec<(f64, f64)> = g.iter().filter(|(x, _)| *x > *t && *x <= t + 7200.0).copied().collect();
            if before.is_empty() || after.len() < 4 {
                return None;
            }
            let base = before.iter().sum::<f64>() / before.len() as f64;
            let (pt, peak) = after.iter().copied().fold((0.0, f64::MIN), |a, b| if b.1 > a.1 { b } else { a });
            let back = after.iter().find(|(x, v)| *x > pt && *v <= base + 10.0).map(|(x, _)| (x - t) / 60.0);
            Some(json!({
                "unix": t, "label": label, "baseline": base.round(), "peak": peak.round(),
                "rise": (peak - base).round(), "peak_min": ((pt - t) / 60.0).round(), "back_min": back.map(f64::round),
            }))
        })
        .collect();
    json!({
        "available": true,
        "continuous": continuous,
        "readings": g.len(),
        "days": days.len(),
        "mean": mean.round(),
        "tir": pct(&|v| (70.0..=180.0).contains(&v)),
        "above": pct(&|v| v > 180.0),
        "below": pct(&|v| v < 70.0),
        "gmi": continuous.then(|| ((3.31 + 0.02392 * mean) * 10.0).round() / 10.0),
        "cv": continuous.then(|| (sd / mean * 100.0).round()),
        "latest": { "unix": g[g.len() - 1].0, "value": g[g.len() - 1].1 },
        "today": curve.iter().map(|(m, (s, c))| json!([m, (s / *c as f64).round()])).collect::<Vec<_>>(),
        "daily": daily,
        "meals": responses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab(kind: &str, unix: i64, value: f64) -> Measure {
        Measure { id: unix, unix, kind: kind.into(), value, ..Default::default() }
    }

    #[test]
    fn labs_take_the_latest_value_and_flag_it() {
        let rows = vec![lab("lab:ldl", 100, 132.0), lab("lab:ldl", 200, 118.0), lab("lab:vitd", 200, 24.0), lab("lab:hdl", 200, 55.0)];
        let v = labs(&rows, None);
        let ms = v["markers"].as_array().unwrap();
        let ldl = ms.iter().find(|m| m["key"] == "ldl").unwrap();
        assert_eq!(ldl["latest"], 118.0);
        assert_eq!(ldl["change"], -14.0);
        assert_eq!(ldl["status"], "high");
        assert_eq!(ldl["range"], "up to 99 mg/dL");
        let d = ms.iter().find(|m| m["key"] == "vitd").unwrap();
        assert_eq!(d["status"], "low");
        assert_eq!(ms.iter().find(|m| m["key"] == "hdl").unwrap()["status"], "in_range");
        assert_eq!(v["flagged"], 2);
        let st = |key: &str, v: f64, female: Option<bool>| {
            let (l, h, _) = range(marker(key).unwrap(), marker(key).unwrap().unit, female);
            status(l, h, v)
        };
        assert_eq!(st("hba1c", 5.6, None), "in_range");
        assert_eq!(st("hba1c", 5.7, None), "high");
        assert_eq!(st("ldl", 99.0, None), "in_range");
        // sex-specific ranges
        assert_eq!(st("hdl", 45.0, Some(false)), "in_range");
        assert_eq!(st("hdl", 45.0, Some(true)), "low");
        assert_eq!(st("hemoglobin", 12.5, Some(false)), "low");
        assert_eq!(st("hemoglobin", 12.5, Some(true)), "in_range");
        let men = labs(&rows, Some(false));
        assert_eq!(men["markers"].as_array().unwrap().iter().find(|m| m["key"] == "hdl").unwrap()["sex_specific"], true);
        // Lp(a) in nmol/L uses its own cut-off, and change isn't computed across units
        let lpa = vec![
            Measure { id: 1, unix: 100, kind: "lab:lpa".into(), value: 25.0, unit: "mg/dL".into(), ..Default::default() },
            Measure { id: 2, unix: 200, kind: "lab:lpa".into(), value: 60.0, unit: "nmol/L".into(), ..Default::default() },
        ];
        let v2 = labs(&lpa, None);
        let m = &v2["markers"][0];
        assert_eq!(m["unit"], "nmol/L");
        assert_eq!(m["status"], "in_range");
        assert_eq!(m["range"], "up to 74 nmol/L");
        assert!(m["change"].is_null());
        assert_eq!(v2["catalog"][5]["units"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn glucose_from_a_monitor() {
        let now = 20_000.0 * 86_400.0 + 20.0 * 3600.0;
        // 3 days every 5 minutes: 100 mg/dL, 160 for an hour after a meal at noon, 60 for 30 minutes at 3 am
        let mut rows = Vec::new();
        let start = now - 3.0 * 86_400.0;
        let mut t = start;
        while t < now {
            let h = ((t / 3600.0) % 24.0 + 24.0) % 24.0;
            let v = if (12.25..13.25).contains(&h) { 160.0 } else if (3.0..3.5).contains(&h) { 60.0 } else { 100.0 };
            rows.push(Measure { unix: t as i64, kind: "glucose".into(), value: v, ..Default::default() });
            t += 300.0;
        }
        let meal = (now - 8.0 * 3600.0, "Big meal".to_string()); // noon today (UTC)
        let v = glucose(&rows, &[meal], 0.0, now);
        assert_eq!(v["available"], true);
        assert_eq!(v["continuous"], true);
        assert!(v["tir"].as_f64().unwrap() >= 97.0, "{}", v["tir"]);
        assert!(v["below"].as_f64().unwrap() >= 1.0);
        assert!((5.4..5.9).contains(&v["gmi"].as_f64().unwrap()), "{}", v["gmi"]);
        let m = &v["meals"][0];
        assert_eq!(m["rise"], 60.0, "{m}");
        assert!(m["back_min"].as_f64().unwrap() <= 80.0);
        assert!(!v["today"].as_array().unwrap().is_empty());
        assert_eq!(glucose(&[], &[], 0.0, now)["available"], false);
    }
}
