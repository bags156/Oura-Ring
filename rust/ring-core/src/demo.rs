//! Demo data: a synthetic but realistic ring history written through the REAL
//! decoders into a normal ring database.
//!
//! Every event is built as raw ring bytes (`tag | body`) and decoded by
//! `oura_protocol::events::decode_event_body`, exactly like a synced event, so the
//! demo exercises the same summary / score path as a real ring. It powers the
//! app's "Explore with demo data" mode (look around before pairing) and the tests.

use oura_protocol::events::{decode_event_body, event_name, RingEvent};
use oura_store::storage::Store;

/// Tiny deterministic PRNG (xorshift64*), so a demo database is reproducible.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, 1).
    fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Roughly normal (sum of uniforms), mean 0, sd ≈ 1.
    fn n(&mut self) -> f64 {
        (0..6).map(|_| self.f()).sum::<f64>() - 3.0
    }
}

pub const DEMO_SERIAL: &str = "DEMO-RING-5";

fn ev(tag: u8, ds: i64, body: Vec<u8>) -> RingEvent {
    let decoded = decode_event_body(tag, &body);
    RingEvent {
        tag,
        name: event_name(tag),
        timestamp: ds.max(0) as u32,
        body,
        decoded,
    }
}

/// `ibi_and_amplitude_event` (0x60): 14 bytes, 6 beats. IBIs are encoded as
/// multiples of 8 ms so only the high byte carries them (the decoder's low bits
/// come from bytes 6..13, which we leave at 0 apart from the amplitude bits).
fn ibi_packet(ibis: [u16; 6]) -> Vec<u8> {
    let mut b = vec![0u8; 14];
    for (k, ibi) in ibis.iter().enumerate() {
        b[k] = ((*ibi / 8) & 0xff) as u8;
        b[6 + k] = 0x40; // amplitude bits 1..7; bit0 (the IBI low bit) stays 0
    }
    b[13] = 0x07; // shift nibble 7 → amplitude unshifted
    b
}

/// `green_ibi_quality_event` (0x80): 2 bytes per beat, quality 1 = good.
fn green_ibi_packet(ibis: &[u16]) -> Vec<u8> {
    let mut b = Vec::with_capacity(ibis.len() * 2);
    for ibi in ibis {
        b.push(((ibi >> 3) & 0xff) as u8);
        b.push(((ibi & 0x07) as u8) | (1 << 3));
    }
    b
}

fn temps_body(temps_c: &[f64]) -> Vec<u8> {
    let mut b = Vec::new();
    for t in temps_c {
        b.extend_from_slice(&((t * 100.0).round() as i16).to_le_bytes());
    }
    b
}

fn met_byte(met: f64) -> u8 {
    if met < 12.8 {
        (met / 0.1).round().clamp(0.0, 127.0) as u8
    } else {
        (128.0 + (met - 12.8) / 0.2).round().clamp(128.0, 255.0) as u8
    }
}

/// Inverse of the summary's SpO2 calibration is not needed: R ≈ 0.45–0.6 lands in
/// the normal 95–99 % band of Oura's curve.
fn spo2_r_body(rs: &[f64]) -> Vec<u8> {
    let mut b = vec![0u8];
    for r in rs {
        let v = (r * 16384.0).round().clamp(0.0, 65535.0) as u16;
        b.extend_from_slice(&v.to_be_bytes());
        b.push(120);
    }
    b
}

fn sleep_period_info_body(avg_hr: f64, motion: u8, asleep: bool, breath: f64) -> Vec<u8> {
    vec![
        (avg_hr * 2.0).round().clamp(0.0, 255.0) as u8,
        0,
        16,
        16,
        (breath * 8.0).round().clamp(0.0, 255.0) as u8,
        8,
        motion.min(119),
        if asleep { 1 } else { 0 },
        0x00,
        0x40,
    ]
}

/// 30-second sleep stage codes for one night: 1=deep 2=light 3=rem 4=awake,
/// in ~90-minute cycles with more deep early and more REM late.
fn night_stages(rng: &mut Rng, epochs: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(epochs);
    // latency: 8–20 minutes awake
    let latency = (16.0 + 8.0 * rng.f()) as usize * 2 / 2;
    for _ in 0..latency.min(epochs) {
        out.push(4);
    }
    let cycle = 180; // 90 min
    while out.len() < epochs {
        let i = out.len() - latency.min(out.len());
        let pos = i % cycle;
        let cycle_no = i / cycle;
        let deep_len = 50usize.saturating_sub(cycle_no * 12);
        let rem_len = 14 + cycle_no * 10;
        let code = if pos < 20 {
            2
        } else if pos < 20 + deep_len {
            1
        } else if pos < cycle - rem_len {
            2
        } else {
            3
        };
        // brief awakenings
        let code = if rng.f() < 0.012 { 4 } else { code };
        out.push(code);
    }
    // wake up at the end
    let tail = 6.min(out.len());
    let n = out.len();
    for c in out.iter_mut().skip(n - tail) {
        *c = 4;
    }
    out
}

