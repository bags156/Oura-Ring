//! A synthetic Oura data export (Membership Hub format) with a known "truth":
//! sub-scores come from curves and weights that differ from the app's built-in
//! ones, so tests can check that calibration recovers them — and demo mode can
//! show a calibrated app before you have a real export.

use std::io::Write;

use serde_json::json;

use crate::calib::{self, pw, Day, Feats};

struct Rng(u64);

impl Rng {
    fn u(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn n(&mut self) -> f64 {
        let (a, b) = (self.u().max(1e-12), self.u());
        (-2.0 * a.ln()).sqrt() * (2.0 * std::f64::consts::PI * b).cos()
    }
}

/// One synthetic night with physiology tied to the stages: deep sleep lowers heart
/// rate and raises HRV, REM raises and destabilises heart rate with lower HRV and
/// near-total stillness, wake brings movement and a higher heart rate. Used by the
/// synthetic Oura export and by the demo ring database, so a staging model trained
/// on one has something real to find in the other.
pub struct SynthNight {
    /// 30-second stages: 1 deep, 2 light, 3 REM, 4 awake
    pub stages: Vec<u8>,
    /// 5-minute heart rate and RMSSD
    pub hr5: Vec<f64>,
    pub rmssd5: Vec<f64>,
    /// 30-second movement class (1–4) and the ring's motion-seconds for it
    pub movement: Vec<u8>,
    pub motion_seconds: Vec<u8>,
}

pub fn synth_night(u: &mut dyn FnMut() -> f64, epochs: usize, rhr: f64, rmssd: f64) -> SynthNight {
    let n = |u: &mut dyn FnMut() -> f64| {
        let (a, b) = (u().max(1e-12), u());
        (-2.0 * a.ln()).sqrt() * (2.0 * std::f64::consts::PI * b).cos()
    };
    // hypnogram: latency, ~90-minute cycles (deep early, REM late), brief awakenings
    let mut stages = Vec::with_capacity(epochs);
    let latency = (16.0 + 14.0 * u()) as usize;
    stages.extend(std::iter::repeat_n(4u8, latency.min(epochs)));
    let mut cycle_no = 0usize;
    while stages.len() < epochs {
        let cycle = (170.0 + 40.0 * u()) as usize;
        let deep = ((60.0 - 15.0 * cycle_no as f64) * (0.7 + 0.6 * u())).max(0.0) as usize;
        let rem = ((12.0 + 12.0 * cycle_no as f64) * (0.7 + 0.6 * u())) as usize;
        let light_a = (14.0 + 12.0 * u()) as usize;
        for pos in 0..cycle {
            let c = if pos < light_a {
                2
            } else if pos < light_a + deep {
                1
            } else if pos < cycle.saturating_sub(rem) {
                2
            } else {
                3
            };
            stages.push(c);
        }
        cycle_no += 1;
    }
    stages.truncate(epochs);
    let mut k = latency;
    while k < epochs {
        if u() < 0.006 {
            let len = 1 + (u() * 6.0) as usize;
            for s in stages.iter_mut().skip(k).take(len) {
                *s = 4;
            }
            k += len;
        }
        k += 1;
    }
    let tail = (2.0 + u() * 6.0) as usize;
    for s in stages.iter_mut().rev().take(tail) {
        *s = 4;
    }
    // per-epoch latent physiology
    let mut hr_e = Vec::with_capacity(epochs);
    let mut lr_e = Vec::with_capacity(epochs);
    let mut movement = Vec::with_capacity(epochs);
    let mut motion_seconds = Vec::with_capacity(epochs);
    let mut drift = 0.0;
    for (i, &c) in stages.iter().enumerate() {
        let frac = i as f64 / epochs.max(1) as f64;
        drift = 0.98 * drift + 0.25 * n(u);
        let trend = 5.0 * (frac - 0.45).powi(2) * 4.0;
        let (dh, dl, sd) = match c {
            1 => (-3.5, 0.28, 0.6),
            2 => (0.0, 0.0, 1.0),
            3 => (3.5, -0.18, 2.6),
            _ => (8.0, -0.32, 2.0),
        };
        hr_e.push(rhr + trend + dh + sd * n(u) + drift);
        lr_e.push(rmssd.ln() + dl + 0.12 * n(u));
        let r = u();
        let (p2, p3, p4) = match c {
            1 => (0.008, 0.002, 0.0),
            2 => (0.05, 0.02, 0.004),
            3 => (0.025, 0.006, 0.0),
            _ => (0.25, 0.15, 0.08),
        };
        let m = if r < p4 { 4 } else if r < p4 + p3 { 3 } else if r < p4 + p3 + p2 { 2 } else { 1 };
        movement.push(m);
        motion_seconds.push(match m {
            1 => 0,
            2 => 1 + (u() * 3.0) as u8,
            3 => 4 + (u() * 7.0) as u8,
            _ => 11 + (u() * 19.0) as u8,
        });
    }
    let mut hr5 = Vec::new();
    let mut rmssd5 = Vec::new();
    for chunk in (0..epochs).collect::<Vec<_>>().chunks(10) {
        let h = chunk.iter().map(|&i| hr_e[i]).sum::<f64>() / chunk.len() as f64;
        let l = chunk.iter().map(|&i| lr_e[i]).sum::<f64>() / chunk.len() as f64;
        hr5.push((h + 0.4 * n(u)).round());
        rmssd5.push((l.exp() + 2.0 * n(u)).max(6.0).round());
    }
    SynthNight { stages, hr5, rmssd5, movement, motion_seconds }
}

/// The ring's own on-board staging, simulated: it agrees with the "true" stages
/// only partly (it confuses deep and REM with light sleep), so demo mode shows
/// what a personal model can add.
pub fn ring_view_of(stages: &[u8], u: &mut dyn FnMut() -> f64) -> Vec<u8> {
    let mut out = stages.to_vec();
    for block in out.chunks_mut(10) {
        if u() < 0.35 {
            for c in block.iter_mut() {
                if *c == 1 || *c == 3 {
                    *c = 2;
                }
            }
        }
    }
    out
}

const TRUE_CADENCE: [f64; 12] = [
    0.0, 8.0, 30.0, 55.0, 80.0, 98.0, 108.0, 118.0, 126.0, 140.0, 150.0, 155.0,
];
const TRUE_KCAL: f64 = 1.08;

fn truth_sub(score: &str, key: &str, f: &Feats) -> Option<f64> {
    let g = |k: &str| f.get(k).copied();
    let v = match (score, key) {
        ("sleep", "total_sleep") => pw(
            g("total_sleep_h")?,
            &[
                (5.0, 40.0),
                (6.0, 62.0),
                (7.0, 82.0),
                (7.5, 90.0),
                (8.2, 100.0),
                (9.5, 98.0),
            ],
        ),
        ("sleep", "efficiency") => pw(
            g("efficiency")?,
            &[
                (75.0, 35.0),
                (82.0, 60.0),
                (88.0, 82.0),
                (93.0, 96.0),
                (96.0, 100.0),
            ],
        ),
        ("sleep", "restfulness") => {
            100.0 - 260.0 * g("awake_frac")? + 0.3 * (g("efficiency")? - 88.0)
        }
        ("sleep", "rem_sleep") => pw(
            g("rem_min")?,
            &[(40.0, 40.0), (70.0, 70.0), (100.0, 92.0), (120.0, 100.0)],
        ),
        ("sleep", "deep_sleep") => pw(
            g("deep_min")?,
            &[(30.0, 40.0), (60.0, 75.0), (85.0, 95.0), (100.0, 100.0)],
        ),
        ("sleep", "latency") => pw(
            g("latency_min")?,
            &[
                (2.0, 60.0),
                (8.0, 90.0),
                (15.0, 100.0),
                (25.0, 92.0),
                (45.0, 60.0),
            ],
        ),
        ("sleep", "timing") => {
            100.0 - 3.5 * (g("mid_h")? - 27.0).powi(2) - 12.0 * g("mid_reg").unwrap_or(0.0)
        }
        ("readiness", "resting_heart_rate") => pw(
            g("rhr_delta")?,
            &[
                (-8.0, 92.0),
                (-3.0, 100.0),
                (0.0, 96.0),
                (2.0, 86.0),
                (4.0, 70.0),
                (7.0, 48.0),
            ],
        ),
        ("readiness", "previous_night") => pw(
            g("sleep_score")?,
            &[
                (50.0, 45.0),
                (65.0, 65.0),
                (75.0, 80.0),
                (85.0, 96.0),
                (90.0, 100.0),
            ],
        ),
        ("readiness", "hrv_balance") => pw(
            g("hrv_bal_pct")?,
            &[
                (-25.0, 30.0),
                (-12.0, 60.0),
                (-4.0, 85.0),
                (2.0, 97.0),
                (8.0, 100.0),
            ],
        ),
        ("readiness", "body_temperature") => 100.0 - 70.0 * g("temp_dev")?.abs(),
        ("readiness", "sleep_balance") => pw(
            g("sleep_bal_h")?,
            &[(6.0, 45.0), (6.8, 70.0), (7.4, 88.0), (7.9, 100.0)],
        ),
        ("readiness", "previous_day_activity") => pw(
            g("prev_act_ratio")?,
            &[
                (0.2, 55.0),
                (0.7, 85.0),
                (1.0, 96.0),
                (1.5, 100.0),
                (2.5, 80.0),
            ],
        ),
        ("readiness", "recovery_index") => pw(
            g("recovery_h_4")?,
            &[(1.0, 30.0), (3.0, 62.0), (5.0, 88.0), (6.5, 100.0)],
        ),
        ("readiness", "activity_balance") => pw(
            g("act_bal_ratio")?,
            &[
                (0.5, 55.0),
                (0.85, 88.0),
                (1.0, 97.0),
                (1.2, 100.0),
                (1.8, 80.0),
            ],
        ),
        ("readiness", "sleep_regularity") => pw(
            g("regularity_h")?,
            &[(0.3, 98.0), (0.6, 88.0), (1.0, 72.0), (1.6, 52.0)],
        ),
        ("activity", "stay_active") => pw(
            g("inactive_h")?,
            &[(6.0, 100.0), (8.0, 85.0), (10.0, 62.0), (12.0, 40.0)],
        ),
        ("activity", "move_every_hour") => pw(
            g("long_inactive")?,
            &[(0.0, 100.0), (1.0, 80.0), (2.0, 62.0), (4.0, 35.0)],
        ),
        ("activity", "meet_daily_targets") => pw(
            g("target_days7")?,
            &[
                (0.0, 10.0),
                (2.0, 45.0),
                (4.0, 75.0),
                (6.0, 95.0),
                (7.0, 100.0),
            ],
        ),
        ("activity", "training_frequency") => pw(
            g("train_days7_15")?,
            &[(0.0, 20.0), (2.0, 65.0), (3.0, 85.0), (5.0, 100.0)],
        ),
        ("activity", "training_volume") => pw(
            g("volume7")?,
            &[
                (200.0, 30.0),
                (800.0, 62.0),
                (1500.0, 88.0),
                (2200.0, 100.0),
            ],
        ),
        ("activity", "recovery_time") => {
            pw(g("easy_days7")?, &[(0.0, 60.0), (1.0, 90.0), (2.0, 100.0)])
        }
        _ => return None,
    };
    Some(v.clamp(1.0, 100.0))
}

fn truth_weight(score: &str, key: &str) -> f64 {
    match (score, key) {
        ("sleep", "total_sleep") => 33.0,
        ("sleep", "efficiency") => 11.0,
        ("sleep", "restfulness") => 16.0,
        ("sleep", "rem_sleep") => 11.0,
        ("sleep", "deep_sleep") => 9.0,
        ("sleep", "latency") => 10.0,
        ("sleep", "timing") => 10.0,
        ("readiness", "resting_heart_rate") => 16.0,
        ("readiness", "previous_night") => 13.0,
        ("readiness", "hrv_balance") => 15.0,
        ("readiness", "body_temperature") => 11.0,
        ("readiness", "sleep_balance") => 12.0,
        ("readiness", "previous_day_activity") => 8.0,
        ("readiness", "recovery_index") => 10.0,
        ("readiness", "activity_balance") => 7.0,
        ("readiness", "sleep_regularity") => 8.0,
        ("activity", "stay_active") => 16.0,
        ("activity", "move_every_hour") => 29.0,
        ("activity", "meet_daily_targets") => 23.0,
        ("activity", "training_frequency") => 11.0,
        ("activity", "training_volume") => 12.0,
        ("activity", "recovery_time") => 9.0,
        _ => 0.0,
    }
}

/// Score every day of `score` with the truth model; writes `score` and its
/// contributors into `Day::oura`.
fn apply_truth(days: &mut [Day], score: &str, rng: &mut Rng) {
    let feats = calib::engineer(days, 8.0);
    for (d, f) in days.iter_mut().zip(&feats) {
        let (mut num, mut den) = (0.0, 0.0);
        for s in calib::specs_for(score) {
            let w = truth_weight(score, s.key);
            if let Some(v) = truth_sub(score, s.key, f) {
                let v = (v + 1.2 * rng.n()).clamp(1.0, 100.0).round();
                d.oura.insert(format!("{score}.{}", s.key), v);
                num += w * v;
                den += w;
            }
        }
        if den >= 60.0 {
            let total = (num / den).round();
            d.oura.insert(score.to_string(), total);
            match score {
                "sleep" => d.sleep_score = Some(total),
                "readiness" => d.readiness_score = Some(total),
                _ => {}
            }
        }
    }
}

struct Raw {
    met: Vec<f64>,
    hr: Vec<f64>,
    night: SynthNight,
    bed_start_naive: f64,
    bed_end_naive: f64,
    nap: bool,
    run: Option<(f64, f64)>,
}

fn iso(naive: f64, tz_hours: f64) -> String {
    let day = (naive / 86_400.0).floor() as i64;
    let sec = naive - day as f64 * 86_400.0;
    let (y, m, d) = oura_summary::civil(day);
    let (hh, mm, ss) = (
        (sec / 3600.0) as i64,
        ((sec % 3600.0) / 60.0) as i64,
        (sec % 60.0) as i64,
    );
    let off = (tz_hours * 60.0).round() as i64;
    let sign = if off < 0 { '-' } else { '+' };
    format!(
        "{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.000{sign}{:02}:{:02}",
        off.abs() / 60,
        off.abs() % 60
    )
}

pub(crate) fn ymd(day: i64) -> String {
    let (y, m, d) = oura_summary::civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Stretches the synthetic ring is off: (days before today, from hour, to hour), local.
pub const RING_OFF: [(i64, f64, f64); 2] = [(1, 13.0, 14.0), (3, 17.5, 21.75)];

/// Generate `n_days` of history ending on `last_day` (days since epoch), in
/// `tz_hours`, as an Oura export ZIP at `path`.
pub fn write_export(
    path: &str,
    n_days: u32,
    last_day: i64,
    tz_hours: f64,
    seed: u64,
) -> std::io::Result<()> {
    let mut rng = Rng(seed | 1);
    let first = last_day - n_days as i64 + 1;
    let mut days: Vec<Day> = Vec::new();
    let mut raws: Vec<Raw> = Vec::new();
    let weight = 78.0;
    let mut sick = 0;
    for day in first..=last_day {
        let weekend = matches!((day + 4).rem_euclid(7), 0 | 6);
        if sick == 0 && rng.u() < 0.02 {
            sick = 3;
        }
        let ill = sick > 0;
        sick = (sick - 1).max(0);
        let mut d = Day {
            day,
            imported: true,
            ..Default::default()
        };
        let bed_h = 23.1 + 0.5 * rng.n() + if weekend { 0.6 } else { 0.0 };
        let in_bed = (470.0 + 35.0 * rng.n()).clamp(300.0, 620.0);
        let base_rhr = 52.0 + 2.0 * rng.n() + if ill { 5.0 } else { 0.0 };
        let base_rmssd = (58.0 + 8.0 * rng.n() - if ill { 12.0 } else { 0.0 }).max(15.0);
        let night = {
            let mut u = || rng.u();
            synth_night(&mut u, (in_bed * 2.0) as usize, base_rhr, base_rmssd)
        };
        let count = |c: u8| night.stages.iter().filter(|&&x| x == c).count() as f64 * 0.5;
        let (deep, light, rem, awake) = (count(1), count(2), count(3), count(4));
        let total = deep + light + rem;
        d.in_bed_min = Some(in_bed.round());
        d.total_sleep_min = Some(total);
        d.efficiency = Some((total / in_bed * 100.0).round());
        d.deep_min = Some(deep);
        d.rem_min = Some(rem);
        d.light_min = Some(light);
        d.awake_min = Some(awake);
        d.latency_min = Some(night.stages.iter().position(|&c| c != 4).unwrap_or(0) as f64 * 0.5);
        let bed_start_naive = (day - 1) as f64 * 86_400.0 + bed_h * 3600.0;
        let bed_end_naive = bed_start_naive + in_bed * 60.0;
        d.bed_start_h = Some(if bed_h < 12.0 { bed_h + 24.0 } else { bed_h });
        d.bed_end_h = Some((bed_end_naive.rem_euclid(86_400.0)) / 3600.0);
        d.lowest_hr = night.hr5.iter().copied().reduce(f64::min);
        d.avg_hrv = Some((night.rmssd5.iter().sum::<f64>() / night.rmssd5.len().max(1) as f64).round());
        d.temp_dev = Some(((0.15 * rng.n() + if ill { 0.7 } else { 0.0 }) * 100.0).round() / 100.0);
        d.breath = Some((14.5 + 0.6 * rng.n()).max(8.0));
        let hr = night.hr5.clone();
        for (k, tol) in calib::RECOVERY_TOLS.iter().enumerate() {
            let pts: Vec<(f64, f64)> = hr
                .iter()
                .enumerate()
                .map(|(i, b)| (bed_start_naive + i as f64 * 300.0, *b))
                .collect();
            d.recovery_h[k] = calib::recovery_hours(&pts, bed_end_naive, *tol);
        }
        // daytime minute METs from 04:00
        let wake_min = ((bed_end_naive - (day as f64 * 86_400.0 + 4.0 * 3600.0)) / 60.0)
            .clamp(0.0, 600.0) as usize;
        let mut met = vec![0.95; 1440];
        for m in met
            .iter_mut()
            .skip(wake_min)
            .take(1140usize.saturating_sub(wake_min))
        {
            *m = (1.35 + 0.25 * rng.n()).clamp(1.0, 2.6);
        }
        let bouts = 2 + (rng.u() * 5.0) as usize;
        for _ in 0..bouts {
            let s = wake_min + (rng.u() * 800.0) as usize;
            let len = 6 + (rng.u() * 22.0) as usize;
            let lvl = 3.0 + rng.u() * 1.4;
            for m in met.iter_mut().skip(s).take(len) {
                *m = lvl + 0.3 * rng.n();
            }
        }
        let mut run = None;
        if !ill && rng.u() < 0.35 {
            let s = wake_min + 60 + (rng.u() * 600.0) as usize;
            let len = 25 + (rng.u() * 30.0) as usize;
            for m in met.iter_mut().skip(s).take(len) {
                *m = 8.5 + 0.8 * rng.n();
            }
            let start = day as f64 * 86_400.0 + 4.0 * 3600.0 + s as f64 * 60.0;
            run = Some((start, start + len as f64 * 60.0));
        }
        // long sedentary stretch on some days
        if rng.u() < 0.5 {
            let s = wake_min + 200 + (rng.u() * 300.0) as usize;
            for m in met.iter_mut().skip(s).take(70 + (rng.u() * 80.0) as usize) {
                *m = 1.1;
            }
        }
        let mut basis = vec![0.0; calib::MET_KNOTS.len()];
        let (mut kcal, mut inactive, mut med, mut high, mut train) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let (mut run_len, mut long) = (0, 0.0);
        for (i, m) in met.iter().enumerate() {
            calib::met_basis_add(&mut basis, *m);
            kcal += (m - 1.0).max(0.0) / 60.0;
            let awake = i >= wake_min && i < 1140;
            if awake && *m < 1.5 {
                inactive += 1.0;
                run_len += 1;
                if run_len == 60 {
                    long += 1.0;
                }
            } else {
                run_len = 0;
            }
            if *m >= 6.0 {
                high += 1.0;
            } else if *m >= 3.0 {
                med += 1.0;
            }
            if *m >= 3.0 {
                train += m;
            }
        }
        let noise = 1.0 + 0.04 * rng.n();
        d.steps = Some((calib::steps_from_basis(&basis, &TRUE_CADENCE) * noise).round());
        d.active_kcal = Some((TRUE_KCAL * kcal * weight * (1.0 + 0.03 * rng.n())).round());
        d.total_kcal = Some(d.active_kcal.unwrap_or(0.0) + 1750.0);
        d.inactive_min = Some(inactive);
        d.long_inactive = Some(long);
        d.medium_min = Some(med);
        d.high_min = Some(high);
        d.train_met_min = Some(train.round());
        d.stressed_min = Some(
            (55.0 + 35.0 * rng.n() + if ill { 40.0 } else { 0.0 })
                .max(0.0)
                .round(),
        );
        d.restored_min = Some(
            (80.0 + 35.0 * rng.n() - 0.5 * (d.stressed_min.unwrap_or(55.0) - 55.0))
                .max(0.0)
                .round(),
        );
        days.push(d);
        raws.push(Raw {
            met,
            hr,
            night,
            bed_start_naive,
            bed_end_naive,
            nap: rng.u() < 0.08,
            run,
        });
    }

    // scores, in dependency order
    apply_truth(&mut days, "sleep", &mut rng);
    for d in days.iter_mut() {
        d.target_kcal = Some(450.0);
    }
    apply_truth(&mut days, "readiness", &mut rng);
    for d in days.iter_mut() {
        let r = d.readiness_score.unwrap_or(75.0);
        d.target_kcal = Some(((450.0 + 6.0 * (r - 75.0)) / 10.0).round() * 10.0);
    }
    for d in days.iter_mut() {
        d.oura.retain(|k, _| !k.starts_with("readiness"));
        d.readiness_score = None;
    }
    apply_truth(&mut days, "readiness", &mut rng);
    apply_truth(&mut days, "activity", &mut rng);
    // resilience from the truth sub-scores
    let feats = calib::engineer(&days, 8.0);
    let mut nightly = std::collections::BTreeMap::new();
    for d in &days {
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
            nightly.insert(d.day, v.iter().sum::<f64>() / v.len() as f64);
        }
    }
    for (d, f) in days.iter_mut().zip(&feats) {
        let (Some(sr), Some(r14), Some(s14)) = (
            calib::sleep_recovery_series(&nightly, d.day),
            f.get("restored14w"),
            f.get("stressed14w"),
        ) else {
            continue;
        };
        let a = pw(
            sr,
            &[(55.0, 30.0), (70.0, 60.0), (80.0, 80.0), (90.0, 100.0)],
        )
        .round();
        let b = pw(
            *r14,
            &[(30.0, 30.0), (70.0, 60.0), (110.0, 85.0), (150.0, 100.0)],
        )
        .round();
        let c = pw(
            *s14,
            &[(20.0, 100.0), (50.0, 80.0), (90.0, 55.0), (140.0, 30.0)],
        )
        .round();
        let combined = 0.4 * a + 0.3 * b + 0.3 * c;
        let level = calib::level_of(combined, &[52.0, 62.0, 72.0, 82.0]);
        d.oura.insert("resilience.sleep_recovery".into(), a);
        d.oura.insert("resilience.daytime_recovery".into(), b);
        d.oura.insert("resilience.stress".into(), c);
        d.oura.insert("resilience_level".into(), (level + 1) as f64);
    }

    // write the CSVs ---------------------------------------------------------
    let contributors = |d: &Day, score: &str| -> String {
        let m: serde_json::Map<String, serde_json::Value> = d
            .oura
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&format!("{score}."))
                    .map(|c| (c.to_string(), json!(*v as i64)))
            })
            .collect();
        q(&serde_json::Value::Object(m).to_string())
    };
    let opt = |v: Option<f64>| v.map(|x| format!("{x}")).unwrap_or_default();
    let mut sleep_csv = String::from("id;contributors;day;score;timestamp\n");
    let mut ready_csv = String::from(
        "id;contributors;day;score;temperature_deviation;temperature_trend_deviation;timestamp\n",
    );
    let mut act_csv = String::from("id;class_5_min;score;active_calories;average_met_minutes;contributors;high_activity_met_minutes;high_activity_time;inactivity_alerts;medium_activity_met_minutes;medium_activity_time;met;sedentary_time;steps;target_calories;total_calories;day;timestamp\n");
    let mut model_csv = String::from("id;average_breath;average_heart_rate;average_hrv;awake_time;bedtime_end;bedtime_start;day;deep_sleep_duration;efficiency;heart_rate;latency;light_sleep_duration;lowest_heart_rate;readiness;rem_sleep_duration;time_in_bed;total_sleep_duration;type;hrv;movement_30_sec;sleep_phase_30_sec;sleep_phase_5_min\n");
    let mut stress_csv = String::from("id;day;day_summary;recovery_high;stress_high\n");
    let mut res_csv = String::from("id;contributors;day;level\n");
    let mut vo2_csv = String::from("id;day;timestamp;vo2_max\n");
    let mut work_csv = String::from(
        "id;activity;calories;day;distance;end_datetime;intensity;label;source;start_datetime\n",
    );
    for (i, (d, r)) in days.iter().zip(&raws).enumerate() {
        let date = ymd(d.day);
        let ts = iso(d.day as f64 * 86_400.0, tz_hours);
        if d.oura.contains_key("sleep") {
            sleep_csv += &format!(
                "s{i};{};{date};{};{ts}\n",
                contributors(d, "sleep"),
                d.oura["sleep"]
            );
        }
        if d.oura.contains_key("readiness") {
            ready_csv += &format!(
                "r{i};{};{date};{};{};;{ts}\n",
                contributors(d, "readiness"),
                d.oura["readiness"],
                opt(d.temp_dev)
            );
        }
        // the ring comes off now and then: charging for an hour yesterday afternoon, and
        // left off one evening three days ago (Oura reports MET 0.1 while it's off)
        let mut minutes = r.met.clone();
        for (when, from_h, to_h) in RING_OFF {
            if d.day == last_day - when {
                for m in minutes.iter_mut().take(((to_h - 4.0) * 60.0) as usize).skip(((from_h - 4.0) * 60.0) as usize) {
                    *m = 0.1;
                }
            }
        }
        let met = json!({ "interval": 60.0, "items": minutes.iter().map(|m| (m * 10.0).round() / 10.0).collect::<Vec<_>>(), "timestamp": iso(d.day as f64 * 86_400.0 + 4.0 * 3600.0, tz_hours) });
        act_csv += &format!(
            "a{i};;{};{};;{};{};{};{};{};{};{};{};{};{};{};{date};{ts}\n",
            d.oura
                .get("activity")
                .map(|v| v.to_string())
                .unwrap_or_default(),
            opt(d.active_kcal),
            contributors(d, "activity"),
            "",
            d.high_min.map(|m| m * 60.0).unwrap_or(0.0),
            opt(d.long_inactive),
            "",
            d.medium_min.map(|m| m * 60.0).unwrap_or(0.0),
            q(&met.to_string()),
            d.inactive_min.map(|m| m * 60.0).unwrap_or(0.0),
            opt(d.steps),
            opt(d.target_kcal),
            opt(d.total_kcal),
        );
        let hr = json!({ "interval": 300.0, "items": r.hr, "timestamp": iso(r.bed_start_naive, tz_hours) });
        let readiness = json!({ "score": d.readiness_score, "temperature_deviation": d.temp_dev });
        let s = |m: Option<f64>| m.map(|m| (m * 60.0).to_string()).unwrap_or_default();
        model_csv += &format!(
            "m{i};{};{};{};{};{};{};{date};{};{};{};{};{};{};{};{};{};{};long_sleep;{};{};{};{}\n",
            opt(d.breath.map(|b| (b * 10.0).round() / 10.0)),
            d.lowest_hr.map(|l| l + 6.0).unwrap_or(0.0),
            opt(d.avg_hrv),
            s(d.awake_min),
            iso(r.bed_end_naive, tz_hours),
            iso(r.bed_start_naive, tz_hours),
            s(d.deep_min),
            opt(d.efficiency),
            q(&hr.to_string()),
            s(d.latency_min),
            s(d.light_min),
            opt(d.lowest_hr),
            q(&readiness.to_string()),
            s(d.rem_min),
            s(d.in_bed_min),
            s(d.total_sleep_min),
            q(&json!({ "interval": 300.0, "items": r.night.rmssd5, "timestamp": iso(r.bed_start_naive, tz_hours) }).to_string()),
            r.night.movement.iter().map(|c| char::from(b'0' + c)).collect::<String>(),
            r.night.stages.iter().map(|c| char::from(b'0' + c)).collect::<String>(),
            r.night.stages.chunks(10).map(|b| {
                let mut n = [0usize; 5];
                for &c in b { n[c as usize] += 1; }
                char::from(b'0' + (1..=4).max_by_key(|&c| n[c]).unwrap_or(2) as u8)
            }).collect::<String>(),
        );
        if r.nap {
            let nap_start = d.day as f64 * 86_400.0 + 14.5 * 3600.0;
            model_csv += &format!(
                "n{i};;;;300;{};{};{date};300;80;;300;900;60;;0;1500;1200;sleep;;;;\n",
                iso(nap_start + 1500.0, tz_hours),
                iso(nap_start, tz_hours)
            );
        }
        let summary = match (d.stressed_min, d.restored_min) {
            (Some(s), Some(r)) if s > 100.0 && s > r => "stressful",
            (Some(s), Some(r)) if r > 110.0 && r > s => "restored",
            _ => "normal",
        };
        stress_csv += &format!(
            "t{i};{date};{summary};{};{}\n",
            d.restored_min.unwrap_or(0.0) * 60.0,
            d.stressed_min.unwrap_or(0.0) * 60.0
        );
        if let Some(l) = d.oura.get("resilience_level") {
            res_csv += &format!(
                "z{i};{};{date};{}\n",
                contributors(d, "resilience"),
                calib::LEVELS[*l as usize - 1].to_ascii_lowercase()
            );
        }
        if i % 30 == 29 {
            let rhr: Vec<f64> = days[i.saturating_sub(14)..=i]
                .iter()
                .filter_map(|x| x.lowest_hr)
                .collect();
            let v = 44.0 * 52.0 / (rhr.iter().sum::<f64>() / rhr.len().max(1) as f64);
            vo2_csv += &format!("v{i};{date};{ts};{:.1}\n", v);
        }
        if let Some((s, e)) = r.run {
            work_csv += &format!(
                "w{i};running;{:.0};{date};{:.0};{};hard;;autodetected;{}\n",
                (e - s) / 60.0 * 11.0,
                (e - s) / 60.0 * 170.0,
                iso(e, tz_hours),
                iso(s, tz_hours)
            );
        }
    }
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in [
        ("App Data/dailysleep.csv", &sleep_csv),
        ("App Data/dailyreadiness.csv", &ready_csv),
        ("App Data/dailyactivity.csv", &act_csv),
        ("App Data/sleepmodel.csv", &model_csv),
        ("App Data/dailystress.csv", &stress_csv),
        ("App Data/dailyresilience.csv", &res_csv),
        ("App Data/vo2max.csv", &vo2_csv),
        ("App Data/workout.csv", &work_csv),
        (
            "App Data/heartrate.csv",
            &"id;bpm;source;timestamp\n1;60;awake;2024-01-01T10:00:00+00:00\n".to_string(),
        ),
        ("__MACOSX/App Data/._dailysleep.csv", &"junk".to_string()),
    ] {
        zip.start_file(name, opts).map_err(std::io::Error::other)?;
        zip.write_all(body.as_bytes())?;
    }
    zip.finish().map_err(std::io::Error::other)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history;

    #[test]
    fn two_weeks_of_history_already_tune_the_scores() {
        // a new account: 14 days, tuned each morning on the days before only
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("oura.zip");
        write_export(zip.to_str().unwrap(), 14, 20_000, -6.0, 11).unwrap();
        let days = history::parse_export(&zip, -6.0).unwrap().days;
        let feats = crate::calib::engineer(&days, 8.0);
        let (mut tuned, mut builtin) = (Vec::new(), Vec::new());
        for i in 9..days.len() {
            let cal = crate::calib::fit(&days[..i], 78.0, 8.0);
            let Some(oura) = days[i].oura.get("sleep").copied() else { continue };
            let (mut n, mut d, mut bn, mut bd) = (0.0, 0.0, 0.0, 0.0);
            for s in crate::calib::specs_for("sleep") {
                if let (Some(v), _) = cal.sub("sleep", s.key, &feats[i]) {
                    let w = cal.weight("sleep", s.key, s.weight);
                    n += w * v;
                    d += w;
                }
                if let Some(v) = crate::calib::default_sub("sleep", s.key, &feats[i]) {
                    bn += s.weight * v;
                    bd += s.weight;
                }
            }
            tuned.push((n / d - oura).abs());
            builtin.push((bn / bd - oura).abs());
        }
        let m = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        assert!(tuned.len() >= 4);
        assert!(m(&tuned) < m(&builtin) * 0.7, "tuned {:.1} vs built-in {:.1}", m(&tuned), m(&builtin));
    }

    #[test]
    fn calibration_recovers_a_users_curves_from_an_export() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("oura.zip");
        write_export(zip.to_str().unwrap(), 240, 20_000, -6.0, 7).unwrap();
        let journal = dir.path().join("journal.db");
        let j = journal.to_str().unwrap();
        let out = history::import(j, &zip, 78.0, 34.0, -6.0, 1.7e9).unwrap();
        let imp = &out["import"];
        assert_eq!(imp["days"], 240, "{imp}");
        assert!(imp["sleep_scores"].as_u64().unwrap() >= 230, "{imp}");
        assert!(imp["workouts_added"].as_u64().unwrap() > 40, "{imp}");
        let cal = history::load_calibration(j);
        for score in ["sleep", "readiness", "activity"] {
            let e = &cal.end_to_end[score];
            assert!(
                e.mae < e.default_mae,
                "{score}: calibrated {} vs default {}",
                e.mae,
                e.default_mae
            );
            assert!(e.mae < 3.0, "{score}: {}", e.mae);
        }
        // the per-user steps model beats the generic one
        let s = cal.steps.as_ref().unwrap();
        assert!(s.used && s.mape < s.default_mape && s.mape < 8.0, "{s:?}");
        let k = cal.kcal.as_ref().unwrap();
        assert!((k.factor - TRUE_KCAL).abs() < 0.05, "{k:?}");
        let g = cal.goal.as_ref().unwrap();
        assert!(
            (g.slope - 6.0).abs() < 1.5 && (g.base - 450.0).abs() < 25.0,
            "{g:?}"
        );
        assert!(cal.vo2.is_some() && cal.stress.is_some() && cal.staging.is_some());
        let r = cal.resilience.as_ref().unwrap();
        assert!(r.accuracy > 0.8, "{r:?}");
        // the recovery tolerance the truth used (4 bpm) is the one picked
        let ri = &cal.contributors["readiness.recovery_index"];
        assert_eq!(ri.drivers, vec!["recovery_h_4"]);
        // the personal staging model learns Oura's staging of these nights
        let st = history::status(j);
        let m = &st["staging"];
        assert_eq!(m["available"], true, "{st}");
        assert!(m["accuracy"].as_f64().unwrap() > 0.7, "{m}");
        assert!(m["accuracy"].as_f64().unwrap() > m["baseline_accuracy"].as_f64().unwrap() + 0.1, "{m}");
        assert!(m["kappa"].as_f64().unwrap() > 0.5, "{m}");
        assert_eq!(st["staging_used"], true);
        // re-import is idempotent
        let again = history::import(j, &zip, 78.0, 34.0, -6.0, 1.7e9).unwrap();
        assert_eq!(again["import"]["workouts_added"], 0);
        assert_eq!(history::load_history(j).len(), 240);
    }
}
