//! Cardiovascular age from the shape of your pulse.
//!
//! With the ring's `cva_ppg` feature on, a Ring 5 records short bursts of raw
//! pulse waveform (photoplethysmogram, PPG) overnight (`cva_raw_ppg_data`, tag
//! 0x81; about 10 seconds each). Oura feeds them to a proprietary model; this app
//! uses a published, model-free method instead:
//!
//! * The second derivative of the pulse wave (the "acceleration plethysmogram")
//!   has five waves, a–e. As arteries stiffen with age, b rises and c, d and e fall.
//! * Their combination, the aging index `(b − c − d − e) / a`, rose with age as
//!   `0.023 × age − 1.515` (r = 0.80) in Takazawa et al., "Assessment of vasoactive
//!   agents and vascular aging by the second derivative of photoplethysmogram
//!   waveform", Hypertension 1998.
//!
//! That study measured at the fingertip while seated; the ring reads at the base of
//! the finger during sleep, so the raw number is shifted. When your Oura history
//! has cardiovascular age values, the app lines its estimate up with them
//! ([`anchor_offset`]) and from then on follows how your pulse shape changes.

/// Decodes one burst of `cva_raw_ppg_data` bodies, carrying the running value
/// across records: `0x80` + 3 bytes is a signed 24-bit absolute sample, every
/// other byte a signed 8-bit delta.
pub fn decode(bodies: &[&[u8]]) -> Vec<f64> {
    let mut out = Vec::new();
    let mut acc: i32 = 0;
    for body in bodies {
        let mut i = 0usize;
        while i < body.len() {
            let b = body[i];
            if b == 0x80 && i + 3 < body.len() {
                let raw = (body[i + 1] as u32) | ((body[i + 2] as u32) << 8) | ((body[i + 3] as u32) << 16);
                acc = if raw & 0x80_0000 != 0 { (raw | 0xff00_0000) as i32 } else { raw as i32 };
                i += 4;
            } else {
                acc += i32::from(b as i8);
                i += 1;
            }
            out.push(acc as f64);
        }
    }
    out
}

/// Groups `(unix, body)` records into bursts (records under 2 seconds apart).
/// Returns `(start_unix, samples)`.
pub fn bursts(records: &[(f64, Vec<u8>)]) -> Vec<(f64, Vec<f64>)> {
    let mut sorted: Vec<&(f64, Vec<u8>)> = records.iter().collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut group: Vec<&(f64, Vec<u8>)> = Vec::new();
    let flush = |g: &mut Vec<&(f64, Vec<u8>)>, out: &mut Vec<(f64, Vec<f64>)>| {
        if let Some(first) = g.first() {
            let bodies: Vec<&[u8]> = g.iter().map(|r| r.1.as_slice()).collect();
            out.push((first.0, decode(&bodies)));
        }
        g.clear();
    };
    for r in sorted {
        if group.last().is_some_and(|l| r.0 - l.0 >= 2.0) {
            flush(&mut group, &mut out);
        }
        group.push(r);
    }
    flush(&mut group, &mut out);
    out
}

/// Second-order Butterworth section (RBJ cookbook), run forward then backward.
fn biquad(x: &[f64], fs: f64, fc: f64, high: bool) -> Vec<f64> {
    let w0 = 2.0 * std::f64::consts::PI * fc / fs;
    let (s, c) = w0.sin_cos();
    // Butterworth: Q = 1/√2, alpha = sin(w0) / (2Q)
    let alpha = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    let (b0, b1, b2) = if high { ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0) } else { ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0) };
    let (a0, a1, a2) = (1.0 + alpha, -2.0 * c, 1.0 - alpha);
    let run = |v: &[f64]| {
        let mut y = vec![0.0; v.len()];
        let (mut x1, mut x2, mut y1, mut y2) = (v.first().copied().unwrap_or(0.0), v.first().copied().unwrap_or(0.0), 0.0, 0.0);
        if !high {
            y1 = x1;
            y2 = x1;
        }
        for (i, &x0) in v.iter().enumerate() {
            let y0 = (b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
            y[i] = y0;
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = y0;
        }
        y
    };
    let fwd = run(x);
    let mut rev: Vec<f64> = fwd.into_iter().rev().collect();
    rev = run(&rev);
    rev.into_iter().rev().collect()
}

fn smooth(x: &[f64], half: usize) -> Vec<f64> {
    let n = x.len();
    (0..n)
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = (i + half + 1).min(n);
            x[lo..hi].iter().sum::<f64>() / (hi - lo) as f64
        })
        .collect()
}

