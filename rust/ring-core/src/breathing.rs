//! Nighttime breathing: an estimate of breathing disturbances per hour of sleep from
//! what the ring records overnight, without Oura's cloud model.
//!
//! Two published, model-free signals are combined:
//!
//! * **Cyclic heart-rate surges** (cyclic variation of heart rate, CVHR). Each pause
//!   or shallowing of breathing ends with a brief surge in heart rate as you
//!   breathe again; counting surges per hour tracks the apnea–hypopnea index
//!   (Hayano et al., 2011, "Screening for obstructive sleep apnea by cyclic
//!   variation of heart rate"). Uses the overnight beat-to-beat intervals.
//! * **Oxygen dips**: falls of 3 points or more below the recent blood-oxygen level
//!   (the oxygen desaturation index), when the ring samples blood oxygen at least
//!   once a minute.
//!
//! Neither matches Oura's breathing disturbance index exactly, so once the app has
//! 10 nights of its own and 14 nights of Oura's index from your history, it scales
//! its estimate to match your Oura history's typical level ([`anchor`]).

/// What the app measured for one night.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NightBreathing {
    /// Cyclic heart-rate surges per hour of usable overnight beats.
    pub surges_per_h: Option<f64>,
    /// Oxygen dips per hour, when blood oxygen was sampled at least once a minute.
    pub dips_per_h: Option<f64>,
    /// 5th percentile of the night's blood-oxygen readings.
    pub low_spo2: Option<f64>,
    /// Minutes with blood oxygen under 90%.
    pub below90_min: Option<f64>,
}

impl NightBreathing {
    /// The app's raw index: the mean of the signals it has.
    pub fn raw(&self) -> Option<f64> {
        match (self.surges_per_h, self.dips_per_h) {
            (Some(a), Some(b)) => Some((a + b) / 2.0),
            (a, b) => a.or(b),
        }
    }
}

