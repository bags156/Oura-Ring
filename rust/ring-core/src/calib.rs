//! Per-user calibration against your own Oura history.
//!
//! Oura's scores are deterministic functions of nightly/daily metrics (open_oura's
//! `docs/algorithms/score-weights.md`: final = Σ wᵢ·subᵢ / 100, each sub-score a curve
//! of one or a few raw metrics). An Oura data export pairs every day's raw metrics
//! with Oura's own sub-scores and final scores, so we can *learn your curves*:
//!
//! * one shared feature set ([`engineer`]) computed identically for imported Oura
//!   days and for days measured by this app, so a curve fitted on Oura's history
//!   applies unchanged to ring data;
//! * isotonic (monotone), binned-empirical and linear curves, chosen per contributor
//!   by blocked cross-validation — and only used when they beat the built-in curve on
//!   *your* data;
//! * combiner weights re-fitted by non-negative least squares on the simplex;
//! * a per-user steps model (MET → cadence) fitted to Oura's step counts, a calorie
//!   factor, your personalised activity goal, a VO₂max anchor, daytime-stress
//!   targets, resilience levels and a sleep-stage distribution alignment.
//!
//! Every fitted piece reports its own held-out error next to the built-in default's,
//! which is what the app shows on the calibration screen.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ── shared day record ────────────────────────────────────────────────────────

/// Tolerances (bpm above the night's minimum) for "heart rate has stabilised" —
/// the Recovery Index input. Calibration picks the one that explains your history.
pub const RECOVERY_TOLS: [f64; 4] = [0.0, 2.0, 4.0, 6.0];
const RECOVERY_KEYS: [&str; 4] = [
    "recovery_h_0",
    "recovery_h_2",
    "recovery_h_4",
    "recovery_h_6",
];
/// Minutes of medium+high activity that make a "training day" (calibrated choice).
const TRAIN_T: [f64; 3] = [15.0, 30.0, 45.0];
const TRAIN_KEYS: [&str; 3] = ["train_days7_15", "train_days7_30", "train_days7_45"];

/// MET knots of the steps model (steps/min at each knot, linear in between).
pub const MET_KNOTS: [f64; 12] = [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0];
/// Default cadence (steps/min) at each knot, for minute METs on Oura's scale.
///
/// Oura's minute METs run higher than the lab tables walking cadences are anchored on
/// (CADENCE-Adults: ≈100 spm at 3 METs): sitting and fidgeting already read 1–1.5, light
/// non-walking movement fills 1.5–3, and brisk walking often reads 5–7. So: no steps below
/// 1.5 METs, a few from 1.5 to 2.5, a walking ramp from 3 to 4, a walking plateau of about
/// 90–115 spm up to 8, and running cadences only from 10. Checked against real Oura days,
/// this cut the median daily error from about 160 % (the earlier curve, which put steps on
/// sitting minutes and running cadences on brisk walks) to about 20 %; a user's own curve
/// (see `fit_steps`) takes over once it does better on held-out days.
pub const DEFAULT_CADENCE: [f64; 12] = [
    0.0, 0.0, 3.0, 12.0, 35.0, 60.0, 75.0, 90.0, 100.0, 115.0, 140.0, 165.0,
];

/// One day — the sleep that ended on it (wake date) and the activity of that local
/// calendar day — from either source. All durations are minutes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Day {
    pub day: i64,
    #[serde(default)]
    pub imported: bool,
    // sleep
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_sleep_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rem_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deep_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awake_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_bed_min: Option<f64>,
    /// ring-only restfulness inputs
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waso_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awakenings: Option<f64>,
    /// Local clock hour of the main sleep's bedtime, in [12, 36) (so 01:00 → 25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed_start_h: Option<f64>,
    /// Local clock hour of waking, in [0, 24).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed_end_h: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowest_hr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_hrv: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_dev: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breath: Option<f64>,
    /// Breathing disturbances an hour (Oura's index, or the app's own on Oura's scale).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bdi: Option<f64>,
    /// Hours from heart-rate stabilisation to waking, per [`RECOVERY_TOLS`].
    #[serde(default)]
    pub recovery_h: [Option<f64>; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_score: Option<f64>,
    // activity
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_kcal: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_kcal: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_kcal: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_inactive: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub medium_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_min: Option<f64>,
    /// Σ MET over minutes ≥ 3 METs (Oura's medium + high "MET minutes").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub train_met_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness_score: Option<f64>,
    // stress
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stressed_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_min: Option<f64>,
    // imported only: Oura's own outputs ("sleep", "sleep.total_sleep", "readiness", …,
    // "resilience_level" 1–5, "resilience.stress", "vo2max", "activity")
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub oura: BTreeMap<String, f64>,
    /// imported only: Σ over the day's minutes of the MET hat-basis (see [`met_basis_add`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub met_basis: Option<Vec<f64>>,
    /// imported only: 15-minute average MET by clock time (96 slots)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub met_15: Vec<Option<f64>>,
    /// imported only: Σ max(MET − 1, 0) / 60 over the day (kcal per kg of body mass).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kcal_per_kg: Option<f64>,
}

/// Spread one minute at `met` over the two neighbouring knots of [`MET_KNOTS`].
pub fn met_basis_add(b: &mut [f64], met: f64) {
    let m = met.clamp(MET_KNOTS[0], MET_KNOTS[MET_KNOTS.len() - 1]);
    for k in 0..MET_KNOTS.len() - 1 {
        if m <= MET_KNOTS[k + 1] {
            let t = (m - MET_KNOTS[k]) / (MET_KNOTS[k + 1] - MET_KNOTS[k]);
            b[k] += 1.0 - t;
            b[k + 1] += t;
            return;
        }
    }
}

pub fn steps_from_basis(basis: &[f64], cadence: &[f64]) -> f64 {
    basis.iter().zip(cadence).map(|(b, c)| b * c).sum()
}

/// Hours from the moment a night's (smoothed) heart rate first comes within `tol`
/// bpm of its minimum to `end`. `hr` is `(t, bpm)` in any consistent seconds clock.
pub fn recovery_hours(hr: &[(f64, f64)], end: f64, tol: f64) -> Option<f64> {
    if hr.len() < 8 {
        return None;
    }
    let vals: Vec<f64> = hr.iter().map(|p| p.1).collect();
    let sm: Vec<f64> = (0..vals.len())
        .map(|i| {
            let lo = i.saturating_sub(2);
            let hi = (i + 3).min(vals.len());
            median(&vals[lo..hi]).unwrap_or(vals[i])
        })
        .collect();
    let min = sm.iter().copied().fold(f64::INFINITY, f64::min);
    let i = sm.iter().position(|&v| v <= min + tol)?;
    Some(((end - hr[i].0) / 3600.0).max(0.0))
}

// ── small maths ──────────────────────────────────────────────────────────────

pub fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

pub fn median(v: &[f64]) -> Option<f64> {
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

/// Linear interpolation through sorted `xs`, clamped at both ends.
pub fn interp(x: f64, xs: &[f64], ys: &[f64]) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    if x <= xs[0] {
        return ys[0];
    }
    for i in 1..xs.len() {
        if x <= xs[i] {
            let (x0, x1) = (xs[i - 1], xs[i]);
            if (x1 - x0).abs() < 1e-12 {
                return ys[i];
            }
            return ys[i - 1] + (ys[i] - ys[i - 1]) * (x - x0) / (x1 - x0);
        }
    }
    ys[ys.len() - 1]
}

/// Piecewise-linear curve through `(x, y)` points (the built-in defaults).
pub fn pw(x: f64, pts: &[(f64, f64)]) -> f64 {
    let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
    interp(x, &xs, &ys)
}

fn circ_mean_h(hs: &[f64]) -> Option<f64> {
    if hs.is_empty() {
        return None;
    }
    let (s, c) = hs.iter().fold((0.0, 0.0), |(s, c), h| {
        let a = h * std::f64::consts::PI / 12.0;
        (s + a.sin(), c + a.cos())
    });
    Some((s.atan2(c) * 12.0 / std::f64::consts::PI).rem_euclid(24.0))
}

fn circ_dist_h(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(24.0);
    d.min(24.0 - d)
}

/// Recency-weighted mean (weight 0.85ᵏ for k days back) of `(k, value)` pairs.
fn ewma(pairs: &[(i64, f64)]) -> Option<f64> {
    let (n, d) = pairs.iter().fold((0.0, 0.0), |(n, d), (k, v)| {
        let w = 0.85f64.powi(*k as i32);
        (n + w * v, d + w)
    });
    (d > 0.0).then(|| n / d)
}

fn r2(pred: &[f64], y: &[f64]) -> f64 {
    let m = mean(y).unwrap_or(0.0);
    let ss_tot: f64 = y.iter().map(|v| (v - m).powi(2)).sum();
    let ss_res: f64 = pred.iter().zip(y).map(|(p, v)| (p - v).powi(2)).sum();
    if ss_tot <= 1e-9 {
        return if ss_res <= 1e-9 { 1.0 } else { 0.0 };
    }
    1.0 - ss_res / ss_tot
}

fn mae(pred: &[f64], y: &[f64]) -> f64 {
    mean(
        &pred
            .iter()
            .zip(y)
            .map(|(p, v)| (p - v).abs())
            .collect::<Vec<_>>(),
    )
    .unwrap_or(f64::NAN)
}

/// Solve a small dense system (Gaussian elimination with partial pivoting).
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[p][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let s: f64 = (r + 1..n).map(|k| a[r][k] * x[k]).sum();
        x[r] = (b[r] - s) / a[r][r];
    }
    Some(x)
}

// ── features ────────────────────────────────────────────────────────────────

pub type Feats = BTreeMap<&'static str, f64>;

