//! A personal sleep-staging model, trained on your own Oura history.
//!
//! Oura's hypnogram comes from a model on the phone that this app can't use (it is
//! encrypted with a key Oura's servers deliver). Its published predecessor (Altini &
//! Kinnunen, *Sensors* 2021) is a gradient-boosted tree classifier over per-night
//! normalised accelerometer, temperature, heart-rate-variability and circadian
//! features; HRV and circadian features carried it from 60 % to 79 % four-stage
//! agreement with polysomnography.
//!
//! Your Oura export holds, for every night, Oura's own 30-second stages next to the
//! 5-minute heart rate and HRV and the 30-second movement the ring measured — and
//! the ring computes those same 5-minute HR/RMSSD values on board (`hrv_event`).
//! So we train the same kind of model on *your* nights with Oura's stages as the
//! labels, smooth it with your own stage-transition statistics (an HMM), measure it
//! on nights it never saw, and run it on the ring's data after the switch.

use serde::{Deserialize, Serialize};

/// Signals for one night. Times are seconds on any consistent clock.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NightSignals {
    pub start: f64,
    pub end: f64,
    /// Local clock hour of `start` (e.g. 23.25).
    pub clock_start_h: f64,
    /// 5-minute heart rate `(t, bpm)`.
    pub hr: Vec<(f64, f64)>,
    /// 5-minute RMSSD `(t, ms)`.
    pub rmssd: Vec<(f64, f64)>,
    /// Movement class per 30-second epoch from `start` (1 = none … 4 = active),
    /// Oura's `movement_30_sec` scale.
    pub movement: Vec<u8>,
}

/// Stage codes as Oura writes them: 1 = deep, 2 = light, 3 = REM, 4 = awake.
pub const K: usize = 4;
pub const NF: usize = 24;
pub const FEATURE_NAMES: [&str; NF] = [
    "hr_n", "hr_n_m10", "hr_n_m30", "hr_slope", "hr_sd15", "hr_above_min", "rm_n", "rm_n_m15", "rm_n_m30", "rm_sd30",
    "rm_slope", "mv", "mv_cnt1", "mv_cnt5", "mv_cnt15", "since_move", "until_move", "progress", "h_since", "h_to_end",
    "clock_cos", "clock_sin", "homeostatic", "night_len",
];

fn interp_series(s: &[(f64, f64)], t: f64) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    if t <= s[0].0 {
        return Some(s[0].1);
    }
    for w in s.windows(2) {
        if t <= w[1].0 {
            let (a, b) = (w[0], w[1]);
            if b.0 - a.0 > 1800.0 {
                // a gap: nearest side
                return Some(if t - a.0 < b.0 - t { a.1 } else { b.1 });
            }
            return Some(a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0).max(1e-9));
        }
    }
    Some(s[s.len() - 1].1)
}

fn pctl(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f64 * p).round() as usize]
}

/// Prefix sums for O(1) window means / variances.
struct Prefix {
    s: Vec<f64>,
    q: Vec<f64>,
}

impl Prefix {
    fn new(v: &[f64]) -> Self {
        let mut s = vec![0.0; v.len() + 1];
        let mut q = vec![0.0; v.len() + 1];
        for (i, x) in v.iter().enumerate() {
            s[i + 1] = s[i] + x;
            q[i + 1] = q[i] + x * x;
        }
        Prefix { s, q }
    }
    fn range(&self, k: usize, before: usize, after: usize) -> (usize, usize) {
        let n = self.s.len() - 1;
        (k.saturating_sub(before), (k + after + 1).min(n))
    }
    fn mean(&self, k: usize, before: usize, after: usize) -> f64 {
        let (a, b) = self.range(k, before, after);
        (self.s[b] - self.s[a]) / (b - a).max(1) as f64
    }
    fn sum(&self, k: usize, before: usize, after: usize) -> f64 {
        let (a, b) = self.range(k, before, after);
        self.s[b] - self.s[a]
    }
    fn sd(&self, k: usize, w: usize) -> f64 {
        let (a, b) = self.range(k, w, w);
        let n = (b - a).max(1) as f64;
        let m = (self.s[b] - self.s[a]) / n;
        ((self.q[b] - self.q[a]) / n - m * m).max(0.0).sqrt()
    }
}