fn phase_pages(codes: &[u8]) -> Vec<Vec<u8>> {
    // 52 epochs per page. The ring anchors the run to END at the pages' emission
    // and runs back 30 s an epoch, so drop the front remainder: the run must sit
    // inside the bedtime window or the summary derives a second, overlapping bed.
    let pages = codes.len() / 52;
    let tail = &codes[codes.len() - pages * 52..];
    tail.chunks(52)
        .enumerate()
        .map(|(page, chunk)| {
            let mut body = vec![page as u8];
            for quad in chunk.chunks(4) {
                let mut byte = 0u8;
                for (k, c) in quad.iter().enumerate() {
                    // 0=deep 1=light 2=rem 3=awake on the wire
                    byte |= ((c - 1) & 0x03) << (6 - 2 * k);
                }
                body.push(byte);
            }
            body
        })
        .collect()
}

/// Write `days` days of synthetic history ending at `now_unix` into `db_path`
/// (created if missing). `tz_hours` positions nights at a local ~23:00–07:00.
/// Returns the number of events inserted.
pub fn write_demo_database(db_path: &str, days: u32, now_unix: i64, tz_hours: f64) -> anyhow::Result<u32> {
    let store = Store::open(db_path)?;
    store.upsert_device(DEMO_SERIAL, Some("ring5-demo"), None)?;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ days as u64);
    let days = days.clamp(1, 120) as i64;
    let boot_unix = now_unix - (days + 1) * 86_400;
    let ds_of = |unix: i64| (unix - boot_unix) * 10;
    let tz_s = (tz_hours * 3600.0) as i64;
    let local_midnight = |unix: i64| ((unix + tz_s).div_euclid(86_400)) * 86_400 - tz_s;
    let mut events: Vec<RingEvent> = Vec::new();

    // anchors: one time_sync per day at the phone sync (noon) plus one now
    for d in 0..=days {
        let at = local_midnight(boot_unix) + (d + 1) * 86_400 + 12 * 3600;
        if at < now_unix {
            events.push(ev(0x42, ds_of(at), (at as u32).to_le_bytes().to_vec()));
        }
    }
    events.push(ev(0x42, ds_of(now_unix - 60), ((now_unix - 60) as u32).to_le_bytes().to_vec()));

    let base_temp = 34.6;
    let base_rmssd = 48.0;
    let base_rhr = 54.0;
    for d in 0..=days {
        let day0 = local_midnight(boot_unix) + (d + 1) * 86_400; // local midnight
        // a rough patch around two-thirds through: short sleep, higher RHR, temp up
        let rough = d == days * 2 / 3 || d == days * 2 / 3 + 1;
        let late = rng.n() * 0.4;
        let bed = day0 - 3600 + (late * 3600.0) as i64 + if rough { 3600 } else { 0 };
        let dur_h = if rough { 5.6 } else { 7.4 + rng.n() * 0.4 };
        let wake = bed + (dur_h * 3600.0) as i64;
        if wake > now_unix - 1800 {
            break;
        }
        let rhr = base_rhr + if rough { 5.0 } else { 0.0 } + rng.n() * 1.2;
        let rmssd = base_rmssd - if rough { 14.0 } else { 0.0 } + rng.n() * 4.0;
        let temp_dev = if rough { 0.45 } else { rng.n() * 0.12 };

        // ---- night streams, every 5 minutes ----
        let mut t = bed;
        let mut hrv_buf: Vec<(u8, u8)> = Vec::new();
        while t < wake {
            let frac = (t - bed) as f64 / (wake - bed) as f64;
            // HR dips through the first half of the night then rises toward wake
            let hr = rhr + 6.0 * (frac - 0.45).powi(2) * 4.0 + rng.n() * 1.5;
            let rm = (rmssd + 10.0 * (0.5 - (frac - 0.4).abs()) + rng.n() * 6.0).max(8.0);
            hrv_buf.push((hr.round() as u8, rm.round() as u8));
            if hrv_buf.len() == 6 {
                let mut body = Vec::new();
                for (h, r) in hrv_buf.drain(..) {
                    body.push(h);
                    body.push(r);
                }
                events.push(ev(0x5d, ds_of(t), body));
            }
            let ibi = (60_000.0 / hr) as u16;
            let ibis = [ibi, ibi + 8, ibi.saturating_sub(8), ibi + 16, ibi, ibi.saturating_sub(16)];
            events.push(ev(0x60, ds_of(t), ibi_packet(ibis)));
            events.push(ev(0x80, ds_of(t) + 5, green_ibi_packet(&ibis)));
            let temp = base_temp + temp_dev + 0.3 * (frac * std::f64::consts::PI).sin() + rng.n() * 0.05;
            events.push(ev(0x75, ds_of(t), temps_body(&[temp])));
            let r = 0.5 + rng.n() * 0.02;
            events.push(ev(0x8b, ds_of(t), spo2_r_body(&[r, r + 0.005, r - 0.004])));
            let motion = if rng.f() < 0.08 { (rng.f() * 20.0) as u8 } else { (rng.f() * 2.0) as u8 };
            events.push(ev(0x47, ds_of(t), vec![(0b010 << 5) | motion.min(31), 2, 1, 0x7f]));
            let breath = 14.0 + rng.n() * 0.6;
            events.push(ev(0x6a, ds_of(t) + 3, sleep_period_info_body(hr, motion, frac > 0.03, breath)));
            t += 300;
        }

        // ---- ring hypnogram + bedtime window, emitted at wake ----
        let epochs = ((wake - bed) / 30) as usize;
        let codes = night_stages(&mut rng, epochs);
        for page in phase_pages(&codes) {
            events.push(ev(0x5a, ds_of(wake), page));
        }
        // the ring's bedtime window starts where its staged run starts
        let staged_start_ds = ds_of(wake) - (epochs / 52 * 52) as i64 * 300;
        let mut bt = (staged_start_ds as u32).to_le_bytes().to_vec();
        bt.extend_from_slice(&(ds_of(wake) as u32).to_le_bytes());
        events.push(ev(0x76, ds_of(wake) + 20, bt));

        // ---- the day: MET once a minute in 15-minute packets, daytime HR ----
        let day_end = (day0 + 23 * 3600).min(now_unix);
        let mut t = wake + 600;
        let workout_start = day0 + 17 * 3600 + (rng.f() * 3600.0) as i64;
        let has_workout = rng.f() < 0.6 && !rough;
        while t + 900 <= day_end {
            let mut body = vec![2u8];
            for m in 0..15 {
                let at = t + m * 60;
                let hour = ((at - day0) / 3600) as i32;
                let in_workout = has_workout && at >= workout_start && at < workout_start + 40 * 60;
                let met = if in_workout {
                    7.5 + rng.n() * 0.8
                } else if (8..9).contains(&hour) || (12..13).contains(&hour) || (18..19).contains(&hour) {
                    if rng.f() < 0.30 { 3.0 + rng.f() * 1.2 } else { 1.3 + rng.f() * 0.5 }
                } else if rng.f() < 0.035 {
                    2.6 + rng.f() * 1.0
                } else {
                    1.1 + rng.f() * 0.5
                };
                body.push(met_byte(met.max(0.9)));
            }
            events.push(ev(0x50, ds_of(t + 14 * 60), body));
            // daytime HR every 15 minutes
            let in_workout = has_workout && t >= workout_start && t < workout_start + 40 * 60;
            let hr = if in_workout { 138.0 + rng.n() * 8.0 } else { rhr + 18.0 + rng.n() * 6.0 };
            let ibi = (60_000.0 / hr) as u16;
            events.push(ev(0x80, ds_of(t + 7 * 60), green_ibi_packet(&[ibi, ibi + 8, ibi.saturating_sub(8), ibi])));
            events.push(ev(0x46, ds_of(t), temps_body(&[31.5 + rng.n() * 0.4])));
            t += 900;
        }
    }

    events.sort_by_key(|e| e.timestamp);
    let cursor = events.last().map(|e| e.timestamp + 1).unwrap_or(0);
    let inserted = store.commit_batch(DEMO_SERIAL, &events, cursor)?;
    // a few days of battery readings
    drop(store);
    let conn = rusqlite::Connection::open(db_path)?;
    let mut pct = 96.0f64;
    let mut at = now_unix - days.min(14) * 86_400;
    while at < now_unix {
        conn.execute(
            "INSERT INTO readings (serial, kind, value, unit, captured_unix) VALUES (?1, 'battery_percent', ?2, '%', ?3)",
            rusqlite::params![DEMO_SERIAL, pct.round(), at],
        )?;
        pct -= 2.4;
        if pct < 18.0 {
            pct = 100.0;
        }
        at += 4 * 3600;
    }
    conn.execute(
        "UPDATE sync_state SET last_sync_unix = ?1 WHERE serial = ?2",
        rusqlite::params![now_unix - 300, DEMO_SERIAL],
    )
    .ok();
    Ok(inserted)
}