/// Derived features for every day (input sorted by `day`). `need_h` is the nightly
/// sleep need (age-based) used by the default Sleep Balance curve.
pub fn engineer(days: &[Day], need_h: f64) -> Vec<Feats> {
    let index: BTreeMap<i64, usize> = days.iter().enumerate().map(|(i, d)| (d.day, i)).collect();
    let get = |d: i64| index.get(&d).map(|&i| &days[i]);
    let mid_of = |d: &Day| -> Option<f64> {
        let (s, b) = (d.bed_start_h?, d.in_bed_min?);
        let mut m = s + b / 120.0;
        while m >= 36.0 {
            m -= 24.0;
        }
        while m < 12.0 {
            m += 24.0;
        }
        Some(m)
    };
    let mut out = Vec::with_capacity(days.len());
    for d in days {
        let mut f = Feats::new();
        let t = d.day;
        let mut put = |k: &'static str, v: Option<f64>| {
            if let Some(v) = v.filter(|x| x.is_finite()) {
                f.insert(k, v);
            }
        };
        // sleep ------------------------------------------------------------
        put("total_sleep_h", d.total_sleep_min.map(|m| m / 60.0));
        put("efficiency", d.efficiency);
        put("rem_min", d.rem_min);
        put("deep_min", d.deep_min);
        put("latency_min", d.latency_min);
        put("waso_min", d.waso_min);
        put("awakenings", d.awakenings);
        put(
            "awake_frac",
            match (d.awake_min, d.in_bed_min) {
                (Some(a), Some(b)) if b > 0.0 => Some(a / b),
                _ => None,
            },
        );
        let mid = mid_of(d);
        put("mid_h", mid);
        put("mid_opt", mid.map(|m| -(m - 27.0).powi(2)));
        if let Some(m) = mid {
            let prev: Vec<f64> = (t - 7..t)
                .filter_map(get)
                .filter_map(mid_of)
                .map(|x| x % 24.0)
                .collect();
            put(
                "mid_reg",
                Some(
                    circ_mean_h(&prev)
                        .map(|c| circ_dist_h(m % 24.0, c))
                        .unwrap_or(0.0),
                ),
            );
        }
        {
            let window: Vec<&Day> = (t - 13..=t).filter_map(get).collect();
            let starts: Vec<f64> = window
                .iter()
                .filter_map(|w| w.bed_start_h)
                .map(|h| h % 24.0)
                .collect();
            let ends: Vec<f64> = window
                .iter()
                .filter_map(|w| w.bed_end_h)
                .map(|h| h % 24.0)
                .collect();
            if d.bed_start_h.is_some() && starts.len() >= 4 && ends.len() >= 4 {
                let dev = |v: &[f64]| {
                    let c = circ_mean_h(v).unwrap_or(0.0);
                    mean(&v.iter().map(|h| circ_dist_h(*h, c)).collect::<Vec<_>>()).unwrap_or(0.0)
                };
                put("regularity_h", Some((dev(&starts) + dev(&ends)) / 2.0));
            }
        }
        put("sleep_score", d.sleep_score);
        // readiness ----------------------------------------------------------
        put("rhr", d.lowest_hr);
        if let Some(r) = d.lowest_hr {
            let prior: Vec<f64> = (t - 60..t)
                .filter_map(get)
                .filter_map(|p| p.lowest_hr)
                .collect();
            if prior.len() >= 5 {
                put("rhr_delta", mean(&prior).map(|b| r - b));
            }
        }
        if d.avg_hrv.is_some() {
            let recent: Vec<(i64, f64)> = (0..14)
                .filter_map(|k| get(t - k).and_then(|p| p.avg_hrv).map(|v| (k, v)))
                .collect();
            let base: Vec<f64> = (t - 90..t)
                .filter_map(get)
                .filter_map(|p| p.avg_hrv)
                .collect();
            if recent.len() >= 3 && base.len() >= 10 {
                if let (Some(r), Some(b)) = (ewma(&recent), mean(&base)) {
                    if b > 0.0 {
                        put("hrv_bal_pct", Some((r - b) / b * 100.0));
                    }
                }
            }
            // last night against the week before it: in a new account's first months
            // Oura's HRV balance follows this far more closely (r = 0.72 on a real
            // account, vs −0.2 for the 3-month comparison)
            let week: Vec<f64> = (t - 7..t).filter_map(get).filter_map(|p| p.avg_hrv).collect();
            if let (Some(last), true) = (d.avg_hrv, week.len() >= 3) {
                if let Some(b) = mean(&week).filter(|b| *b > 0.0) {
                    put("hrv_vs_week_pct", Some((last - b) / b * 100.0));
                }
            }
        }
        put("temp_dev", d.temp_dev);
        // nighttime breathing (Oura's readiness counts it since its December 2026 update)
        put("bdi", d.bdi.or_else(|| d.oura.get("bdi").copied()));
        if d.total_sleep_min.is_some() {
            let recent: Vec<(i64, f64)> = (0..14)
                .filter_map(|k| {
                    get(t - k)
                        .and_then(|p| p.total_sleep_min)
                        .map(|v| (k, v / 60.0))
                })
                .collect();
            if recent.len() >= 5 {
                let b = ewma(&recent);
                put("sleep_bal_h", b);
                put("sleep_bal_ratio", b.map(|b| b / need_h.max(4.0)));
            }
        }
        if let Some(p) = get(t - 1) {
            put(
                "prev_act_ratio",
                match (p.active_kcal, p.target_kcal) {
                    (Some(a), Some(g)) if g > 0.0 => Some(a / g),
                    _ => None,
                },
            );
            put("prev_inactive_h", p.inactive_min.map(|m| m / 60.0));
        }
        {
            let recent: Vec<(i64, f64)> = (1..=14)
                .filter_map(|k| get(t - k).and_then(|p| p.active_kcal).map(|v| (k - 1, v)))
                .collect();
            let base: Vec<f64> = (t - 60..t)
                .filter_map(get)
                .filter_map(|p| p.active_kcal)
                .collect();
            if recent.len() >= 5 && base.len() >= 14 {
                if let (Some(r), Some(b)) = (ewma(&recent), mean(&base)) {
                    if b > 0.0 {
                        put("act_bal_ratio", Some(r / b));
                    }
                }
            }
        }
        for (k, v) in RECOVERY_KEYS.iter().zip(d.recovery_h.iter()) {
            put(k, *v);
        }
        // activity -----------------------------------------------------------
        put("inactive_h", d.inactive_min.map(|m| m / 60.0));
        put("long_inactive", d.long_inactive);
        if d.active_kcal.is_some() {
            let week: Vec<&Day> = (t - 6..=t).filter_map(get).collect();
            let met_target = week
                .iter()
                .filter(|w| matches!((w.active_kcal, w.target_kcal), (Some(a), Some(g)) if a >= g))
                .count();
            put("target_days7", Some(met_target as f64));
            for (key, thr) in TRAIN_KEYS.iter().zip(TRAIN_T) {
                let n = week
                    .iter()
                    .filter(|w| w.medium_min.unwrap_or(0.0) + w.high_min.unwrap_or(0.0) >= thr)
                    .count();
                put(key, Some(n as f64));
            }
            put(
                "volume7",
                Some(week.iter().filter_map(|w| w.train_met_min).sum()),
            );
            let easy = (t - 6..t)
                .filter_map(get)
                .filter(
                    |w| matches!((w.active_kcal, w.target_kcal), (Some(a), Some(g)) if a < 0.6 * g),
                )
                .count();
            put("easy_days7", Some(easy as f64));
        }
        // stress / resilience inputs -------------------------------------------
        for (key, sel) in [("stressed14w", 0usize), ("restored14w", 1usize)] {
            let pairs: Vec<(i64, f64)> = (0..14)
                .filter_map(|k| {
                    let p = get(t - k)?;
                    let v = if sel == 0 {
                        p.stressed_min
                    } else {
                        p.restored_min
                    };
                    v.map(|v| (k, v))
                })
                .collect();
            if pairs.len() >= 5 {
                put(key, ewma(&pairs));
            }
        }
        out.push(f);
    }
    out
}

// ── contributor catalogue + built-in curves ─────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mono,
    Emp,
    Lin,
}