/// Per-epoch features (30-second epochs from `start`), or `None` if the night has
/// too little heart data to stage.
pub fn features(n: &NightSignals) -> Option<Vec<[f32; NF]>> {
    let epochs = ((n.end - n.start) / 30.0).floor() as usize;
    if epochs < 60 || n.hr.len() < 6 || n.rmssd.len() < 6 {
        return None;
    }
    let hrs: Vec<f64> = n.hr.iter().map(|p| p.1).collect();
    let lrs: Vec<f64> = n.rmssd.iter().map(|p| p.1.max(1.0).ln()).collect();
    let (h5, h50, h95) = (pctl(&hrs, 0.05), pctl(&hrs, 0.5), pctl(&hrs, 0.95));
    let (r5, r50, r95) = (pctl(&lrs, 0.05), pctl(&lrs, 0.5), pctl(&lrs, 0.95));
    let hscale = (h95 - h5).max(3.0);
    let rscale = (r95 - r5).max(0.2);
    let ln_rmssd: Vec<(f64, f64)> = n.rmssd.iter().map(|p| (p.0, p.1.max(1.0).ln())).collect();
    let mut hr_raw = Vec::with_capacity(epochs);
    let mut hr_n = Vec::with_capacity(epochs);
    let mut rm_n = Vec::with_capacity(epochs);
    for k in 0..epochs {
        let t = n.start + k as f64 * 30.0 + 15.0;
        let h = interp_series(&n.hr, t).unwrap_or(h50);
        let r = interp_series(&ln_rmssd, t).unwrap_or(r50);
        hr_raw.push(h);
        hr_n.push((h - h50) / hscale);
        rm_n.push((r - r50) / rscale);
    }
    let mv: Vec<f64> = (0..epochs).map(|k| *n.movement.get(k).unwrap_or(&1) as f64).collect();
    let moving: Vec<f64> = mv.iter().map(|m| if *m >= 2.0 { 1.0 } else { 0.0 }).collect();
    let (ph, pr, pm) = (Prefix::new(&hr_n), Prefix::new(&rm_n), Prefix::new(&moving));
    // minutes since / until the nearest movement (capped at 60)
    let mut since = vec![60.0; epochs];
    let mut until = vec![60.0; epochs];
    let mut last: Option<usize> = None;
    for k in 0..epochs {
        if moving[k] > 0.0 {
            last = Some(k);
        }
        if let Some(l) = last {
            since[k] = ((k - l) as f64 / 2.0).min(60.0);
        }
    }
    let mut next: Option<usize> = None;
    for k in (0..epochs).rev() {
        if moving[k] > 0.0 {
            next = Some(k);
        }
        if let Some(x) = next {
            until[k] = ((x - k) as f64 / 2.0).min(60.0);
        }
    }
    let len_h = epochs as f64 / 120.0;
    let mut out = Vec::with_capacity(epochs);
    for k in 0..epochs {
        let h_since = k as f64 / 120.0;
        let clock = (n.clock_start_h + h_since).rem_euclid(24.0);
        let ang = clock / 24.0 * std::f64::consts::TAU;
        let row = [
            hr_n[k],
            ph.mean(k, 20, 20),
            ph.mean(k, 60, 60),
            ph.mean(k, 0, 20) - ph.mean(k, 20, 0),
            ph.sd(k, 30),
            hr_raw[k] - h5,
            rm_n[k],
            pr.mean(k, 30, 30),
            pr.mean(k, 60, 60),
            pr.sd(k, 60),
            pr.mean(k, 0, 20) - pr.mean(k, 20, 0),
            mv[k],
            pm.sum(k, 2, 2),
            pm.sum(k, 10, 10),
            pm.sum(k, 30, 30),
            since[k],
            until[k],
            k as f64 / epochs as f64,
            h_since,
            len_h - h_since,
            ang.cos(),
            ang.sin(),
            (-h_since / 4.0).exp(),
            len_h,
        ];
        let mut r = [0f32; NF];
        for (a, b) in r.iter_mut().zip(row) {
            *a = b as f32;
        }
        out.push(r);
    }
    Some(out)
}

