//! Extra ring operations for the Android app, on the same [`RingSession`] the
//! upstream sync uses: ring status + battery, live heart rate, latest HR/SpO2,
//! and the on-ring measurement features.

use std::sync::Arc;
use std::time::Duration;

use oura_link::OuraClient;
use oura_protocol::protocol::{feature, feature_mode, capability};

use crate::upstream::{parse_key, FfiTransport, RingSession, SyncError};

/// Kotlin receives each live beat here.
#[uniffi::export(callback_interface)]
pub trait LiveHrListener: Send + Sync {
    fn on_sample(&self, bpm: u16, ibi_ms: u16);
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct RingStatus {
    pub serial: String,
    pub firmware: String,
    pub api_version: String,
    pub bootloader: String,
    pub bt_stack: String,
    pub mac: String,
    /// `None` without a key (battery is auth-gated).
    pub battery_percent: Option<u8>,
    pub charging_progress: Option<u8>,
    pub authenticated: bool,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct LatestVitals {
    pub heart_rate: Option<u16>,
    pub spo2_percent: Option<u8>,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct FeatureState {
    pub id: u8,
    pub key: String,
    pub name: String,
    /// 0 off, 1 automatic, 2 requested, 3 live; 255 = unknown / not supported.
    pub mode: u8,
    pub error: Option<String>,
}

/// The measurement features the app manages, in the order the official app enables
/// them (`docs/ring-features.md`). REAL_STEPS precedes EXERCISE_HR, which needs it.
pub const MANAGED_FEATURES: &[(u8, &str, &str)] = &[
    (feature::DAYTIME_HR, "daytime_hr", "Daytime heart rate"),
    (feature::SPO2, "spo2", "Blood oxygen (SpO2)"),
    (capability::REAL_STEPS, "real_steps", "Step detection"),
    (feature::EXERCISE_HR, "exercise_hr", "Workout heart rate"),
    (feature::RESTING_HR, "resting_hr", "Resting heart rate"),
    // CAP_CVA_PPG_SAMPLER: short raw pulse-waveform bursts overnight (`cva_raw_ppg_data`)
    (CVA_PPG, "cva_ppg", "Pulse shape (cardiovascular age)"),
];

/// Feature id of the overnight pulse-waveform sampler (open_oura: `cva_ppg` = 0x0d).
pub const CVA_PPG: u8 = 0x0d;

fn feature_meta(id: u8) -> (&'static str, &'static str) {
    MANAGED_FEATURES
        .iter()
        .find(|(f, _, _)| *f == id)
        .map(|(_, k, n)| (*k, *n))
        .unwrap_or(("unknown", "Unknown"))
}

impl RingSession {
    fn client(&self) -> OuraClient<FfiTransport> {
        OuraClient::new(FfiTransport { tx: self.tx.clone(), writer: self.writer.clone() })
    }

    async fn authed(&self, key_hex: &str) -> Result<OuraClient<FfiTransport>, SyncError> {
        let key = parse_key(key_hex).ok_or_else(|| SyncError::Failed("auth key must be 32 hex chars".into()))?;
        let client = self.client();
        client
            .authenticate(&key)
            .await
            .map_err(|e| SyncError::Failed(format!("authentication failed: {e}")))?;
        Ok(client)
    }

    fn check_stop(&self) -> Result<(), SyncError> {
        if let Some(reason) = self.stop.borrow().clone() {
            return Err(SyncError::Interrupted { reason });
        }
        Ok(())
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl RingSession {
    /// Identity, firmware and (with a key) battery. When `db_path` is given the
    /// battery reading is stored so the battery history chart fills in.
    pub async fn status(&self, key_hex: Option<String>, db_path: Option<String>) -> Result<RingStatus, SyncError> {
        self.check_stop()?;
        let client = self.client();
        let serial = client.serial().await.map_err(|e| SyncError::Failed(format!("reading serial: {e}")))?;
        let info = client.firmware().await.ok();
        let mut status = RingStatus {
            serial: serial.clone(),
            firmware: info.as_ref().map(|i| i.firmware_version.clone()).unwrap_or_default(),
            api_version: info.as_ref().map(|i| i.api_version.clone()).unwrap_or_default(),
            bootloader: info.as_ref().map(|i| i.bootloader_version.clone()).unwrap_or_default(),
            bt_stack: info.as_ref().map(|i| i.bt_stack_version.clone()).unwrap_or_default(),
            mac: info.as_ref().map(|i| i.mac.clone()).unwrap_or_default(),
            battery_percent: None,
            charging_progress: None,
            authenticated: false,
        };
        let Some(key) = key_hex.filter(|k| !k.trim().is_empty()) else {
            return Ok(status);
        };
        let client = self.authed(&key).await?;
        status.authenticated = true;
        if let Ok(b) = client.battery().await {
            status.battery_percent = Some(b.percent);
            status.charging_progress = Some(b.charging_progress);
            if let Some(db) = db_path {
                if let Ok(store) = oura_store::storage::Store::open(&db) {
                    let _ = store.upsert_device(&serial, None, info.as_ref());
                    let _ = store.insert_battery(&serial, &b);
                }
            }
        }
        Ok(status)
    }

    /// Stream live heart rate (the ring must be worn) until `max_seconds` pass,
    /// [`RingSession::stop_live`] is called, or the session is cancelled. Returns the
    /// number of beats delivered. The ring is put back in automatic mode afterwards.
    pub async fn live_heart_rate(
        &self,
        key_hex: String,
        max_seconds: u32,
        listener: Box<dyn LiveHrListener>,
    ) -> Result<u32, SyncError> {
        self.check_stop()?;
        let client = self.authed(&key_hex).await?;
        self.live_stop.send_replace(false);
        let mut live_stop = self.live_stop.subscribe();
        let mut stop = self.stop.subscribe();
        let listener: Arc<dyn LiveHrListener> = Arc::from(listener);
        let mut beats = 0u32;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(max_seconds.max(5) as u64);
        // Re-arm the live mode every minute: a chunked stream survives a ring that
        // quietly falls back to automatic, and each chunk ends with a clean restore.
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() || *live_stop.borrow() {
                break;
            }
            let chunk = remaining.min(Duration::from_secs(60));
            let l = listener.clone();
            let mut count = 0u32;
            let run = client.live_heart_rate(chunk, false, |s| {
                count += 1;
                l.on_sample(s.bpm, s.ibi_ms);
            });
            let interrupted = tokio::select! {
                biased;
                _ = stop.changed() => true,
                _ = live_stop.changed() => true,
                r = run => { r.map_err(|e| SyncError::Failed(e.to_string()))?; false }
            };
            beats += count;
            if interrupted {
                break;
            }
        }
        // the chunk may have been dropped mid-stream: restore automatic mode explicitly
        let _ = oura_link::transport::Transport::write(
            client.transport(),
            &oura_protocol::protocol::req_set_feature_mode(feature::DAYTIME_HR, feature_mode::AUTOMATIC),
        )
        .await;
        if let Some(reason) = self.stop.borrow().clone() {
            return Err(SyncError::Interrupted { reason });
        }
        Ok(beats)
    }

    /// End a running [`RingSession::live_heart_rate`] without closing the session.
    pub fn stop_live(&self) {
        self.live_stop.send_replace(true);
    }

    /// The ring's last automatic HR and SpO2 measurements.
    pub async fn latest_vitals(&self, key_hex: String) -> Result<LatestVitals, SyncError> {
        self.check_stop()?;
        let client = self.authed(&key_hex).await?;
        let hr = client.feature_latest(feature::DAYTIME_HR).await.ok().and_then(|v| v.bpm);
        let spo2 = client.feature_latest(feature::SPO2).await.ok();
        Ok(LatestVitals {
            heart_rate: hr.or(spo2.as_ref().and_then(|s| s.bpm)),
            spo2_percent: spo2.and_then(|s| s.spo2_percent),
        })
    }

    /// Current mode of every managed measurement feature.
    pub async fn feature_states(&self, key_hex: String) -> Result<Vec<FeatureState>, SyncError> {
        self.check_stop()?;
        let client = self.authed(&key_hex).await?;
        let mut out = Vec::new();
        for (id, key, name) in MANAGED_FEATURES {
            let r = client.feature_status(*id).await;
            out.push(FeatureState {
                id: *id,
                key: key.to_string(),
                name: name.to_string(),
                mode: r.as_ref().map(|s| s.mode).unwrap_or(255),
                error: r.err().map(|e| e.to_string()),
            });
        }
        Ok(out)
    }

    /// Turn one measurement feature on (automatic) or off. `db_path` (optional)
    /// records the new mode next to the database so the summary knows it is on.
    pub async fn set_feature(
        &self,
        key_hex: String,
        feature_id: u8,
        enabled: bool,
        db_path: Option<String>,
    ) -> Result<FeatureState, SyncError> {
        self.check_stop()?;
        let client = self.authed(&key_hex).await?;
        let mode = if enabled { feature_mode::AUTOMATIC } else { feature_mode::OFF };
        if enabled && feature_id == feature::EXERCISE_HR {
            // the app enables step detection first; workout HR depends on it
            let _ = client.set_feature_mode(capability::REAL_STEPS, feature_mode::AUTOMATIC).await;
        }
        let (key, name) = feature_meta(feature_id);
        let result = client.set_feature_mode(feature_id, mode).await;
        if result.is_ok() {
            if let Some(db) = db_path {
                oura_summary::write_feature_mode(std::path::Path::new(&db), key, mode as i64);
            }
        }
        Ok(FeatureState {
            id: feature_id,
            key: key.into(),
            name: name.into(),
            mode: if result.is_ok() { mode } else { 255 },
            error: result.err().map(|e| e.to_string()),
        })
    }

    /// After pairing: switch on everything the official app turns on for a Ring 5
    /// (daytime HR, SpO2, step detection, workout HR). Errors are per feature.
    pub async fn enable_recommended_features(
        &self,
        key_hex: String,
        db_path: Option<String>,
    ) -> Result<Vec<FeatureState>, SyncError> {
        let mut out = Vec::new();
        for (id, _, _) in MANAGED_FEATURES.iter().filter(|(id, _, _)| *id != feature::RESTING_HR) {
            out.push(self.set_feature(key_hex.clone(), *id, true, db_path.clone()).await?);
        }
        Ok(out)
    }
}