pub struct Spec {
    /// "sleep" | "readiness" | "activity"
    pub score: &'static str,
    /// Oura's API contributor name.
    pub key: &'static str,
    pub label: &'static str,
    pub weight: f64,
    /// Candidate driver sets; calibration keeps whichever predicts best.
    pub cands: &'static [(&'static [&'static str], Kind)],
}

pub const SPECS: &[Spec] = &[
    // Sleep — weights recovered by open_oura (R² ≈ 0.999 on Oura's own sub-scores)
    Spec {
        score: "sleep",
        key: "total_sleep",
        label: "Total sleep",
        weight: 35.0,
        cands: &[(&["total_sleep_h"], Kind::Mono)],
    },
    Spec {
        score: "sleep",
        key: "efficiency",
        label: "Efficiency",
        weight: 10.0,
        cands: &[(&["efficiency"], Kind::Mono)],
    },
    Spec {
        score: "sleep",
        key: "restfulness",
        label: "Restfulness",
        weight: 15.0,
        cands: &[
            (&["awake_frac", "efficiency"], Kind::Lin),
            (&["awake_frac"], Kind::Mono),
        ],
    },
    Spec {
        score: "sleep",
        key: "rem_sleep",
        label: "REM sleep",
        weight: 10.0,
        cands: &[(&["rem_min"], Kind::Mono)],
    },
    Spec {
        score: "sleep",
        key: "deep_sleep",
        label: "Deep sleep",
        weight: 10.0,
        cands: &[(&["deep_min"], Kind::Mono)],
    },
    Spec {
        score: "sleep",
        key: "latency",
        label: "Latency",
        weight: 10.0,
        cands: &[(&["latency_min"], Kind::Emp)],
    },
    Spec {
        score: "sleep",
        key: "timing",
        label: "Timing",
        weight: 10.0,
        cands: &[
            (&["mid_opt", "mid_reg", "mid_h"], Kind::Lin),
            (&["mid_h"], Kind::Emp),
        ],
    },
    // Readiness — Oura's nine contributors (sleep regularity added in 2025)
    Spec {
        score: "readiness",
        key: "resting_heart_rate",
        label: "Resting heart rate",
        weight: 15.0,
        cands: &[(&["rhr_delta"], Kind::Emp)],
    },
    Spec {
        score: "readiness",
        key: "previous_night",
        label: "Previous night",
        weight: 14.0,
        cands: &[(&["sleep_score"], Kind::Mono)],
    },
    Spec {
        score: "readiness",
        key: "hrv_balance",
        label: "HRV balance",
        weight: 14.0,
        cands: &[
            (&["hrv_bal_pct"], Kind::Mono),
            (&["hrv_bal_pct"], Kind::Emp),
            (&["hrv_vs_week_pct"], Kind::Mono),
            (&["hrv_bal_pct", "hrv_vs_week_pct"], Kind::Lin),
        ],
    },
    Spec {
        score: "readiness",
        key: "body_temperature",
        label: "Body temperature",
        weight: 12.0,
        cands: &[(&["temp_dev"], Kind::Emp)],
    },
    Spec {
        score: "readiness",
        key: "sleep_balance",
        label: "Sleep balance",
        weight: 11.0,
        cands: &[(&["sleep_bal_h"], Kind::Mono)],
    },
    Spec {
        score: "readiness",
        key: "previous_day_activity",
        label: "Previous day activity",
        weight: 9.0,
        cands: &[
            (&["prev_act_ratio", "prev_inactive_h"], Kind::Lin),
            (&["prev_act_ratio"], Kind::Emp),
            (&["prev_inactive_h"], Kind::Mono),
        ],
    },
    Spec {
        score: "readiness",
        key: "recovery_index",
        label: "Recovery index",
        weight: 9.0,
        cands: &[
            (&["recovery_h_0"], Kind::Mono),
            (&["recovery_h_2"], Kind::Mono),
            (&["recovery_h_4"], Kind::Mono),
            (&["recovery_h_6"], Kind::Mono),
        ],
    },
    Spec {
        score: "readiness",
        key: "activity_balance",
        label: "Activity balance",
        weight: 8.0,
        cands: &[(&["act_bal_ratio"], Kind::Emp)],
    },
    Spec {
        score: "readiness",
        key: "sleep_regularity",
        label: "Sleep regularity",
        weight: 8.0,
        cands: &[(&["regularity_h"], Kind::Mono)],
    },
    // added to Oura's readiness in December 2026 (with respiratory rate, which made
    // the walk-forward worse on 22 days, so it's left out). Oura's API doesn't report
    // it as a contributor, so the curve stays built-in and only its weight is tuned.
    Spec {
        score: "readiness",
        key: "nighttime_breathing",
        label: "Nighttime breathing",
        weight: 4.0,
        cands: &[(&["bdi"], Kind::Mono)],
    },

    // Activity
    Spec {
        score: "activity",
        key: "stay_active",
        label: "Stay active",
        weight: 15.0,
        cands: &[(&["inactive_h"], Kind::Mono)],
    },
    Spec {
        score: "activity",
        key: "move_every_hour",
        label: "Move every hour",
        weight: 30.0,
        cands: &[(&["long_inactive"], Kind::Emp)],
    },
    Spec {
        score: "activity",
        key: "meet_daily_targets",
        label: "Meet daily targets",
        weight: 22.0,
        cands: &[(&["target_days7"], Kind::Mono)],
    },
    Spec {
        score: "activity",
        key: "training_frequency",
        label: "Training frequency",
        weight: 10.0,
        cands: &[
            (&["train_days7_15"], Kind::Mono),
            (&["train_days7_30"], Kind::Mono),
            (&["train_days7_45"], Kind::Mono),
        ],
    },
    Spec {
        score: "activity",
        key: "training_volume",
        label: "Training volume",
        weight: 13.0,
        cands: &[(&["volume7"], Kind::Mono)],
    },
    Spec {
        score: "activity",
        key: "recovery_time",
        label: "Recovery time",
        weight: 10.0,
        cands: &[(&["easy_days7"], Kind::Emp)],
    },
];

pub fn specs_for(score: &str) -> impl Iterator<Item = &'static Spec> + '_ {
    SPECS.iter().filter(move |s| s.score == score)
}

/// The built-in curve for `score.key` (no calibration). Thresholds follow Oura's
/// published guidance where it gives one (REM ≥ 90 min optimal; RHR penalised at
/// +3–5 bpm or −10–15 bpm from your average; ≥ 6 h of sleep after your heart rate
/// stabilises for an optimal Recovery Index; 5–8 h of inactivity or less is fine).
pub fn default_sub(score: &str, key: &str, f: &Feats) -> Option<f64> {
    let g = |k: &str| f.get(k).copied();
    let v = match (score, key) {
        ("sleep", "total_sleep") => pw(
            g("total_sleep_h")?,
            &[
                (0.0, 0.0),
                (4.0, 20.0),
                (5.0, 45.0),
                (6.0, 70.0),
                (7.0, 90.0),
                (7.5, 97.0),
                (8.0, 100.0),
                (9.5, 100.0),
                (11.0, 85.0),
            ],
        ),
        ("sleep", "efficiency") => pw(
            g("efficiency")?,
            &[
                (60.0, 0.0),
                (70.0, 25.0),
                (80.0, 60.0),
                (85.0, 80.0),
                (90.0, 92.0),
                (95.0, 100.0),
            ],
        ),
        ("sleep", "restfulness") => match (g("waso_min"), g("awake_frac")) {
            (Some(waso), _) => {
                pw(
                    waso,
                    &[
                        (0.0, 100.0),
                        (10.0, 97.0),
                        (20.0, 90.0),
                        (40.0, 75.0),
                        (60.0, 55.0),
                        (120.0, 20.0),
                    ],
                ) - 3.0 * (g("awakenings").unwrap_or(0.0) - 2.0).max(0.0)
            }
            (None, Some(a)) => pw(
                a,
                &[
                    (0.0, 100.0),
                    (0.05, 92.0),
                    (0.10, 80.0),
                    (0.15, 68.0),
                    (0.25, 45.0),
                    (0.4, 20.0),
                ],
            ),
            _ => return None,
        },
        ("sleep", "rem_sleep") => pw(
            g("rem_min")?,
            &[
                (0.0, 0.0),
                (30.0, 30.0),
                (60.0, 62.0),
                (90.0, 92.0),
                (105.0, 100.0),
            ],
        ),
        ("sleep", "deep_sleep") => pw(
            g("deep_min")?,
            &[
                (0.0, 0.0),
                (20.0, 25.0),
                (40.0, 55.0),
                (60.0, 80.0),
                (75.0, 92.0),
                (90.0, 100.0),
            ],
        ),
        ("sleep", "latency") => pw(
            g("latency_min")?,
            &[
                (0.0, 70.0),
                (5.0, 85.0),
                (10.0, 100.0),
                (20.0, 100.0),
                (30.0, 85.0),
                (45.0, 60.0),
                (60.0, 40.0),
                (90.0, 15.0),
            ],
        ),
        ("sleep", "timing") => {
            let dist = (g("mid_h")? - 27.0).abs();
            let base = pw(
                dist,
                &[
                    (0.0, 100.0),
                    (1.0, 100.0),
                    (2.0, 85.0),
                    (3.0, 65.0),
                    (4.0, 45.0),
                    (6.0, 15.0),
                ],
            );
            base - (15.0 * (g("mid_reg").unwrap_or(0.0) - 0.5).max(0.0)).min(15.0)
        }
        // Above your average Oura takes about 7 points per bpm: on a real account, +0.4 bpm
        // gave 75, +3 gave ~60 and +8.8 gave 13 (Dec 2026). The older, gentler curve gave
        // 45 for that last night.
        ("readiness", "resting_heart_rate") => match g("rhr_delta") {
            Some(d) => pw(
                d,
                &[
                    (-15.0, 50.0),
                    (-10.0, 80.0),
                    (-6.0, 95.0),
                    (-4.0, 100.0),
                    (-2.0, 91.0),
                    (0.0, 81.0),
                    (1.0, 75.0),
                    (3.0, 61.0),
                    (5.0, 47.0),
                    (9.0, 12.0),
                    (12.0, 5.0),
                ],
            ),
            None => {
                g("rhr")?;
                85.0
            }
        },
        ("readiness", "previous_night") => pw(
            g("sleep_score")?,
            &[
                (40.0, 20.0),
                (60.0, 55.0),
                (70.0, 70.0),
                (80.0, 85.0),
                (88.0, 100.0),
            ],
        ),
        ("readiness", "hrv_balance") => pw(
            g("hrv_bal_pct")?,
            &[
                (-30.0, 20.0),
                (-20.0, 45.0),
                (-10.0, 70.0),
                (-5.0, 85.0),
                (0.0, 95.0),
                (5.0, 100.0),
            ],
        ),
        ("readiness", "body_temperature") => pw(
            g("temp_dev")?.abs(),
            &[
                (0.0, 100.0),
                (0.2, 95.0),
                (0.4, 80.0),
                (0.6, 60.0),
                (1.0, 30.0),
                (1.5, 10.0),
            ],
        ),
        ("readiness", "sleep_balance") => pw(
            g("sleep_bal_ratio")?,
            &[
                (0.7, 25.0),
                (0.8, 50.0),
                (0.88, 72.0),
                (0.95, 90.0),
                (1.0, 100.0),
            ],
        ),
        ("readiness", "previous_day_activity") => {
            let ratio = g("prev_act_ratio");
            let inactive = g("prev_inactive_h");
            let a = ratio.map(|r| {
                pw(
                    r,
                    &[
                        (0.0, 40.0),
                        (0.5, 75.0),
                        (0.9, 95.0),
                        (1.0, 100.0),
                        (1.6, 100.0),
                        (2.2, 75.0),
                        (3.0, 50.0),
                    ],
                )
            });
            let b =
                inactive.map(|h| pw(h, &[(8.0, 100.0), (10.0, 82.0), (12.0, 62.0), (14.0, 40.0)]));
            match (a, b) {
                (Some(a), Some(b)) => 0.6 * a + 0.4 * b,
                (Some(a), None) => a,
                (None, Some(b)) => b,
                _ => return None,
            }
        }
        ("readiness", "recovery_index") => pw(
            g("recovery_h_2")?,
            &[
                (0.0, 15.0),
                (2.0, 40.0),
                (4.0, 70.0),
                (5.0, 85.0),
                (6.0, 100.0),
            ],
        ),
        ("readiness", "activity_balance") => pw(
            g("act_bal_ratio")?,
            &[
                (0.4, 40.0),
                (0.7, 75.0),
                (0.9, 95.0),
                (1.1, 100.0),
                (1.5, 85.0),
                (2.0, 60.0),
            ],
        ),
        ("readiness", "nighttime_breathing") => pw(
            g("bdi")?,
            &[(0.0, 100.0), (4.0, 95.0), (8.0, 75.0), (12.0, 55.0), (16.0, 40.0), (20.0, 25.0), (30.0, 10.0)],
        ),
        ("readiness", "sleep_regularity") => pw(
            g("regularity_h")?,
            &[
                (0.25, 100.0),
                (0.5, 92.0),
                (0.75, 82.0),
                (1.0, 72.0),
                (1.5, 55.0),
                (2.0, 40.0),
                (3.0, 20.0),
            ],
        ),
        ("activity", "stay_active") => pw(
            g("inactive_h")?,
            &[
                (5.0, 100.0),
                (7.0, 90.0),
                (9.0, 70.0),
                (11.0, 45.0),
                (13.0, 20.0),
            ],
        ),
        ("activity", "move_every_hour") => pw(
            g("long_inactive")?,
            &[
                (0.0, 100.0),
                (1.0, 85.0),
                (2.0, 70.0),
                (3.0, 55.0),
                (5.0, 30.0),
                (8.0, 10.0),
            ],
        ),
        ("activity", "meet_daily_targets") => pw(
            g("target_days7")?,
            &[
                (0.0, 5.0),
                (1.0, 25.0),
                (2.0, 45.0),
                (3.0, 62.0),
                (4.0, 78.0),
                (5.0, 90.0),
                (6.0, 97.0),
                (7.0, 100.0),
            ],
        ),
        ("activity", "training_frequency") => pw(
            g("train_days7_30")?,
            &[
                (0.0, 15.0),
                (1.0, 45.0),
                (2.0, 70.0),
                (3.0, 90.0),
                (4.0, 100.0),
            ],
        ),
        ("activity", "training_volume") => pw(
            g("volume7")?,
            &[
                (0.0, 10.0),
                (500.0, 45.0),
                (1000.0, 70.0),
                (1500.0, 88.0),
                (2000.0, 100.0),
            ],
        ),
        ("activity", "recovery_time") => {
            pw(g("easy_days7")?, &[(0.0, 50.0), (1.0, 85.0), (2.0, 100.0)])
        }
        _ => return None,
    };
    Some(v.clamp(0.0, 100.0))
}

// ── curves ───────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Curve {
    /// Isotonic in `sign·x`, linear between block centres.
    Mono {
        sign: f64,
        xs: Vec<f64>,
        ys: Vec<f64>,
    },
    /// Binned means, linear between bin centres (non-monotone drivers).
    Emp { xs: Vec<f64>, ys: Vec<f64> },
    /// `b·x + intercept` (intercept last). Drivers are held inside the range the curve
    /// was fitted on (`lo`..`hi`), so a few weeks of history can't extrapolate wildly.
    Lin {
        b: Vec<f64>,
        #[serde(default)]
        lo: Vec<f64>,
        #[serde(default)]
        hi: Vec<f64>,
    },
}

impl Curve {
    pub fn predict(&self, x: &[f64]) -> f64 {
        let v = match self {
            Curve::Mono { sign, xs, ys } => interp(sign * x[0], xs, ys),
            Curve::Emp { xs, ys } => interp(x[0], xs, ys),
            Curve::Lin { b, lo, hi } => {
                let n = b.len() - 1;
                x.iter()
                    .take(n)
                    .enumerate()
                    .map(|(j, a)| {
                        let a = match (lo.get(j), hi.get(j)) {
                            (Some(l), Some(h)) if l <= h => a.clamp(*l, *h),
                            _ => *a,
                        };
                        a * b[j]
                    })
                    .sum::<f64>()
                    + b[n]
            }
        };
        v.clamp(0.0, 100.0)
    }