fn diff(x: &[f64], fs: f64) -> Vec<f64> {
    let n = x.len();
    (0..n)
        .map(|i| {
            let a = x[i.saturating_sub(1)];
            let b = x[(i + 1).min(n - 1)];
            (b - a) * fs / 2.0
        })
        .collect()
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f64 * p) as usize]
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

/// The a–e waves of one beat's second derivative, from its steepest upstroke `u`.
fn waves(d2: &[f64], u: usize, fs: f64) -> Option<[f64; 5]> {
    let s = |sec: f64| (sec * fs).round() as usize;
    let n = d2.len();
    let lo = u.checked_sub(s(0.15))?;
    let (ia, a) = (lo..=u).map(|i| (i, d2[i])).max_by(|x, y| x.1.total_cmp(&y.1))?;
    if a <= 0.0 {
        return None;
    }
    let end = (ia + s(0.5)).min(n - 1);
    let b_end = (ia + s(0.2)).min(end);
    let (ib, b) = (ia + 1..=b_end).map(|i| (i, d2[i])).min_by(|x, y| x.1.total_cmp(&y.1))?;
    // local extrema after b: c (max), d (min), e (max)
    let mut found = Vec::new();
    let mut want_max = true;
    let mut i = ib + 1;
    while i + 1 <= end && found.len() < 3 {
        let (p, q, r) = (d2[i - 1], d2[i], d2[i + 1]);
        if want_max && q >= p && q > r {
            found.push(q);
            want_max = false;
        } else if !want_max && q <= p && q < r {
            found.push(q);
            want_max = true;
        }
        i += 1;
    }
    if found.len() < 3 {
        return None;
    }
    Some([a, b, found[0], found[1], found[2]])
}

/// Aging index of one burst: the median over its beats, with the number of beats
/// used. `None` when under 3 beats had all five waves or under half the beats did.
pub fn aging_index(samples: &[f64], fs: f64) -> Option<(f64, usize)> {
    if samples.len() < (4.0 * fs) as usize {
        return None;
    }
    let mut y = biquad(samples, fs, 0.5, true);
    y = biquad(&y, fs, 10.0, false);
    let mut d1 = smooth(&diff(&y, fs), (0.01 * fs) as usize);
    // a pulse rises faster than it falls: if the raw signal falls faster, it's inverted
    let up = pct(&d1, 0.99);
    let down = -pct(&d1, 0.01);
    if down > up {
        y.iter_mut().for_each(|v| *v = -*v);
        d1.iter_mut().for_each(|v| *v = -*v);
    }
    let d2 = smooth(&diff(&d1, fs), (0.012 * fs) as usize);
    let thr = 0.45 * pct(&d1, 0.97);
    let gap = (0.33 * fs) as usize;
    let mut ups: Vec<usize> = Vec::new();
    for i in 1..d1.len() - 1 {
        if d1[i] > thr && d1[i] >= d1[i - 1] && d1[i] > d1[i + 1] {
            match ups.last() {
                Some(&l) if i - l < gap => {
                    if d1[i] > d1[l] {
                        *ups.last_mut().unwrap() = i;
                    }
                }
                _ => ups.push(i),
            }
        }
    }
    let mut agis: Vec<f64> = Vec::new();
    let mut tried = 0usize;
    for &u in &ups {
        if u < (0.2 * fs) as usize || u + (0.6 * fs) as usize >= d2.len() {
            continue;
        }
        tried += 1;
        if let Some([a, b, c, d, e]) = waves(&d2, u, fs) {
            let agi = (b - c - d - e) / a;
            let ba = b / a;
            if (-3.0..=0.3).contains(&ba) && (-4.0..=4.0).contains(&agi) {
                agis.push(agi);
            }
        }
    }
    if agis.len() < 3 || (agis.len() as f64) < tried as f64 * 0.5 {
        return None;
    }
    let n = agis.len();
    median(&mut agis).map(|m| (m, n))
}

/// Vascular age from an aging index (Takazawa 1998), kept within 15–95.
pub fn age_of(agi: f64) -> f64 {
    ((agi + 1.515) / 0.023).clamp(15.0, 95.0)
}

/// A night's aging index: the median over bursts that passed, with the burst count.
/// Needs 3 bursts.
pub fn night(bursts: &[(f64, Vec<f64>)], fs: f64) -> Option<(f64, usize)> {
    let mut v: Vec<f64> = bursts.iter().filter_map(|(_, s)| aging_index(s, fs).map(|x| x.0)).collect();
    if v.len() < 3 {
        return None;
    }
    let n = v.len();
    median(&mut v).map(|m| (m, n))
}