// ── gradient-boosted trees (softmax, histogram splits) ───────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tree {
    /// per node: feature (u16::MAX = leaf), bin threshold (≤ goes left), children, value
    pub f: Vec<u16>,
    pub t: Vec<u8>,
    pub l: Vec<u32>,
    pub r: Vec<u32>,
    pub v: Vec<f32>,
}

impl Tree {
    fn predict(&self, xb: &[u8]) -> f32 {
        let mut i = 0usize;
        loop {
            let f = self.f[i];
            if f == u16::MAX {
                return self.v[i];
            }
            i = if xb[f as usize] <= self.t[i] { self.l[i] as usize } else { self.r[i] as usize };
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gbdt {
    /// per feature: sorted bin edges (value > edge[j] → bin ≥ j+1)
    pub edges: Vec<Vec<f32>>,
    pub base: Vec<f32>,
    /// round-major: trees[r*K + c]
    pub trees: Vec<Tree>,
}

pub struct Params {
    pub rounds: usize,
    pub depth: usize,
    pub lr: f32,
    pub lambda: f64,
    pub min_hess: f64,
    pub rows_per_tree: usize,
    pub bins: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params { rounds: 80, depth: 5, lr: 0.15, lambda: 1.0, min_hess: 4.0, rows_per_tree: 16_000, bins: 24 }
    }
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn bin_of(edges: &[f32], x: f32) -> u8 {
    if !x.is_finite() {
        return 0;
    }
    edges.partition_point(|e| x > *e) as u8
}

impl Gbdt {
    fn bin_row(&self, x: &[f32; NF]) -> [u8; NF] {
        let mut b = [0u8; NF];
        for f in 0..NF {
            b[f] = bin_of(&self.edges[f], x[f]);
        }
        b
    }

    pub fn predict_proba(&self, x: &[[f32; NF]]) -> Vec<[f32; K]> {
        x.iter()
            .map(|row| {
                let b = self.bin_row(row);
                let mut s = [0f32; K];
                s.copy_from_slice(&self.base);
                for (i, t) in self.trees.iter().enumerate() {
                    s[i % K] += t.predict(&b);
                }
                softmax(s)
            })
            .collect()
    }

    pub fn train(x: &[[f32; NF]], y: &[u8], p: &Params, seed: u64) -> Gbdt {
        let n = x.len();
        let mut rng = Lcg(seed | 1);
        // quantile bin edges from a sample
        let sample: Vec<usize> = (0..n.min(20_000)).map(|_| (rng.next() as usize) % n).collect();
        let edges: Vec<Vec<f32>> = (0..NF)
            .map(|f| {
                let mut v: Vec<f32> = sample.iter().map(|&i| x[i][f]).filter(|v| v.is_finite()).collect();
                v.sort_by(|a, b| a.total_cmp(b));
                let mut e: Vec<f32> = (1..p.bins).map(|j| v[(v.len() - 1) * j / p.bins]).collect();
                e.dedup();
                e
            })
            .collect();
        let xb: Vec<u8> = x.iter().flat_map(|r| (0..NF).map(|f| bin_of(&edges[f], r[f])).collect::<Vec<_>>()).collect();
        let mut prior = [1.0f32; K];
        for &c in y {
            prior[c as usize] += 1.0;
        }
        let tot: f32 = prior.iter().sum();
        let base: Vec<f32> = prior.iter().map(|c| (c / tot).ln()).collect();
        let mut score: Vec<[f32; K]> = vec![[base[0], base[1], base[2], base[3]]; n];
        let mut trees = Vec::with_capacity(p.rounds * K);
        let m = p.rows_per_tree.min(n);
        for _ in 0..p.rounds {
            let rows: Vec<u32> = if m == n { (0..n as u32).collect() } else { (0..m).map(|_| (rng.next() as usize % n) as u32).collect() };
            let probs: Vec<[f32; K]> = rows.iter().map(|&i| softmax(score[i as usize])).collect();
            let mut round = Vec::with_capacity(K);
            for c in 0..K {
                let g: Vec<f32> = rows.iter().zip(&probs).map(|(&i, pr)| pr[c] - if y[i as usize] as usize == c { 1.0 } else { 0.0 }).collect();
                let h: Vec<f32> = probs.iter().map(|pr| (pr[c] * (1.0 - pr[c])).max(1e-6)).collect();
                let idx: Vec<u32> = (0..rows.len() as u32).collect();
                let mut tree = Tree { f: vec![], t: vec![], l: vec![], r: vec![], v: vec![] };
                grow(&mut tree, &xb, &rows, idx, &g, &h, 0, p);
                round.push(tree);
            }
            for i in 0..n {
                let b = &xb[i * NF..(i + 1) * NF];
                for (c, t) in round.iter().enumerate() {
                    score[i][c] += t.predict(b);
                }
            }
            trees.extend(round);
        }
        Gbdt { edges, base, trees }
    }
}

/// Grow one node (depth-first); returns its index. `idx` indexes into `rows`/`g`/`h`.
#[allow(clippy::too_many_arguments)]
fn grow(tree: &mut Tree, xb: &[u8], rows: &[u32], idx: Vec<u32>, g: &[f32], h: &[f32], depth: usize, p: &Params) -> u32 {
    let (gs, hs) = idx.iter().fold((0f64, 0f64), |(a, b), &j| (a + g[j as usize] as f64, b + h[j as usize] as f64));
    let me = tree.f.len() as u32;
    let leaf_value = (-gs / (hs + p.lambda)) as f32 * p.lr;
    tree.f.push(u16::MAX);
    tree.t.push(0);
    tree.l.push(0);
    tree.r.push(0);
    tree.v.push(leaf_value);
    if depth >= p.depth || hs < 2.0 * p.min_hess {
        return me;
    }
    // histograms
    let nb = p.bins;
    let mut hist = vec![(0f64, 0f64); NF * nb];
    for &j in &idx {
        let row = rows[j as usize] as usize;
        let b = &xb[row * NF..(row + 1) * NF];
        let (gj, hj) = (g[j as usize] as f64, h[j as usize] as f64);
        for f in 0..NF {
            let e = &mut hist[f * nb + b[f] as usize];
            e.0 += gj;
            e.1 += hj;
        }
    }
    let parent = gs * gs / (hs + p.lambda);
    let mut best: Option<(f64, usize, u8)> = None;
    for f in 0..NF {
        let (mut gl, mut hl) = (0f64, 0f64);
        for bin in 0..nb - 1 {
            let e = hist[f * nb + bin];
            gl += e.0;
            hl += e.1;
            let (gr, hr) = (gs - gl, hs - hl);
            if hl < p.min_hess || hr < p.min_hess {
                continue;
            }
            let gain = gl * gl / (hl + p.lambda) + gr * gr / (hr + p.lambda) - parent;
            if gain > 1e-6 && best.is_none_or(|b| gain > b.0) {
                best = Some((gain, f, bin as u8));
            }
        }
    }
    let Some((_, f, thr)) = best else { return me };
    let (left, right): (Vec<u32>, Vec<u32>) = idx.into_iter().partition(|&j| xb[rows[j as usize] as usize * NF + f] <= thr);
    if left.is_empty() || right.is_empty() {
        return me;
    }
    let li = grow(tree, xb, rows, left, g, h, depth + 1, p);
    let ri = grow(tree, xb, rows, right, g, h, depth + 1, p);
    let m = me as usize;
    tree.f[m] = f as u16;
    tree.t[m] = thr;
    tree.l[m] = li;
    tree.r[m] = ri;
    me
}

fn softmax(s: [f32; K]) -> [f32; K] {
    let m = s.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let e: Vec<f32> = s.iter().map(|v| (v - m).exp()).collect();
    let z: f32 = e.iter().sum();
    [e[0] / z, e[1] / z, e[2] / z, e[3] / z]
}

// ── HMM smoothing ────────────────────────────────────────────────────────────

/// Viterbi over 30-second epochs: emissions are the classifier's posteriors divided
/// by the class priors, transitions are your own from Oura's hypnograms.
pub fn viterbi(probs: &[[f32; K]], prior: &[f64; K], trans: &[[f64; K]; K], first: &[f64; K]) -> Vec<u8> {
    let n = probs.len();
    if n == 0 {
        return vec![];
    }
    let lt: Vec<Vec<f64>> = trans.iter().map(|r| r.iter().map(|p| p.max(1e-9).ln()).collect()).collect();
    let em = |k: usize, c: usize| ((probs[k][c] as f64).max(1e-9) / prior[c].max(1e-9)).ln();
    let mut d: Vec<f64> = (0..K).map(|c| first[c].max(1e-9).ln() + em(0, c)).collect();
    let mut back = vec![[0u8; K]; n];
    for k in 1..n {
        let mut nd = vec![f64::NEG_INFINITY; K];
        for c in 0..K {
            for (p, dp) in d.iter().enumerate() {
                let v = dp + lt[p][c];
                if v > nd[c] {
                    nd[c] = v;
                    back[k][c] = p as u8;
                }
            }
            nd[c] += em(k, c);
        }
        d = nd;
    }
    let mut c = (0..K).max_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap_or(1);
    let mut out = vec![0u8; n];
    for k in (0..n).rev() {
        out[k] = c as u8 + 1;
        c = back[k][c] as usize;
    }
    out
}

// ── the personal model ───────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StagingMetrics {
    pub nights_train: usize,
    pub nights_test: usize,
    /// share of 30-second epochs where the model agrees with Oura (held-out nights)
    pub accuracy: f64,
    pub kappa: f64,
    /// a time-of-night-only baseline on the same nights, for context
    pub baseline_accuracy: f64,
    /// per-night mean absolute error, minutes
    pub deep_mae: f64,
    pub rem_mae: f64,
    pub light_mae: f64,
    pub awake_mae: f64,
    /// rows: Oura's stage, cols: model's (deep, light, REM, awake), epochs
    pub confusion: [[u32; K]; K],
    pub hmm: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StagingModel {
    pub version: u32,
    pub gbdt: Gbdt,
    pub prior: [f64; K],
    pub trans: [[f64; K]; K],
    pub first: [f64; K],
    pub hmm: bool,
    /// your Oura movement-class shares (1–4) during sleep, to map the ring's motion
    pub movement_share: [f64; 4],
    pub metrics: StagingMetrics,
}

impl StagingModel {
    /// 30-second stage codes (1 deep, 2 light, 3 REM, 4 awake) for a night.
    pub fn stage(&self, n: &NightSignals) -> Option<Vec<u8>> {
        let x = features(n)?;
        let p = self.gbdt.predict_proba(&x);
        Some(if self.hmm {
            viterbi(&p, &self.prior, &self.trans, &self.first)
        } else {
            p.iter().map(|r| argmax(r) as u8 + 1).collect()
        })
    }

    /// Good enough to replace the ring's own staging?
    pub fn good(&self) -> bool {
        self.metrics.nights_test >= 5 && self.metrics.accuracy >= 0.6 && self.metrics.kappa >= 0.4
    }
}

fn argmax(r: &[f32; K]) -> usize {
    (0..K).max_by(|&a, &b| r[a].total_cmp(&r[b])).unwrap_or(1)
}

fn stage_minutes(codes: &[u8]) -> [f64; K] {
    let mut m = [0.0; K];
    for &c in codes {
        if (1..=4).contains(&c) {
            m[c as usize - 1] += 0.5;
        }
    }
    m
}

fn transitions(labels: &[&[u8]]) -> ([f64; K], [[f64; K]; K], [f64; K]) {
    let mut prior = [1.0; K];
    let mut tr = [[1.0; K]; K];
    let mut first = [1.0; K];
    for l in labels {
        if let Some(&f) = l.first() {
            first[f as usize - 1] += 1.0;
        }
        for &c in l.iter() {
            prior[c as usize - 1] += 1.0;
        }
        for w in l.windows(2) {
            tr[w[0] as usize - 1][w[1] as usize - 1] += 1.0;
        }
    }
    let tp: f64 = prior.iter().sum();
    let tf: f64 = first.iter().sum();
    for r in tr.iter_mut() {
        let s: f64 = r.iter().sum();
        for v in r.iter_mut() {
            *v /= s;
        }
    }
    (prior.map(|v| v / tp), tr, first.map(|v| v / tf))
}

/// Train on `(signals, Oura's 30-second labels)` nights, oldest first. Holds the
/// newest 20 % of nights out for the metrics, then refits on everything.
pub fn train(nights: &[(NightSignals, Vec<u8>)]) -> Option<StagingModel> {
    let usable: Vec<(Vec<[f32; NF]>, Vec<u8>)> = nights
        .iter()
        .filter_map(|(s, l)| {
            let x = features(s)?;
            let n = x.len().min(l.len());
            let labels: Vec<u8> = l[..n].to_vec();
            (n >= 60 && labels.iter().all(|c| (1..=4).contains(c))).then(|| (x[..n].to_vec(), labels))
        })
        .collect();
    if usable.len() < 20 {
        return None;
    }
    // keep training bounded: the most recent year
    let usable: Vec<_> = usable.into_iter().rev().take(365).collect::<Vec<_>>().into_iter().rev().collect();
    let split = usable.len() * 4 / 5;
    let (train_set, test_set) = usable.split_at(split);
    let flatten = |set: &[(Vec<[f32; NF]>, Vec<u8>)], stride: usize| -> (Vec<[f32; NF]>, Vec<u8>) {
        let mut x = Vec::new();
        let mut y = Vec::new();
        for (xs, ls) in set {
            for k in (0..xs.len()).step_by(stride) {
                x.push(xs[k]);
                y.push(ls[k] - 1);
            }
        }
        (x, y)
    };
    let params = Params::default();
    let (x, y) = flatten(train_set, 2);
    let model = Gbdt::train(&x, &y, &params, 0xC0FFEE);
    let train_labels: Vec<&[u8]> = train_set.iter().map(|(_, l)| l.as_slice()).collect();
    let (prior, trans, first) = transitions(&train_labels);

    // held-out evaluation
    let mut conf_raw = [[0u32; K]; K];
    let mut conf_hmm = [[0u32; K]; K];
    let (mut base_ok, mut total) = (0usize, 0usize);
    let mut errs_raw = vec![[0.0; K]; 0];
    let mut errs_hmm = vec![[0.0; K]; 0];
    // time-of-night baseline: the most common stage at each tenth of the night
    let mut by_decile = [[0usize; K]; 10];
    for (_, l) in train_set {
        for (k, &c) in l.iter().enumerate() {
            by_decile[(k * 10 / l.len()).min(9)][c as usize - 1] += 1;
        }
    }
    for (xs, ls) in test_set {
        let p = model.predict_proba(xs);
        let raw: Vec<u8> = p.iter().map(|r| argmax(r) as u8 + 1).collect();
        let hmm = viterbi(&p, &prior, &trans, &first);
        for k in 0..ls.len() {
            conf_raw[ls[k] as usize - 1][raw[k] as usize - 1] += 1;
            conf_hmm[ls[k] as usize - 1][hmm[k] as usize - 1] += 1;
            let d = &by_decile[(k * 10 / ls.len()).min(9)];
            let guess = (0..K).max_by_key(|&c| d[c]).unwrap_or(1);
            base_ok += (guess + 1 == ls[k] as usize) as usize;
            total += 1;
        }
        let truth = stage_minutes(ls);
        let (mr, mh) = (stage_minutes(&raw), stage_minutes(&hmm));
        errs_raw.push([0, 1, 2, 3].map(|c| (mr[c] - truth[c]).abs()));
        errs_hmm.push([0, 1, 2, 3].map(|c| (mh[c] - truth[c]).abs()));
    }
    let acc = |c: &[[u32; K]; K]| {
        let ok: u32 = (0..K).map(|i| c[i][i]).sum();
        let all: u32 = c.iter().flatten().sum();
        ok as f64 / all.max(1) as f64
    };
    let kappa = |c: &[[u32; K]; K]| {
        let all: f64 = c.iter().flatten().map(|v| *v as f64).sum();
        let po = acc(c);
        let pe: f64 = (0..K)
            .map(|i| {
                let row: f64 = c[i].iter().map(|v| *v as f64).sum();
                let col: f64 = (0..K).map(|j| c[j][i] as f64).sum();
                row * col / (all * all).max(1.0)
            })
            .sum();
        (po - pe) / (1.0 - pe).max(1e-9)
    };
    let use_hmm = acc(&conf_hmm) >= acc(&conf_raw);
    let (conf, errs) = if use_hmm { (conf_hmm, &errs_hmm) } else { (conf_raw, &errs_raw) };
    let mae = |c: usize| errs.iter().map(|e| e[c]).sum::<f64>() / errs.len().max(1) as f64;
    let metrics = StagingMetrics {
        nights_train: train_set.len(),
        nights_test: test_set.len(),
        accuracy: acc(&conf),
        kappa: kappa(&conf),
        baseline_accuracy: base_ok as f64 / total.max(1) as f64,
        deep_mae: mae(0),
        light_mae: mae(1),
        rem_mae: mae(2),
        awake_mae: mae(3),
        confusion: conf,
        hmm: use_hmm,
    };

    // ship the model that was measured (trained on the older 80 %), so the
    // reported agreement is exactly the shipped model's
    let gbdt = model;
    let mut mv = [1.0; 4];
    for (s, _) in nights {
        for &m in &s.movement {
            if (1..=4).contains(&m) {
                mv[m as usize - 1] += 1.0;
            }
        }
    }
    let t: f64 = mv.iter().sum();
    Some(StagingModel { version: 1, gbdt, prior, trans, first, hmm: use_hmm, movement_share: mv.map(|v| v / t), metrics })
}

/// Map raw per-epoch motion amounts (any non-negative scale) to Oura's 1–4
/// movement classes so the class shares match `share` (your Oura history).
pub fn motion_classes(values: &[f64], all_values: &[f64], share: &[f64; 4]) -> Vec<u8> {
    let mut s: Vec<f64> = all_values.to_vec();
    if s.is_empty() {
        return values.iter().map(|_| 1).collect();
    }
    s.sort_by(|a, b| a.total_cmp(b));
    let cut = |q: f64| s[((s.len() - 1) as f64 * q.clamp(0.0, 1.0)).round() as usize];
    let c1 = cut(share[0]);
    let c2 = cut(share[0] + share[1]);
    let c3 = cut(share[0] + share[1] + share[2]);
    values
        .iter()
        .map(|&v| if v <= c1 { 1 } else if v <= c2 { 2 } else if v <= c3 { 3 } else { 4 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gbdt_learns_a_separable_problem() {
        let mut x = Vec::new();
        let mut y = Vec::new();
        let mut rng = Lcg(42);
        for _ in 0..4000 {
            let mut r = [0f32; NF];
            for v in r.iter_mut() {
                *v = (rng.next() % 1000) as f32 / 1000.0;
            }
            let c = if r[0] < 0.25 { 0 } else if r[0] < 0.5 { 1 } else if r[3] > 0.5 { 2 } else { 3 };
            x.push(r);
            y.push(c as u8);
        }
        let m = Gbdt::train(&x, &y, &Params { rounds: 30, ..Params::default() }, 1);
        let p = m.predict_proba(&x);
        let ok = p.iter().zip(&y).filter(|(p, y)| argmax(p) == **y as usize).count();
        assert!(ok as f64 / y.len() as f64 > 0.95, "{ok}");
    }

    #[test]
    fn viterbi_smooths_isolated_flips() {
        let mut probs = vec![[0.1, 0.7, 0.1, 0.1]; 40];
        probs[20] = [0.1, 0.3, 0.5, 0.1]; // one noisy REM epoch inside light sleep
        let trans = [[0.97, 0.01, 0.01, 0.01], [0.01, 0.97, 0.01, 0.01], [0.01, 0.01, 0.97, 0.01], [0.01, 0.01, 0.01, 0.97]];
        let s = viterbi(&probs, &[0.25; 4], &trans, &[0.25; 4]);
        assert!(s.iter().all(|&c| c == 2), "{s:?}");
    }

    #[test]
    fn motion_classes_follow_the_target_shares() {
        let vals: Vec<f64> = (0..1000).map(|i| if i < 700 { 0.0 } else { (i - 700) as f64 }).collect();
        let c = motion_classes(&vals, &vals, &[0.7, 0.15, 0.1, 0.05]);
        let ones = c.iter().filter(|&&x| x == 1).count();
        assert!((650..=760).contains(&ones), "{ones}");
        assert!(c.iter().filter(|&&x| x == 4).count() > 20);
    }
}