    pub fn fit(kind: Kind, x: &[Vec<f64>], y: &[f64]) -> Option<Curve> {
        if x.len() < 4 || x.len() != y.len() {
            return None;
        }
        match kind {
            Kind::Mono => {
                let x0: Vec<f64> = x.iter().map(|r| r[0]).collect();
                let (mx, my) = (mean(&x0)?, mean(y)?);
                let cov: f64 = x0.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
                let sign = if cov < 0.0 { -1.0 } else { 1.0 };
                let mut pts: Vec<(f64, f64)> =
                    x0.iter().map(|a| sign * a).zip(y.iter().copied()).collect();
                pts.sort_by(|a, b| a.0.total_cmp(&b.0));
                // Pool-Adjacent-Violators: blocks of (Σx, Σy, n)
                let mut blocks: Vec<(f64, f64, f64)> = Vec::new();
                for (px, py) in pts {
                    blocks.push((px, py, 1.0));
                    while blocks.len() >= 2 {
                        let l = blocks.len();
                        let (a, b) = (blocks[l - 2], blocks[l - 1]);
                        if a.1 / a.2 > b.1 / b.2 {
                            blocks.pop();
                            blocks[l - 2] = (a.0 + b.0, a.1 + b.1, a.2 + b.2);
                        } else {
                            break;
                        }
                    }
                }
                let xs: Vec<f64> = blocks.iter().map(|b| b.0 / b.2).collect();
                let ys: Vec<f64> = blocks.iter().map(|b| b.1 / b.2).collect();
                Some(Curve::Mono { sign, xs, ys })
            }
            Kind::Emp => {
                let mut pts: Vec<(f64, f64)> =
                    x.iter().map(|r| r[0]).zip(y.iter().copied()).collect();
                pts.sort_by(|a, b| a.0.total_cmp(&b.0));
                let bins = (pts.len() / 6).clamp(3, 14);
                let per = pts.len() as f64 / bins as f64;
                let mut xs = Vec::new();
                let mut ys = Vec::new();
                for b in 0..bins {
                    let lo = (b as f64 * per).round() as usize;
                    let hi = (((b + 1) as f64) * per).round() as usize;
                    let chunk = &pts[lo..hi.min(pts.len())];
                    if chunk.is_empty() {
                        continue;
                    }
                    let cx = chunk.iter().map(|p| p.0).sum::<f64>() / chunk.len() as f64;
                    let cy = chunk.iter().map(|p| p.1).sum::<f64>() / chunk.len() as f64;
                    if xs.last().is_some_and(|l: &f64| (cx - l).abs() < 1e-9) {
                        let n = ys.len();
                        ys[n - 1] = (ys[n - 1] + cy) / 2.0;
                    } else {
                        xs.push(cx);
                        ys.push(cy);
                    }
                }
                Some(Curve::Emp { xs, ys })
            }
            Kind::Lin => {
                // ridge on standardised drivers (λ = 1): steady with a dozen days, and
                // negligible once there are months of them
                let k = x[0].len();
                let n = x.len() as f64;
                let mu: Vec<f64> = (0..k).map(|j| x.iter().map(|r| r[j]).sum::<f64>() / n).collect();
                let sd: Vec<f64> = (0..k)
                    .map(|j| {
                        let v = x.iter().map(|r| (r[j] - mu[j]).powi(2)).sum::<f64>() / n;
                        if v.sqrt() > 1e-9 { v.sqrt() } else { 1.0 }
                    })
                    .collect();
                let p = k + 1;
                let mut ata = vec![vec![0.0; p]; p];
                let mut aty = vec![0.0; p];
                for (r, yy) in x.iter().zip(y) {
                    let row: Vec<f64> = (0..k)
                        .map(|j| (r[j] - mu[j]) / sd[j])
                        .chain(std::iter::once(1.0))
                        .collect();
                    for i in 0..p {
                        aty[i] += row[i] * yy;
                        for j in 0..p {
                            ata[i][j] += row[i] * row[j];
                        }
                    }
                }
                for (i, r) in ata.iter_mut().enumerate().take(k) {
                    r[i] += 1.0;
                }
                let z = solve(ata, aty)?;
                let mut b: Vec<f64> = (0..k).map(|j| z[j] / sd[j]).collect();
                b.push(z[k] - (0..k).map(|j| z[j] * mu[j] / sd[j]).sum::<f64>());
                // may run one range-width past the days seen: enough to follow a first really
                // bad night, not enough to run away
                let margin = 1.0;
                let mn: Vec<f64> = (0..k).map(|j| x.iter().map(|r| r[j]).fold(f64::INFINITY, f64::min)).collect();
                let mx: Vec<f64> = (0..k).map(|j| x.iter().map(|r| r[j]).fold(f64::NEG_INFINITY, f64::max)).collect();
                let lo = (0..k).map(|j| mn[j] - margin * (mx[j] - mn[j])).collect();
                let hi = (0..k).map(|j| mx[j] + margin * (mx[j] - mn[j])).collect();
                Some(Curve::Lin { b, lo, hi })
            }
        }
    }
}

/// Drivers over a 7-day window: not learned from a new account's first week.
const WARMUP_DRIVERS: &[&str] = &[
    "target_days7",
    "train_days7_15",
    "train_days7_30",
    "train_days7_45",
    "volume7",
    "easy_days7",
    "act_bal_ratio",
];

// ── bridge: this app's own readings onto Oura's scale ─────────────────────────

/// Nightly readings that this app measures differently from Oura (its own beat detection
/// and windows), and so get lined up with your Oura history after you switch.
/// Temperature isn't here: both sides already report it as a deviation from your own baseline.
pub const BRIDGED: &[&str] = &["lowest_hr", "avg_hrv", "breath"];
/// How many nights on each side are compared; after this many of its own nights the
/// bridge stops moving, so a real change later on still shows.
pub const BRIDGE_NIGHTS: usize = 14;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bridge {
    /// per reading: amount subtracted from this app's value (bpm, breaths/min), or for HRV
    /// the ratio it is divided by
    pub shift: BTreeMap<String, f64>,
    /// this app's own nights the bridge is built on (≤ BRIDGE_NIGHTS)
    pub nights: usize,
    /// Oura nights it compares against
    pub oura_nights: usize,
}

fn reading(d: &Day, key: &str) -> Option<f64> {
    match key {
        "lowest_hr" => d.lowest_hr,
        "avg_hrv" => d.avg_hrv,
        "breath" => d.breath,
        _ => None,
    }
    .filter(|v| v.is_finite() && *v > 0.0)
}

impl Bridge {
    /// Compare this app's first nights (`own`, oldest first) with the last Oura nights
    /// before them (`oura`). The difference in medians is shrunk toward zero while there
    /// are few nights (n / (n + 2)), so three nights move it a little and two weeks most
    /// of the way. Needs 3 of this app's nights and 7 of Oura's.
    pub fn fit(oura: &[&Day], own: &[&Day]) -> Bridge {
        let mut b = Bridge::default();
        for key in BRIDGED {
            let o: Vec<f64> = oura.iter().rev().filter_map(|d| reading(d, key)).take(BRIDGE_NIGHTS).collect();
            let a: Vec<f64> = own.iter().filter_map(|d| reading(d, key)).take(BRIDGE_NIGHTS).collect();
            b.nights = b.nights.max(a.len());
            b.oura_nights = b.oura_nights.max(o.len());
            let (Some(mo), Some(ma)) = (median(&o), median(&a)) else { continue };
            if o.len() < 7 || a.len() < 3 {
                continue;
            }
            let k = a.len() as f64 / (a.len() as f64 + 2.0);
            let shift = if *key == "avg_hrv" {
                // HRV methods differ by a factor more than by an amount
                (ma / mo).max(0.2).min(5.0).powf(k)
            } else {
                (ma - mo) * k
            };
            b.shift.insert(key.to_string(), (shift * 1000.0).round() / 1000.0);
        }
        b
    }

    /// Put one of this app's nights on Oura's scale.
    pub fn apply(&self, d: &mut Day) {
        if let (Some(v), Some(s)) = (d.lowest_hr, self.shift.get("lowest_hr")) {
            d.lowest_hr = Some(v - s);
        }
        if let (Some(v), Some(s)) = (d.avg_hrv, self.shift.get("avg_hrv")) {
            d.avg_hrv = Some(v / s);
        }
        if let (Some(v), Some(s)) = (d.breath, self.shift.get("breath")) {
            d.breath = Some(v - s);
        }
    }
}

/// Days of history before a part-score can be tuned with a straight line.
pub const LINE_MIN_DAYS: usize = 8;
/// …and with a free-form (isotonic or binned) curve.
pub const SHAPE_MIN_DAYS: usize = 20;
/// Days before the weights that combine part-scores into a score are tuned.
pub const WEIGHTS_MIN_DAYS: usize = 10;

/// Blocked k-fold cross-validated predictions (contiguous folds, so neighbouring
/// days don't leak into each other's test set).
fn cv_predict(kind: Kind, x: &[Vec<f64>], y: &[f64], folds: usize) -> Option<Vec<f64>> {
    let n = y.len();
    let mut pred = vec![f64::NAN; n];
    for f in 0..folds {
        let (lo, hi) = (f * n / folds, (f + 1) * n / folds);
        let (tx, ty): (Vec<Vec<f64>>, Vec<f64>) = (0..n)
            .filter(|i| *i < lo || *i >= hi)
            .map(|i| (x[i].clone(), y[i]))
            .unzip();
        let c = Curve::fit(kind, &tx, &ty)?;
        for i in lo..hi {
            pred[i] = c.predict(&x[i]);
        }
    }
    Some(pred)
}

// ── calibration model ────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fitted {
    pub drivers: Vec<String>,
    pub curve: Curve,
    pub n: usize,
    /// held-out error of the fitted curve on your history (score points)
    pub mae: f64,
    pub r2: f64,
    /// the built-in curve's error on the same days
    pub default_mae: Option<f64>,
    pub used: bool,
}