/// Years to add to the app's raw estimate so its typical value matches your Oura
/// history's cardiovascular age: needs 3 app nights and 2 Oura values; kept within
/// ±25 years.
pub fn anchor_offset(app_ages: &[f64], oura_ages: &[f64]) -> Option<f64> {
    if app_ages.len() < 3 || oura_ages.len() < 2 {
        return None;
    }
    let (mut a, mut o) = (app_ages.to_vec(), oura_ages.to_vec());
    Some((median(&mut o)? - median(&mut a)?).clamp(-25.0, 25.0))
}

/// `(estimate, low, high)` from recent nightly raw ages and the anchor offset:
/// the median, give or take 1.5 × the nights' median absolute deviation, at least
/// ±5 years (the published relation's spread between people is wide).
pub fn range(raw_ages: &[f64], offset: f64) -> Option<(f64, f64, f64)> {
    if raw_ages.len() < 3 {
        return None;
    }
    let mut v: Vec<f64> = raw_ages.iter().map(|a| a + offset).collect();
    let mid = median(&mut v)?;
    let mut dev: Vec<f64> = v.iter().map(|a| (a - mid).abs()).collect();
    let half = (1.5 * median(&mut dev)?).max(5.0).round();
    Some((mid.round(), (mid - half).round(), (mid + half).round()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic pulse train: a systolic wave and a reflected wave whose size
    /// and timing stand in for arterial stiffness (stiff = bigger and earlier).
    fn pulses(seconds: f64, fs: f64, bpm: f64, reflected: f64, delay: f64) -> Vec<f64> {
        let n = (seconds * fs) as usize;
        let period = 60.0 / bpm;
        let g = |t: f64, mu: f64, sd: f64| (-(t - mu).powi(2) / (2.0 * sd * sd)).exp();
        (0..n)
            .map(|i| {
                let t = i as f64 / fs;
                let ph = t % period;
                let v = g(ph, 0.15, 0.045) + reflected * g(ph, 0.15 + delay, 0.06) + 0.25 * g(ph, 0.48, 0.05);
                1000.0 + 400.0 * v + 30.0 * (t * 0.3).sin()
            })
            .collect()
    }

    #[test]
    fn decodes_the_captured_burst_format() {
        let body = [0x80u8, 0x29, 0xc5, 0x07, 0x02, 0xfe, 0xfe, 0xfe, 0xfd, 0xfa, 0xfb, 0xf7, 0xfd, 0x03];
        let s = decode(&[&body]);
        assert_eq!(s[0], 0x07c529 as f64);
        assert_eq!(s[1], s[0] + 2.0);
        assert_eq!(s.len(), 11);
        // the running value carries into the next record
        let more = decode(&[&body, &[0x05u8, 0x05]]);
        assert_eq!(more[12], more[10] + 10.0);
        let b = bursts(&[(10.0, body.to_vec()), (10.5, vec![1, 1]), (40.0, body.to_vec())]);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].1.len(), 13);
    }

    #[test]
    fn stiffer_pulses_read_older() {
        let fs = 140.0;
        let young = aging_index(&pulses(10.0, fs, 55.0, 0.35, 0.22), fs).expect("young pulse");
        let old = aging_index(&pulses(10.0, fs, 55.0, 0.75, 0.11), fs).expect("old pulse");
        assert!(old.0 > young.0, "young {young:?} old {old:?}");
        assert!(young.1 >= 5);
        // an inverted signal (reflective sensor) reads the same
        let inv: Vec<f64> = pulses(10.0, fs, 55.0, 0.35, 0.22).iter().map(|v| 3000.0 - v).collect();
        let flipped = aging_index(&inv, fs).unwrap();
        assert!((flipped.0 - young.0).abs() < 0.05, "{flipped:?} vs {young:?}");
        // too short or flat
        assert!(aging_index(&pulses(2.0, fs, 55.0, 0.35, 0.22), fs).is_none());
        assert!(aging_index(&vec![1000.0; 1400], fs).is_none());
    }

    #[test]
    fn age_mapping_and_anchoring() {
        assert!((age_of(0.023 * 40.0 - 1.515) - 40.0).abs() < 1e-9);
        assert_eq!(age_of(-5.0), 15.0);
        assert_eq!(anchor_offset(&[50.0, 52.0, 48.0], &[35.0, 36.0]), Some(-14.0));
        assert_eq!(anchor_offset(&[50.0], &[35.0, 36.0]), None);
        assert_eq!(range(&[50.0, 52.0, 48.0], -14.0), Some((36.0, 31.0, 41.0)));
        // noisy nights widen the range
        assert_eq!(range(&[40.0, 60.0, 50.0, 30.0, 70.0], 0.0), Some((50.0, 35.0, 65.0)));
        assert_eq!(range(&[50.0, 52.0], 0.0), None);
    }
}