/// Heart rate at 1 Hz between `start` and `end` (unix seconds) from beat packets
/// `(start_unix, ibis_ms)`. `None` marks seconds without beats close by.
fn hr_1hz(beats: &[(f64, Vec<f64>)], start: f64, end: f64) -> Vec<Option<f64>> {
    let n = ((end - start).max(0.0)) as usize;
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for (t0, ibis) in beats {
        if *t0 > end + 60.0 || *t0 + 120.0 < start {
            continue;
        }
        let mut t = *t0;
        let mut recent: Vec<f64> = Vec::new();
        for &ibi in ibis {
            t += ibi / 1000.0;
            if !(300.0..=2000.0).contains(&ibi) {
                continue;
            }
            // drop beats more than 30% away from the median of the last five (artefacts)
            let reference = {
                let mut r = recent.clone();
                r.sort_by(|a, b| a.total_cmp(b));
                r.get(r.len() / 2).copied()
            };
            recent.push(ibi);
            if recent.len() > 5 {
                recent.remove(0);
            }
            if reference.is_some_and(|p| (ibi - p).abs() / p > 0.3) {
                continue;
            }
            if t >= start && t < end {
                pts.push((t, 60_000.0 / ibi));
            }
        }
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![None; n];
    for w in pts.windows(2) {
        let ((ta, ha), (tb, hb)) = (w[0], w[1]);
        if tb - ta > 3.0 {
            continue;
        }
        let (ia, ib) = ((ta - start).ceil() as usize, ((tb - start).floor() as usize).min(n.saturating_sub(1)));
        for i in ia..=ib {
            if i < n {
                let t = start + i as f64;
                let f = if tb > ta { (t - ta) / (tb - ta) } else { 0.0 };
                out[i] = Some(ha + (hb - ha) * f.clamp(0.0, 1.0));
            }
        }
    }
    out
}

/// Cyclic heart-rate surges per hour: heart rate rising 6 bpm or more above the
/// surrounding minute's median for at least 4 seconds (and under a minute), surges at
/// least 20 seconds apart. `None` with under 2 hours of usable beats.
pub fn surges_per_hour(beats: &[(f64, Vec<f64>)], start: f64, end: f64) -> Option<f64> {
    let hr = hr_1hz(beats, start, end);
    let n = hr.len();
    // 5-second smoothing
    let smooth: Vec<Option<f64>> = (0..n)
        .map(|i| {
            let lo = i.saturating_sub(2);
            let hi = (i + 3).min(n);
            let v: Vec<f64> = hr[lo..hi].iter().flatten().copied().collect();
            (v.len() >= 3 && hr[i].is_some()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        })
        .collect();
    let valid = smooth.iter().filter(|x| x.is_some()).count();
    if valid < 2 * 3600 {
        return None;
    }
    // centred 60-second median baseline, sampled every 5 s to keep it cheap
    let step = 5;
    let mut base: Vec<Option<f64>> = vec![None; n];
    let mut i = 0;
    while i < n {
        let lo = i.saturating_sub(30);
        let hi = (i + 30).min(n);
        let mut v: Vec<f64> = smooth[lo..hi].iter().flatten().copied().collect();
        if v.len() >= 30 {
            v.sort_by(|a, b| a.total_cmp(b));
            let m = v[v.len() / 2];
            for b in base.iter_mut().skip(i).take(step) {
                *b = Some(m);
            }
        }
        i += step;
    }
    let mut count = 0usize;
    let mut run = 0usize;
    let mut last_end: Option<usize> = None;
    for k in 0..n {
        let up = matches!((smooth[k], base[k]), (Some(h), Some(b)) if h - b >= 6.0);
        if up {
            run += 1;
        } else {
            if (4..60).contains(&run) && last_end.is_none_or(|e| k - run >= e + 20) {
                count += 1;
                last_end = Some(k);
            }
            run = 0;
        }
    }
    Some(count as f64 / (valid as f64 / 3600.0))
}

/// Blood-oxygen readings `(unix, percent)` → oxygen dips per hour, the 5th percentile
/// and minutes under 90%. Dips need a reading in at least 80% of the night's minutes;
/// the other two work with any spacing.
pub fn oxygen(samples: &[(f64, f64)], start: f64, end: f64) -> (Option<f64>, Option<f64>, Option<f64>) {
    let mut s: Vec<(f64, f64)> = samples
        .iter()
        .copied()
        .filter(|(t, p)| *t >= start && *t < end && (70.0..=100.0).contains(p))
        .collect();
    if s.len() < 10 {
        return (None, None, None);
    }
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut vals: Vec<f64> = s.iter().map(|x| x.1).collect();
    vals.sort_by(|a, b| a.total_cmp(b));
    let low = vals[vals.len() / 20];
    let gaps: Vec<f64> = s.windows(2).map(|w| w[1].0 - w[0].0).filter(|g| *g > 0.0).collect();
    let mut g = gaps.clone();
    g.sort_by(|a, b| a.total_cmp(b));
    let spacing = g.get(g.len() / 2).copied().unwrap_or(300.0);
    let below90 = s
        .windows(2)
        .filter(|w| w[0].1 < 90.0)
        .map(|w| (w[1].0 - w[0].0).min(spacing * 2.0))
        .sum::<f64>()
        / 60.0;
    // dips need near-continuous sampling: a reading in at least 80% of the minutes
    let minutes: std::collections::HashSet<i64> = s.iter().map(|(t, _)| (t / 60.0).floor() as i64).collect();
    let span_min = ((s.last().unwrap().0 - s[0].0) / 60.0).max(1.0);
    let continuous = spacing <= 60.0 && minutes.len() as f64 / span_min >= 0.8;
    let dips = continuous.then(|| {
        let mut count = 0usize;
        let mut last: Option<f64> = None;
        for (i, &(t, p)) in s.iter().enumerate() {
            let prior: Vec<f64> = s[..i].iter().rev().take_while(|(tt, _)| t - tt <= 180.0).map(|x| x.1).collect();
            if prior.len() < 3 {
                continue;
            }
            let mut pr = prior.clone();
            pr.sort_by(|a, b| a.total_cmp(b));
            let base = pr[pr.len() * 3 / 4];
            if p <= base - 3.0 && last.is_none_or(|l| t - l >= 30.0) {
                count += 1;
                last = Some(t);
            }
        }
        let hours = (s.last().unwrap().0 - s[0].0) / 3600.0;
        (hours >= 2.0).then(|| count as f64 / hours)
    });
    (dips.flatten(), Some(low), Some((below90 * 10.0).round() / 10.0 + 0.0))
}

pub fn night(beats: &[(f64, Vec<f64>)], spo2: &[(f64, f64)], start: f64, end: f64) -> NightBreathing {
    let (dips, low, below90) = oxygen(spo2, start, end);
    NightBreathing { surges_per_h: surges_per_hour(beats, start, end), dips_per_h: dips, low_spo2: low, below90_min: below90 }
}

/// Scale factor that maps the app's raw index onto your Oura history's typical
/// breathing disturbance index: the ratio of medians, kept within 0.25–4. Needs 10
/// app nights and 14 Oura nights.
pub fn anchor(app_raw: &[f64], oura_bdi: &[f64]) -> Option<f64> {
    if app_raw.len() < 10 || oura_bdi.len() < 14 {
        return None;
    }
    let med = |v: &[f64]| {
        let mut s = v.to_vec();
        s.sort_by(|a, b| a.total_cmp(b));
        s[s.len() / 2]
    };
    let (a, o) = (med(app_raw), med(oura_bdi));
    (a > 0.5).then(|| (o / a).clamp(0.25, 4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A night of beats at `base` bpm with a surge of +15 bpm for 10 s every `every` s.
    fn beats(hours: f64, base: f64, every: Option<f64>) -> Vec<(f64, Vec<f64>)> {
        let mut out = Vec::new();
        let mut t = 0.0;
        let end = hours * 3600.0;
        while t < end {
            let start = t;
            let mut ibis = Vec::new();
            for _ in 0..30 {
                let in_surge = every.is_some_and(|e| (t % e) < 10.0 && t > 60.0);
                let bpm = base + if in_surge { 15.0 } else { 0.0 };
                let ibi = 60_000.0 / bpm;
                ibis.push(ibi);
                t += ibi / 1000.0;
            }
            out.push((start, ibis));
        }
        out
    }

    #[test]
    fn counts_cyclic_heart_rate_surges() {
        let quiet = surges_per_hour(&beats(4.0, 55.0, None), 0.0, 4.0 * 3600.0).unwrap();
        assert!(quiet < 1.0, "{quiet}");
        // a surge every 2 minutes → 30 an hour
        let busy = surges_per_hour(&beats(4.0, 55.0, Some(120.0)), 0.0, 4.0 * 3600.0).unwrap();
        assert!((25.0..=32.0).contains(&busy), "{busy}");
        // too little data
        assert!(surges_per_hour(&beats(1.0, 55.0, None), 0.0, 3600.0).is_none());
    }

    #[test]
    fn counts_oxygen_dips_and_low_readings() {
        // every 30 s for 4 h at 96%, dipping to 91% once every 5 minutes
        let s: Vec<(f64, f64)> = (0..480)
            .map(|i| {
                let t = i as f64 * 30.0;
                (t, if i % 10 == 9 { 91.0 } else { 96.0 })
            })
            .collect();
        let (dips, low, below) = oxygen(&s, 0.0, 4.0 * 3600.0 + 1.0);
        let d = dips.unwrap();
        assert!((11.0..=13.0).contains(&d), "{d}");
        assert_eq!(low, Some(91.0));
        assert_eq!(below, Some(0.0));
        // sparse sampling: no dips, but the low reading still counts
        let sparse: Vec<(f64, f64)> = (0..50).map(|i| (i as f64 * 300.0, if i == 7 { 88.0 } else { 95.0 })).collect();
        let (d2, low2, below2) = oxygen(&sparse, 0.0, 50.0 * 300.0);
        assert!(d2.is_none());
        assert_eq!(low2, Some(95.0));
        assert!(below2.unwrap() > 4.0);
    }

    #[test]
    fn anchors_to_your_oura_history() {
        let app = vec![20.0; 12];
        let oura = vec![10.0; 20];
        assert_eq!(anchor(&app, &oura), Some(0.5));
        assert_eq!(anchor(&app[..5], &oura), None);
        let nb = NightBreathing { surges_per_h: Some(10.0), dips_per_h: Some(6.0), ..Default::default() };
        assert_eq!(nb.raw(), Some(8.0));
    }
}