impl Fitted {
    pub fn predict(&self, f: &Feats) -> Option<f64> {
        let x: Option<Vec<f64>> = self
            .drivers
            .iter()
            .map(|d| f.get(d.as_str()).copied())
            .collect();
        Some(self.curve.predict(&x?))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Weights {
    pub w: BTreeMap<String, f64>,
    pub n: usize,
    pub r2: f64,
    pub used: bool,
    /// held-out error of the tuned weights, and of the built-in ones (score points)
    #[serde(default)]
    pub mae: Option<f64>,
    #[serde(default)]
    pub default_mae: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EndToEnd {
    pub n: usize,
    pub mae: f64,
    pub default_mae: f64,
    pub within5: f64,
    pub default_within5: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepModel {
    pub cadence: Vec<f64>,
    pub n: usize,
    /// median absolute % error of daily steps, held out
    pub mape: f64,
    pub default_mape: f64,
    pub used: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KcalModel {
    /// multiplier on Σ max(MET − 1, 0)·kg/60
    pub factor: f64,
    pub n: usize,
    pub mape: f64,
    pub default_mape: f64,
    pub used: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GoalModel {
    /// target = base + slope·(readiness − 75), from your recent targets
    pub base: f64,
    pub slope: f64,
    pub n: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Vo2Anchor {
    pub vo2: f64,
    pub rhr: f64,
    pub day: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StressTarget {
    pub stressed_min: f64,
    pub restored_min: f64,
    pub n: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResilienceModel {
    pub sleep_recovery: Option<Fitted>,
    pub daytime_recovery: Option<Fitted>,
    pub stress: Option<Fitted>,
    /// weights on (sleep recovery, daytime recovery, stress) and level cut-points
    pub weights: [f64; 3],
    pub cuts: [f64; 4],
    pub accuracy: f64,
    pub n: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Staging {
    /// 21 quantiles (0, 5, …, 100 %) of your Oura deep / REM minutes
    pub deep: Vec<f64>,
    pub rem: Vec<f64>,
    pub n: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Calibration {
    pub version: u32,
    pub days: usize,
    pub first_day: i64,
    pub last_day: i64,
    pub contributors: BTreeMap<String, Fitted>,
    pub weights: BTreeMap<String, Weights>,
    pub end_to_end: BTreeMap<String, EndToEnd>,
    pub steps: Option<StepModel>,
    pub kcal: Option<KcalModel>,
    pub goal: Option<GoalModel>,
    pub vo2: Option<Vo2Anchor>,
    pub stress: Option<StressTarget>,
    pub resilience: Option<ResilienceModel>,
    pub staging: Option<Staging>,
}

pub const LEVELS: [&str; 5] = ["Limited", "Adequate", "Solid", "Strong", "Exceptional"];

impl Calibration {
    /// The sub-score for `score.key`: your calibrated curve if it earned its place,
    /// else the built-in one. Second value: whether calibration was used.
    pub fn sub(&self, score: &str, key: &str, f: &Feats) -> (Option<f64>, bool) {
        if let Some(c) = self
            .contributors
            .get(&format!("{score}.{key}"))
            .filter(|c| c.used)
        {
            if let Some(v) = c.predict(f) {
                return (Some(v), true);
            }
        }
        (default_sub(score, key, f), false)
    }

    pub fn weight(&self, score: &str, key: &str, default: f64) -> f64 {
        self.weights
            .get(score)
            .filter(|w| w.used)
            .and_then(|w| w.w.get(key).copied())
            .unwrap_or(default)
    }

    pub fn cadence(&self) -> Vec<f64> {
        self.steps
            .as_ref()
            .filter(|s| s.used)
            .map(|s| s.cadence.clone())
            .unwrap_or_else(|| DEFAULT_CADENCE.to_vec())
    }

    pub fn kcal_factor(&self) -> f64 {
        self.kcal
            .as_ref()
            .filter(|k| k.used)
            .map(|k| k.factor)
            .unwrap_or(1.0)
    }

    pub fn is_calibrated(&self, score: &str) -> bool {
        self.contributors
            .iter()
            .any(|(k, c)| c.used && k.starts_with(&format!("{score}.")))
            || self.weights.get(score).is_some_and(|w| w.used)
    }

    pub fn from_json(s: &str) -> Calibration {
        serde_json::from_str(s).unwrap_or_default()
    }

    /// The calibration report the app shows.
    pub fn report(&self) -> Value {
        let contributors: Vec<Value> = SPECS
            .iter()
            .filter_map(|s| {
                let c = self.contributors.get(&format!("{}.{}", s.score, s.key))?;
                Some(json!({
                    "score": s.score, "key": s.key, "label": s.label, "used": c.used,
                    "mae": round2(c.mae), "default_mae": c.default_mae.map(round2), "n": c.n,
                    "drivers": c.drivers,
                }))
            })
            .collect();
        json!({
            "available": self.days > 0,
            "days": self.days,
            "first_day": self.first_day,
            "last_day": self.last_day,
            "end_to_end": self.end_to_end.iter().map(|(k, e)| (k.clone(), json!({
                "n": e.n, "mae": round2(e.mae), "default_mae": round2(e.default_mae),
                "within5": round2(e.within5), "default_within5": round2(e.default_within5),
            }))).collect::<serde_json::Map<_, _>>(),
            "weights": self.weights.iter().map(|(k, w)| (k.clone(), json!({
                "used": w.used, "r2": round2(w.r2), "n": w.n,
                "w": w.w.iter().map(|(a, b)| (a.clone(), json!(b.round()))).collect::<serde_json::Map<_, _>>(),
            }))).collect::<serde_json::Map<_, _>>(),
            "contributors": contributors,
            "steps": self.steps.as_ref().map(|s| json!({ "used": s.used, "n": s.n, "mape": round2(s.mape), "default_mape": round2(s.default_mape) })),
            "kcal": self.kcal.as_ref().map(|k| json!({ "used": k.used, "n": k.n, "factor": round2(k.factor), "mape": round2(k.mape), "default_mape": round2(k.default_mape) })),
            "goal": self.goal.as_ref().map(|g| json!({ "base": g.base.round(), "slope": round2(g.slope), "n": g.n })),
            "vo2": self.vo2.as_ref().map(|v| json!({ "vo2": round2(v.vo2), "rhr": round2(v.rhr), "day": v.day })),
            "stress": self.stress.as_ref().map(|s| json!({ "stressed_min": s.stressed_min.round(), "restored_min": s.restored_min.round(), "n": s.n })),
            "resilience": self.resilience.as_ref().map(|r| json!({ "accuracy": round2(r.accuracy), "n": r.n })),
            "staging": self.staging.as_ref().map(|s| json!({ "n": s.n })),
        })
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Map `x` from your own distribution (`ours`, any order) onto Oura's (`target`
/// quantiles), blended in as your own sample grows. Used for deep / REM minutes:
/// the ring's on-board staging and Oura's phone model disagree on how much of the
/// night is deep or REM, and your Oura history says what Oura would have called it.
pub fn align(x: f64, ours: &[f64], target: &[f64]) -> f64 {
    if ours.len() < 21 || target.len() < 2 {
        return x;
    }
    let mut s = ours.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len() as f64;
    let below = s.iter().filter(|v| **v < x).count() as f64;
    let equal = s.iter().filter(|v| **v == x).count() as f64;
    let p = ((below + equal / 2.0) / n).clamp(0.0, 1.0);
    let qs: Vec<f64> = (0..target.len())
        .map(|i| i as f64 / (target.len() - 1) as f64)
        .collect();
    let mapped = interp(p, &qs, target);
    let w = ((n - 14.0) / 46.0).clamp(0.0, 1.0);
    x + w * (mapped - x)
}

fn quantiles(v: &[f64], k: usize) -> Vec<f64> {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    (0..=k)
        .map(|i| {
            let p = i as f64 / k as f64 * (s.len() - 1) as f64;
            let (lo, hi) = (p.floor() as usize, p.ceil() as usize);
            s[lo] + (s[hi] - s[lo]) * (p - lo as f64)
        })
        .collect()
}

// ── fitting ──────────────────────────────────────────────────────────────────

/// Weighted mean of the part-scores that are present.
fn combine(v: &[Option<f64>], w: &[f64]) -> Option<f64> {
    let (mut num, mut den) = (0.0, 0.0);
    for (x, wt) in v.iter().zip(w) {
        if let Some(x) = x {
            num += wt * x;
            den += wt;
        }
    }
    (den > 0.0).then(|| num / den)
}

/// Weights (each 0.5–60) that make `combine` match `y`, with a ridge pull toward `w0`.
/// Projected gradient descent with a backtracking step.
fn fit_weights(v: &[Vec<Option<f64>>], y: &[f64], w0: &[f64], lam: f64) -> Vec<f64> {
    let k = w0.len();
    let loss = |w: &[f64]| -> f64 {
        v.iter()
            .zip(y)
            .filter_map(|(r, t)| Some((combine(r, w)? - t).powi(2)))
            .sum::<f64>()
            + lam * w.iter().zip(w0).map(|(a, b)| (a - b).powi(2)).sum::<f64>()
    };
    let mut w = w0.to_vec();
    let mut f0 = loss(&w);
    let mut step = 0.05;
    for _ in 0..3000 {
        let mut g = vec![0.0; k];
        for (r, t) in v.iter().zip(y) {
            let (mut num, mut den) = (0.0, 0.0);
            for j in 0..k {
                if let Some(x) = r[j] {
                    num += w[j] * x;
                    den += w[j];
                }
            }
            if den <= 0.0 {
                continue;
            }
            let p = num / den;
            for j in 0..k {
                if let Some(x) = r[j] {
                    g[j] += 2.0 * (p - t) * (x - p) / den;
                }
            }
        }
        for j in 0..k {
            g[j] += 2.0 * lam * (w[j] - w0[j]);
        }
        let mut moved = None;
        while step > 1e-10 {
            let cand: Vec<f64> = w.iter().zip(&g).map(|(a, b)| (a - step * b).clamp(0.5, 60.0)).collect();
            let f1 = loss(&cand);
            if f1 < f0 {
                moved = Some(cand.iter().zip(&w).map(|(a, b)| (a - b).abs()).sum::<f64>());
                w = cand;
                f0 = f1;
                step *= 1.5;
                break;
            }
            step *= 0.5;
        }
        match moved {
            Some(d) if d > 1e-7 => {}
            _ => break,
        }
    }
    w
}

/// Fit everything that the history supports. `history` is sorted by day and holds
/// imported Oura days (`imported = true`); `weight_kg` is the profile weight.
pub fn fit(history: &[Day], weight_kg: f64, need_h: f64) -> Calibration {
    let days: Vec<&Day> = history.iter().filter(|d| d.imported).collect();
    let mut cal = Calibration {
        version: 1,
        days: days.len(),
        ..Default::default()
    };
    if days.is_empty() {
        return cal;
    }
    cal.first_day = days[0].day;
    cal.last_day = days[days.len() - 1].day;
    let feats = engineer(history, need_h);
    let rows: Vec<(&Day, &Feats)> = history
        .iter()
        .zip(feats.iter())
        .filter(|(d, _)| d.imported)
        .collect();

    // contributor curves ---------------------------------------------------------
    // per (score.key): day → held-out prediction, for the end-to-end check
    let mut cv_pred: BTreeMap<String, BTreeMap<i64, f64>> = BTreeMap::new();
    for s in SPECS {
        let full = format!("{}.{}", s.score, s.key);
        let mut best: Option<(Fitted, BTreeMap<i64, f64>)> = None;
        // each driver set as its own shape (isotonic / binned) and as a straight line:
        // a line needs far fewer days, a shape takes over once there are enough
        let tries: Vec<(&[&str], Kind)> = s
            .cands
            .iter()
            .flat_map(|(d, k)| {
                let mut v = vec![(*d, *k)];
                if *k != Kind::Lin {
                    v.push((*d, Kind::Lin));
                }
                v
            })
            .collect();
        for (drivers, kind) in tries {
            let kind = &kind;
            let mut x = Vec::new();
            let mut y = Vec::new();
            let mut dd = Vec::new();
            let mut defaults = Vec::new();
            let warm = drivers.iter().any(|k| WARMUP_DRIVERS.contains(k));
            for (d, f) in &rows {
                let Some(target) = d.oura.get(&full).copied() else {
                    continue;
                };
                // a new account's first week: 7-day windows aren't full and Oura is still
                // using new-member defaults, so those days would teach the wrong curve
                if warm && d.day < cal.first_day + 7 {
                    continue;
                }
                let Some(xr) = drivers
                    .iter()
                    .map(|k| f.get(k).copied())
                    .collect::<Option<Vec<f64>>>()
                else {
                    continue;
                };
                x.push(xr);
                y.push(target);
                dd.push(d.day);
                defaults.push(default_sub(s.score, s.key, f));
            }
            let need = if *kind == Kind::Lin { LINE_MIN_DAYS.max(4 + 2 * drivers.len()) } else { SHAPE_MIN_DAYS };
            if y.len() < need {
                continue;
            }
            // leave-one-out while history is short, blocked 5-fold after
            let folds = if y.len() < SHAPE_MIN_DAYS { y.len() } else { 5 };
            let Some(pred) = cv_predict(*kind, &x, &y, folds) else {
                continue;
            };
            let Some(curve) = Curve::fit(*kind, &x, &y) else {
                continue;
            };
            let m = mae(&pred, &y);
            let dm = {
                let pairs: Vec<(f64, f64)> = defaults
                    .iter()
                    .zip(&y)
                    .filter_map(|(p, t)| p.map(|p| (p, *t)))
                    .collect();
                (pairs.len() >= 5).then(|| {
                    mae(
                        &pairs.iter().map(|p| p.0).collect::<Vec<_>>(),
                        &pairs.iter().map(|p| p.1).collect::<Vec<_>>(),
                    )
                })
            };
            let fitted = Fitted {
                drivers: drivers.iter().map(|s| s.to_string()).collect(),
                curve,
                n: y.len(),
                mae: m,
                r2: r2(&pred, &y),
                default_mae: dm,
                used: false,
            };
            let preds: BTreeMap<i64, f64> = dd.iter().copied().zip(pred).collect();
            if best.as_ref().map_or(true, |(b, _)| fitted.mae < b.mae) {
                best = Some((fitted, preds));
            }
        }
        if let Some((mut fitted, preds)) = best {
            // keep it only if it beats the built-in curve on your own history
            fitted.used = fitted.default_mae.map_or(true, |d| fitted.mae < d * 0.95);
            if fitted.used {
                cv_pred.insert(full.clone(), preds);
            }
            cal.contributors.insert(full, fitted);
        }
    }

    // combiner weights + end-to-end -------------------------------------------------
    for score in ["sleep", "readiness", "activity"] {
        let specs: Vec<&Spec> = specs_for(score).collect();
        let keys: Vec<String> = specs.iter().map(|s| format!("{score}.{}", s.key)).collect();
        // combiner weights: Oura's own part-scores → Oura's score, pulled toward the
        // built-in weights (ridge) with the strength picked on held-out days; used only
        // when that held-out error beats the built-in weights by 10 %
        let mut vrows: Vec<(i64, Vec<Option<f64>>, f64)> = Vec::new();
        for (d, _) in &rows {
            let Some(actual) = d.oura.get(score).copied() else {
                continue;
            };
            let v: Vec<Option<f64>> = keys.iter().map(|k| d.oura.get(k).copied()).collect();
            if v.iter().filter(|x| x.is_some()).count() >= 3 {
                vrows.push((d.day, v, actual));
            }
        }
        let mut held_w: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
        if vrows.len() >= WEIGHTS_MIN_DAYS {
            let w0: Vec<f64> = specs.iter().map(|s| s.weight).collect();
            let v: Vec<Vec<Option<f64>>> = vrows.iter().map(|r| r.1.clone()).collect();
            let y: Vec<f64> = vrows.iter().map(|r| r.2).collect();
            let n = y.len();
            let default_errs: Vec<f64> = v.iter().zip(&y).filter_map(|(r, t)| Some((combine(r, &w0)? - t).abs())).collect();
            let default_mae = mean(&default_errs).unwrap_or(f64::INFINITY);
            // leave-one-out while short, blocked 5-fold once there are 30 days
            let folds = if n < 30 { n } else { 5 };
            let mut best: Option<(f64, f64, Vec<Vec<f64>>)> = None;
            for lam in [0.1, 0.3, 1.0, 3.0] {
                let mut errs = Vec::new();
                let mut ws = vec![w0.clone(); n];
                for f in 0..folds {
                    let (lo, hi) = (f * n / folds, (f + 1) * n / folds);
                    let (tv, ty): (Vec<Vec<Option<f64>>>, Vec<f64>) =
                        (0..n).filter(|i| *i < lo || *i >= hi).map(|i| (v[i].clone(), y[i])).unzip();
                    let w = fit_weights(&tv, &ty, &w0, lam);
                    for i in lo..hi {
                        if let Some(p) = combine(&v[i], &w) {
                            errs.push((p - y[i]).abs());
                        }
                        ws[i] = w.clone();
                    }
                }
                let m = mean(&errs).unwrap_or(f64::INFINITY);
                if best.as_ref().map_or(true, |b| m < b.0) {
                    best = Some((m, lam, ws));
                }
            }
            if let Some((m, lam, ws)) = best {
                let w = fit_weights(&v, &y, &w0, lam);
                let (pp, yy): (Vec<f64>, Vec<f64>) =
                    v.iter().zip(&y).filter_map(|(r, t)| Some((combine(r, &w)?, *t))).unzip();
                let used = m < default_mae * 0.9;
                if used {
                    for (r, wi) in vrows.iter().zip(ws) {
                        held_w.insert(r.0, wi);
                    }
                }
                cal.weights.insert(
                    score.to_string(),
                    Weights {
                        w: specs.iter().zip(&w).map(|(s, x)| (s.key.to_string(), *x)).collect(),
                        n,
                        r2: r2(&pp, &yy),
                        used,
                        mae: Some(m),
                        default_mae: Some(default_mae),
                    },
                );
            }
        }
        // end-to-end: your history's raw metrics → our pipeline → vs Oura's score
        let mut e = EndToEnd::default();
        let (mut errs, mut derrs) = (Vec::new(), Vec::new());
        for (d, f) in &rows {
            let Some(actual) = d.oura.get(score).copied() else {
                continue;
            };
            // activity's parts run over 7-day windows: judge it after a new account's first week
            if score == "activity" && d.day < cal.first_day + 7 {
                continue;
            }
            let (mut num, mut den, mut dnum, mut dden) = (0.0, 0.0, 0.0, 0.0);
            for (j, s) in specs.iter().enumerate() {
                let full = format!("{score}.{}", s.key);
                // the weights fitted without this day, when tuned weights are in use
                let w = held_w
                    .get(&d.day)
                    .map(|ws| ws[j])
                    .unwrap_or_else(|| cal.weight(score, s.key, s.weight));
                let sub = cv_pred
                    .get(&full)
                    .and_then(|m| m.get(&d.day).copied())
                    .or_else(|| default_sub(score, s.key, f));
                if let Some(v) = sub {
                    num += w * v;
                    den += w;
                }
                if let Some(v) = default_sub(score, s.key, f) {
                    dnum += s.weight * v;
                    dden += s.weight;
                }
            }
            if den > 0.0 && dden > 0.0 {
                errs.push(((num / den).round() - actual).abs());
                derrs.push(((dnum / dden).round() - actual).abs());
            }
        }
        if errs.len() >= 7 {
            e.n = errs.len();
            e.mae = mean(&errs).unwrap_or(0.0);
            e.default_mae = mean(&derrs).unwrap_or(0.0);
            e.within5 = errs.iter().filter(|v| **v <= 5.0).count() as f64 / errs.len() as f64;
            e.default_within5 =
                derrs.iter().filter(|v| **v <= 5.0).count() as f64 / derrs.len() as f64;
            cal.end_to_end.insert(score.to_string(), e);
        }
    }

    cal.steps = fit_steps(&days);
    cal.kcal = fit_kcal(&days, weight_kg);
    cal.goal = fit_goal(&days);
    cal.vo2 = fit_vo2(&days);
    cal.stress = fit_stress(&days);
    cal.resilience = fit_resilience(history, &feats);
    {
        let recent: Vec<&&Day> = days.iter().rev().take(365).collect();
        let deep: Vec<f64> = recent.iter().filter_map(|d| d.deep_min).collect();
        let rem: Vec<f64> = recent.iter().filter_map(|d| d.rem_min).collect();
        if deep.len() >= 30 && rem.len() >= 30 {
            cal.staging = Some(Staging {
                deep: quantiles(&deep, 20),
                rem: quantiles(&rem, 20),
                n: deep.len().min(rem.len()),
            });
        }
    }
    cal
}

fn fit_steps(days: &[&Day]) -> Option<StepModel> {
    let rows: Vec<(&Vec<f64>, f64)> = days
        .iter()
        .filter_map(|d| Some((d.met_basis.as_ref()?, d.steps?)))
        .filter(|(b, s)| b.iter().sum::<f64>() >= 900.0 && *s >= 500.0)
        .collect();
    // Ten full days is enough to try: the blocked cross-validation below keeps the fit only
    // if it beats the default curve on days it didn't see.
    if rows.len() < 10 {
        return None;
    }
    let k = MET_KNOTS.len();
    // ridge toward the default cadence with 0 ≤ w ≤ 220: a 12-variable box-constrained
    // least-squares problem, solved by exact coordinate descent on the Gram matrix
    let solve_with = |train: &[(&Vec<f64>, f64)], lam: f64| -> Vec<f64> {
        let mut g = vec![vec![0.0; k]; k];
        let mut h = vec![0.0; k];
        for (b, y) in train {
            for i in 0..k {
                h[i] += b[i] * y;
                for j in 0..k {
                    g[i][j] += b[i] * b[j];
                }
            }
        }
        for i in 0..k {
            g[i][i] += lam;
            h[i] += lam * DEFAULT_CADENCE[i];
        }
        let mut w = DEFAULT_CADENCE.to_vec();
        for _ in 0..500 {
            let mut delta = 0.0;
            for j in 0..k {
                if g[j][j] <= 0.0 {
                    continue;
                }
                let r: f64 = h[j] - (0..k).filter(|&i| i != j).map(|i| g[j][i] * w[i]).sum::<f64>();
                let nw = (r / g[j][j]).clamp(0.0, 220.0);
                delta += (nw - w[j]).abs();
                w[j] = nw;
            }
            if delta < 1e-6 {
                break;
            }
        }
        w
    };
    let ape = |w: &[f64], set: &[(&Vec<f64>, f64)]| -> Vec<f64> {
        set.iter()
            .map(|(b, y)| (steps_from_basis(b, w) - y).abs() / y * 100.0)
            .collect()
    };
    let default_mape = median(&ape(&DEFAULT_CADENCE, &rows)).unwrap_or(f64::NAN);
    // pick the ridge strength by blocked CV
    let mean_row: f64 = rows
        .iter()
        .map(|(b, _)| b.iter().map(|v| v * v).sum::<f64>())
        .sum::<f64>()
        / rows.len() as f64;
    let mut best: Option<(f64, f64)> = None;
    for lam_rel in [0.01, 0.1, 1.0, 10.0] {
        let lam = lam_rel * mean_row;
        let folds = 5;
        let n = rows.len();
        let mut errs = Vec::new();
        for f in 0..folds {
            let (lo, hi) = (f * n / folds, (f + 1) * n / folds);
            let train: Vec<(&Vec<f64>, f64)> = (0..n)
                .filter(|i| *i < lo || *i >= hi)
                .map(|i| rows[i])
                .collect();
            let w = solve_with(&train, lam);
            errs.extend(ape(&w, &rows[lo..hi]));
        }
        let m = median(&errs).unwrap_or(f64::NAN);
        if best.map_or(true, |(_, bm)| m < bm) {
            best = Some((lam, m));
        }
    }
    let (lam, mape) = best?;
    let cadence = solve_with(&rows, lam);
    Some(StepModel {
        cadence,
        n: rows.len(),
        mape,
        default_mape,
        used: mape < default_mape,
    })
}

/// Steps calibrated against your phone's own step counter (via Health Connect).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhoneStepModel {
    pub cadence: Vec<f64>,
    /// steps credited per `real_step` gait packet the ring recorded
    pub per_gait_packet: f64,
    pub hours: usize,
    pub days: usize,
    /// median absolute % error of daily totals vs. the phone, held out by day
    pub mape: f64,
    pub base_mape: f64,
    pub used: bool,
}

/// One hour paired with the phone: MET hat-basis, ring gait packets, phone steps, day.
pub struct PhoneHour {
    pub basis: Vec<f64>,
    pub gait: f64,
    pub steps: f64,
    pub day: i64,
}

/// Box-constrained ridge (toward `prior`) by exact coordinate descent.
fn box_ridge(rows: &[(&[f64], f64)], prior: &[f64], lam: f64, max: &[f64]) -> Vec<f64> {
    let k = prior.len();
    let mut g = vec![vec![0.0; k]; k];
    let mut h = vec![0.0; k];
    for (x, y) in rows {
        for i in 0..k {
            h[i] += x[i] * y;
            for j in 0..k {
                g[i][j] += x[i] * x[j];
            }
        }
    }
    for i in 0..k {
        g[i][i] += lam;
        h[i] += lam * prior[i];
    }
    let mut w = prior.to_vec();
    for _ in 0..500 {
        let mut delta = 0.0;
        for j in 0..k {
            if g[j][j] <= 0.0 {
                continue;
            }
            let r: f64 = h[j] - (0..k).filter(|&i| i != j).map(|i| g[j][i] * w[i]).sum::<f64>();
            let nw = (r / g[j][j]).clamp(0.0, max[j]);
            delta += (nw - w[j]).abs();
            w[j] = nw;
        }
        if delta < 1e-6 {
            break;
        }
    }
    w
}

/// Fit your steps to your phone's step counter. Hours when the phone clearly
/// wasn't with you (it counted far fewer steps than the ring's movement implies)
/// are dropped iteratively. Used only if it beats `prior` on held-out days.
pub fn fit_phone_steps(hours: &[PhoneHour], prior: &[f64]) -> Option<PhoneStepModel> {
    let k = MET_KNOTS.len();
    let mut prior_w = prior.to_vec();
    prior_w.push(0.0);
    let mut max = vec![220.0; k];
    max.push(60.0);
    let xs: Vec<Vec<f64>> = hours.iter().map(|h| h.basis.iter().copied().chain(std::iter::once(h.gait)).collect()).collect();
    let predict = |w: &[f64], x: &[f64]| x.iter().zip(w).map(|(a, b)| a * b).sum::<f64>();
    let mut keep: Vec<usize> = (0..hours.len()).collect();
    let scale: f64 = xs.iter().map(|x| x.iter().map(|v| v * v).sum::<f64>()).sum::<f64>() / xs.len().max(1) as f64;
    let lam = 0.05 * scale;
    let mut w = prior_w.clone();
    for _ in 0..3 {
        let rows: Vec<(&[f64], f64)> = keep.iter().map(|&i| (xs[i].as_slice(), hours[i].steps)).collect();
        if rows.len() < 48 {
            return None;
        }
        w = box_ridge(&rows, &prior_w, lam, &max);
        keep.retain(|&i| {
            let p = predict(&w, &xs[i]);
            !(p > 200.0 && hours[i].steps < 0.35 * p)
        });
    }
    let days: Vec<i64> = {
        let mut d: Vec<i64> = keep.iter().map(|&i| hours[i].day).collect();
        d.sort();
        d.dedup();
        d
    };
    if days.len() < 7 {
        return None;
    }
    // held-out by day: daily totals over the kept hours
    let folds = 5.min(days.len());
    let (mut errs, mut base_errs) = (Vec::new(), Vec::new());
    for f in 0..folds {
        let test_days: Vec<i64> = days.iter().enumerate().filter(|(i, _)| i % folds == f).map(|(_, d)| *d).collect();
        let train: Vec<(&[f64], f64)> = keep
            .iter()
            .filter(|&&i| !test_days.contains(&hours[i].day))
            .map(|&i| (xs[i].as_slice(), hours[i].steps))
            .collect();
        if train.len() < 24 {
            continue;
        }
        let wf = box_ridge(&train, &prior_w, lam, &max);
        for d in &test_days {
            let idx: Vec<usize> = keep.iter().copied().filter(|&i| hours[i].day == *d).collect();
            let truth: f64 = idx.iter().map(|&i| hours[i].steps).sum();
            if truth < 1000.0 {
                continue;
            }
            let p: f64 = idx.iter().map(|&i| predict(&wf, &xs[i])).sum();
            let b: f64 = idx.iter().map(|&i| predict(&prior_w, &xs[i])).sum();
            errs.push((p - truth).abs() / truth * 100.0);
            base_errs.push((b - truth).abs() / truth * 100.0);
        }
    }
    if errs.len() < 5 {
        return None;
    }
    let mape = median(&errs)?;
    let base_mape = median(&base_errs)?;
    Some(PhoneStepModel {
        cadence: w[..k].to_vec(),
        per_gait_packet: w[k],
        hours: keep.len(),
        days: days.len(),
        mape,
        base_mape,
        used: mape < base_mape * 0.9,
    })
}

fn fit_kcal(days: &[&Day], weight_kg: f64) -> Option<KcalModel> {
    let rows: Vec<(f64, f64)> = days
        .iter()
        .filter_map(|d| Some((d.kcal_per_kg? * weight_kg, d.active_kcal?)))
        .filter(|(x, y)| *x > 20.0 && *y > 20.0)
        .collect();
    if rows.len() < 20 {
        return None;
    }
    let ape = |k: f64, set: &[(f64, f64)]| -> Vec<f64> {
        set.iter()
            .map(|(x, y)| (k * x - y).abs() / y * 100.0)
            .collect()
    };
    let fit_k = |set: &[(f64, f64)]| {
        set.iter().map(|(x, y)| x * y).sum::<f64>()
            / set.iter().map(|(x, _)| x * x).sum::<f64>().max(1e-9)
    };
    let n = rows.len();
    let mut errs = Vec::new();
    for f in 0..5 {
        let (lo, hi) = (f * n / 5, (f + 1) * n / 5);
        let train: Vec<(f64, f64)> = (0..n)
            .filter(|i| *i < lo || *i >= hi)
            .map(|i| rows[i])
            .collect();
        errs.extend(ape(fit_k(&train), &rows[lo..hi]));
    }
    let mape = median(&errs).unwrap_or(f64::NAN);
    let default_mape = median(&ape(1.0, &rows)).unwrap_or(f64::NAN);
    let factor = fit_k(&rows).clamp(0.4, 2.5);
    Some(KcalModel {
        factor,
        n,
        mape,
        default_mape,
        used: mape < default_mape,
    })
}

fn fit_goal(days: &[&Day]) -> Option<GoalModel> {
    let rows: Vec<(f64, f64)> = days
        .iter()
        .rev()
        .take(120)
        .filter_map(|d| {
            Some((
                d.readiness_score
                    .or_else(|| d.oura.get("readiness").copied())?,
                d.target_kcal?,
            ))
        })
        .filter(|(_, t)| *t > 50.0)
        .collect();
    if rows.len() < 14 {
        let t: Vec<f64> = days
            .iter()
            .rev()
            .take(60)
            .filter_map(|d| d.target_kcal)
            .collect();
        return median(&t).map(|base| GoalModel {
            base,
            slope: 0.0,
            n: t.len(),
        });
    }
    let (mx, my) = (
        mean(&rows.iter().map(|r| r.0).collect::<Vec<_>>())?,
        mean(&rows.iter().map(|r| r.1).collect::<Vec<_>>())?,
    );
    let sxx: f64 = rows.iter().map(|r| (r.0 - mx).powi(2)).sum();
    let sxy: f64 = rows.iter().map(|r| (r.0 - mx) * (r.1 - my)).sum();
    let slope = if sxx > 1.0 {
        (sxy / sxx).clamp(-5.0, 25.0)
    } else {
        0.0
    };
    Some(GoalModel {
        base: my + slope * (75.0 - mx),
        slope,
        n: rows.len(),
    })
}

fn fit_vo2(days: &[&Day]) -> Option<Vo2Anchor> {
    let (d, vo2) = days
        .iter()
        .rev()
        .find_map(|d| d.oura.get("vo2max").map(|v| (d.day, *v)))?;
    let rhrs: Vec<f64> = days
        .iter()
        .filter(|x| (x.day - d).abs() <= 14)
        .filter_map(|x| x.lowest_hr)
        .collect();
    Some(Vo2Anchor {
        vo2,
        rhr: median(&rhrs)?,
        day: d,
    })
}

fn fit_stress(days: &[&Day]) -> Option<StressTarget> {
    let recent: Vec<&&Day> = days.iter().rev().take(120).collect();
    let s: Vec<f64> = recent.iter().filter_map(|d| d.stressed_min).collect();
    let r: Vec<f64> = recent.iter().filter_map(|d| d.restored_min).collect();
    if s.len() < 14 {
        return None;
    }
    Some(StressTarget {
        stressed_min: median(&s)?,
        restored_min: median(&r).unwrap_or(0.0),
        n: s.len(),
    })
}

/// Sleep-recovery input for resilience: recency-weighted 14-day mean of the night's
/// Sleep score and the RHR / HRV-balance / Recovery-index contributors.
pub fn sleep_recovery_series(subs: &BTreeMap<i64, f64>, day: i64) -> Option<f64> {
    let pairs: Vec<(i64, f64)> = (0..14)
        .filter_map(|k| subs.get(&(day - k)).map(|v| (k, *v)))
        .collect();
    (pairs.len() >= 5).then(|| ewma(&pairs)).flatten()
}

fn fit_resilience(history: &[Day], feats: &[Feats]) -> Option<ResilienceModel> {
    // nightly sleep-recovery composite from Oura's own sub-scores
    let mut nightly: BTreeMap<i64, f64> = BTreeMap::new();
    for d in history.iter().filter(|d| d.imported) {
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
    let mut x_sr = Vec::new();
    let mut y_sr = Vec::new();
    let mut x_dr = Vec::new();
    let mut y_dr = Vec::new();
    let mut x_st = Vec::new();
    let mut y_st = Vec::new();
    let mut lv: Vec<(i64, f64, [Option<f64>; 3])> = Vec::new();
    for (d, f) in history.iter().zip(feats) {
        if !d.imported {
            continue;
        }
        let sr = sleep_recovery_series(&nightly, d.day);
        let get = |k: &str| d.oura.get(k).copied();
        if let (Some(x), Some(y)) = (sr, get("resilience.sleep_recovery")) {
            x_sr.push(vec![x]);
            y_sr.push(y);
        }
        if let (Some(x), Some(y)) = (
            f.get("restored14w").copied(),
            get("resilience.daytime_recovery"),
        ) {
            x_dr.push(vec![x]);
            y_dr.push(y);
        }
        if let (Some(x), Some(y)) = (f.get("stressed14w").copied(), get("resilience.stress")) {
            x_st.push(vec![x]);
            y_st.push(y);
        }
        if let Some(level) = get("resilience_level") {
            lv.push((
                d.day,
                level,
                [
                    get("resilience.sleep_recovery"),
                    get("resilience.daytime_recovery"),
                    get("resilience.stress"),
                ],
            ));
        }
    }
    let fit1 = |x: &[Vec<f64>], y: &[f64], driver: &str| -> Option<Fitted> {
        if y.len() < 20 {
            return None;
        }
        let pred = cv_predict(Kind::Mono, x, y, 5)?;
        Some(Fitted {
            drivers: vec![driver.to_string()],
            curve: Curve::fit(Kind::Mono, x, y)?,
            n: y.len(),
            mae: mae(&pred, y),
            r2: r2(&pred, y),
            default_mae: None,
            used: true,
        })
    };
    let sleep_recovery = fit1(&x_sr, &y_sr, "sleep_recovery");
    let daytime_recovery = fit1(&x_dr, &y_dr, "restored14w");
    let stress = fit1(&x_st, &y_st, "stressed14w");
    // level = cut-points on a weighted mean of Oura's three contributors
    let full: Vec<(f64, [f64; 3])> = lv
        .iter()
        .filter_map(|(_, l, c)| Some((*l, [c[0]?, c[1]?, c[2]?])))
        .collect();
    let (weights, cuts, accuracy) = if full.len() >= 20 {
        let mut best = ([0.45, 0.25, 0.30], [50.0, 63.0, 75.0, 85.0], 0.0);
        for a in 0..=20 {
            for b in 0..=(20 - a) {
                let w = [a as f64 / 20.0, b as f64 / 20.0, (20 - a - b) as f64 / 20.0];
                let vals: Vec<(f64, f64)> = full
                    .iter()
                    .map(|(l, c)| (*l, w[0] * c[0] + w[1] * c[1] + w[2] * c[2]))
                    .collect();
                let mut sorted_vals = vals.clone();
                sorted_vals.sort_by(|a, b| a.1.total_cmp(&b.1));
                let mut cuts = [0.0; 4];
                for (k, cut) in cuts.iter_mut().enumerate() {
                    // the threshold between level k+1 and k+2 that misclassifies fewest:
                    // sweep candidates in order, counting errors with running totals
                    let lo = (k + 1) as f64;
                    let (mut low_at_or_above, mut high_below) = (sorted_vals.iter().filter(|(l, _)| *l <= lo).count(), 0usize);
                    let mut best_t = (f64::NAN, usize::MAX);
                    let mut i = 0;
                    while i < sorted_vals.len() {
                        let t = sorted_vals[i].1;
                        let errs = low_at_or_above + high_below;
                        if errs < best_t.1 {
                            best_t = (t, errs);
                        }
                        while i < sorted_vals.len() && sorted_vals[i].1 == t {
                            if sorted_vals[i].0 <= lo {
                                low_at_or_above -= 1;
                            } else {
                                high_below += 1;
                            }
                            i += 1;
                        }
                    }
                    *cut = best_t.0;
                }
                let mut sorted = cuts;
                sorted.sort_by(|a, b| a.total_cmp(b));
                let acc = vals
                    .iter()
                    .filter(|(l, v)| level_of(*v, &sorted) as f64 + 1.0 == *l)
                    .count() as f64
                    / vals.len() as f64;
                if acc > best.2 {
                    best = (w, sorted, acc);
                }
            }
        }
        best
    } else {
        ([0.45, 0.25, 0.30], [50.0, 63.0, 75.0, 85.0], f64::NAN)
    };
    if sleep_recovery.is_none() && daytime_recovery.is_none() && stress.is_none() && full.len() < 20
    {
        return None;
    }
    Some(ResilienceModel {
        sleep_recovery,
        daytime_recovery,
        stress,
        weights,
        cuts,
        accuracy,
        n: full.len(),
    })
}

/// 0-based level index (0 = Limited … 4 = Exceptional) for a combined value.
pub fn level_of(v: f64, cuts: &[f64; 4]) -> usize {
    cuts.iter().filter(|c| v >= **c).count()
}

/// VO₂max estimate. With an anchor (an Oura or lab value), your personal
/// HRmax/HRrest proportionality factor carries it forward as your resting heart
/// rate changes (Uth et al. 2004); without one, the mean of the heart-rate-ratio
/// estimate (age-adjusted factor) and the non-exercise estimate.
pub fn vo2_estimate(
    age: f64,
    female: bool,
    rhr_now: Option<f64>,
    hrmax_seen: Option<f64>,
    non_exercise: Option<f64>,
    anchor: Option<&Vo2Anchor>,
) -> (Option<f64>, &'static str) {
    let hrmax = (208.0 - 0.7 * age).max(hrmax_seen.unwrap_or(0.0));
    match (anchor, rhr_now) {
        (Some(a), Some(r)) if r > 30.0 && a.rhr > 30.0 => {
            let est = (a.vo2 * a.rhr / r).clamp(a.vo2 * 0.85, a.vo2 * 1.15);
            (Some(est), "anchored")
        }
        (Some(a), None) => (Some(a.vo2), "anchored"),
        (None, Some(r)) if r > 30.0 => {
            let pf =
                (15.0 - 0.06 * (age - 30.0)).clamp(11.5, 15.3) * if female { 0.95 } else { 1.0 };
            let uth = pf * hrmax / r;
            match non_exercise {
                Some(ne) => (Some((uth + ne) / 2.0), "heart_rate_ratio"),
                None => (Some(uth), "heart_rate_ratio"),
            }
        }
        _ => (non_exercise, "profile"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isotonic_fit_is_monotone_and_direction_aware() {
        let x: Vec<Vec<f64>> = (0..40).map(|i| vec![i as f64]).collect();
        let y: Vec<f64> = (0..40)
            .map(|i| 100.0 - i as f64 * 2.0 + if i % 3 == 0 { 3.0 } else { 0.0 })
            .collect();
        let c = Curve::fit(Kind::Mono, &x, &y).unwrap();
        let p: Vec<f64> = (0..40).map(|i| c.predict(&[i as f64])).collect();
        assert!(p.windows(2).all(|w| w[1] <= w[0] + 1e-9));
        assert!((p[0] - 100.0).abs() < 4.0);
    }

    #[test]
    fn weight_fit_recovers_weights_from_two_weeks_with_gaps() {
        // Oura's part-scores for 14 days, some missing (new-user baselines), and a
        // score made with weights unlike the built-in ones
        let w_true = [20.0, 2.0, 30.0, 10.0];
        let w0 = [15.0, 15.0, 15.0, 15.0];
        let v: Vec<Vec<Option<f64>>> = (0..14)
            .map(|i| {
                vec![
                    Some((i * 7 % 50) as f64 + 40.0),
                    Some((i * 13 % 60) as f64 + 30.0),
                    (i > 4).then(|| (i * 3 % 40) as f64 + 55.0),
                    Some((i * 11 % 45) as f64 + 50.0),
                ]
            })
            .collect();
        let y: Vec<f64> = v.iter().map(|r| combine(r, &w_true).unwrap()).collect();
        let w = fit_weights(&v, &y, &w0, 0.1);
        let err: f64 = v.iter().zip(&y).map(|(r, t)| (combine(r, &w).unwrap() - t).abs()).sum::<f64>() / 14.0;
        let base: f64 = v.iter().zip(&y).map(|(r, t)| (combine(r, &w0).unwrap() - t).abs()).sum::<f64>() / 14.0;
        assert!(err < 0.5 && base > 2.0, "fit {err:.2} vs built-in {base:.2}, {w:?}");
        // the second part barely counts in the truth
        assert!(w[1] < w[0] / 3.0, "{w:?}");
    }

    #[test]
    fn hrv_against_the_week_before() {
        let days: Vec<Day> = (0..10)
            .map(|i| Day { day: 100 + i, avg_hrv: Some(if i == 9 { 36.0 } else { 30.0 }), ..Default::default() })
            .collect();
        let f = engineer(&days, 8.0);
        assert!((f[9]["hrv_vs_week_pct"] - 20.0).abs() < 1e-9, "{:?}", f[9].get("hrv_vs_week_pct"));
        assert!(f[2].get("hrv_vs_week_pct").is_none(), "needs 3 nights before it");
    }

    #[test]
    fn bridge_lines_up_a_new_method_with_oura_history() {
        let day = |i: i64, hr: f64, hrv: f64| Day {
            day: i,
            lowest_hr: Some(hr),
            avg_hrv: Some(hrv),
            breath: Some(14.5),
            ..Default::default()
        };
        // a month of Oura nights around 60 bpm / HRV 30, then this app's own nights that
        // read 3 bpm higher and HRV 30 % higher for the same body
        let oura: Vec<Day> = (0..30).map(|i| day(i, 60.0 + (i % 3) as f64, 30.0 + (i % 5) as f64)).collect();
        let own: Vec<Day> = (30..60).map(|i| day(i, 63.0 + (i % 3) as f64, 1.3 * (30.0 + (i % 5) as f64))).collect();
        let o: Vec<&Day> = oura.iter().collect();
        let a: Vec<&Day> = own.iter().collect();
        assert!(Bridge::fit(&o, &a[..2]).shift.is_empty(), "two nights are too few");
        let b3 = Bridge::fit(&o, &a[..3]);
        let b = Bridge::fit(&o, &a);
        assert_eq!(b.nights, BRIDGE_NIGHTS);
        let hr = b.shift["lowest_hr"];
        assert!(b3.shift["lowest_hr"] < hr && hr > 2.4 && hr <= 3.0, "{b3:?} {b:?}");
        assert!((b.shift["avg_hrv"] - 1.3f64.powf(14.0 / 16.0)).abs() < 0.03, "{b:?}");
        assert!(b.shift["breath"].abs() < 1e-9);
        let mut d = day(61, 64.0, 39.0);
        b.apply(&mut d);
        assert!((d.lowest_hr.unwrap() - (64.0 - hr)).abs() < 1e-9);
        assert!(d.avg_hrv.unwrap() < 33.0);
        // no Oura history: nothing to line up with
        assert!(Bridge::fit(&o[..5], &a).shift.is_empty());
    }

    #[test]
    fn line_curve_holds_drivers_inside_the_fitted_range() {
        let x: Vec<Vec<f64>> = (0..10).map(|i| vec![5.0 + i as f64 * 0.3]).collect();
        let y: Vec<f64> = x.iter().map(|r| 100.0 - 8.0 * r[0]).collect(); // 60 → 38.4
        let c = Curve::fit(Kind::Lin, &x, &y).unwrap();
        assert!((c.predict(&[6.0]) - 52.0).abs() < 1.5, "{}", c.predict(&[6.0]));
        // days seen run 5.0–7.7: it follows the line one range-width further (to 10.4)…
        assert!(c.predict(&[9.0]) < c.predict(&[7.7]) - 8.0);
        // …and holds there instead of running on
        assert!((c.predict(&[12.0]) - c.predict(&[10.4])).abs() < 1e-9);
        // and an old saved line (no range) still predicts
        let old: Curve = serde_json::from_str(r#"{"kind":"lin","b":[2.0,10.0]}"#).unwrap();
        assert_eq!(old.predict(&[5.0]), 20.0);
    }

    #[test]
    fn recovery_hours_uses_tolerance() {
        // HR falls to 50 at hour 2 (52 by hour 1.5), wakes at hour 8
        let hr: Vec<(f64, f64)> = (0..=16)
            .map(|i| {
                (
                    i as f64 * 1800.0,
                    if i < 3 {
                        60.0 - i as f64 * 2.6
                    } else if i == 3 {
                        52.0
                    } else {
                        50.0
                    },
                )
            })
            .collect();
        let end = 8.0 * 3600.0;
        let strict = recovery_hours(&hr, end, 0.0).unwrap();
        let loose = recovery_hours(&hr, end, 2.0).unwrap();
        assert!(loose >= strict);
        assert!((strict - 6.0).abs() < 0.6, "{strict}");
    }

    #[test]
    fn align_moves_toward_target_distribution() {
        let ours: Vec<f64> = (0..60).map(|i| 30.0 + i as f64 * 0.5).collect(); // 30–60 min
        let target: Vec<f64> = (0..=20).map(|i| 50.0 + i as f64 * 2.0).collect(); // 50–90 min
        let mid = align(45.0, &ours, &target);
        assert!(mid > 60.0 && mid < 80.0, "{mid}");
        assert_eq!(align(45.0, &ours[..10], &target), 45.0);
    }

    #[test]
    fn phone_steps_fit_recovers_cadence_and_ignores_phone_left_behind() {
        // truth: 20 % fewer steps than the default cadence, plus 3 steps per gait packet
        let truth: Vec<f64> = DEFAULT_CADENCE.iter().map(|c| c * 0.8).collect();
        let mut hours = Vec::new();
        let mut s = 7u64;
        let mut u = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        for day in 0..30 {
            for _ in 0..12 {
                let mut b = vec![0.0; MET_KNOTS.len()];
                for _ in 0..60 {
                    let met = if u() < 0.3 { 3.0 + 2.0 * u() } else { 1.0 + 0.8 * u() };
                    met_basis_add(&mut b, met);
                }
                let gait = (u() * 40.0).round();
                let steps = steps_from_basis(&b, &truth) + 3.0 * gait;
                // a quarter of hours: the phone sat on a desk
                let phone = if u() < 0.25 { steps * 0.05 } else { steps * (1.0 + 0.03 * (u() - 0.5)) };
                hours.push(PhoneHour { basis: b, gait, steps: phone, day });
            }
        }
        let m = fit_phone_steps(&hours, &DEFAULT_CADENCE).unwrap();
        assert!(m.used && m.mape < m.base_mape, "{m:?}");
        assert!(m.mape < 6.0, "{m:?}");
    }

    #[test]
    fn vo2_anchor_tracks_resting_hr() {
        let a = Vo2Anchor {
            vo2: 45.0,
            rhr: 55.0,
            day: 0,
        };
        let (v, m) = vo2_estimate(35.0, false, Some(50.0), None, Some(40.0), Some(&a));
        assert_eq!(m, "anchored");
        assert!((v.unwrap() - 49.5).abs() < 0.01);
    }
}
