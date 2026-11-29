# Oura Ring for Android

A replacement for the Oura app that talks to your **Oura Ring 5** (also Gen 3 and Ring 4) directly over Bluetooth. Everything stays on your phone: there's no Oura account, membership, cloud or analytics.

It builds on [open_oura](https://github.com/Th0rgal/open_oura) and [open_health](https://github.com/Th0rgal/open_health) (MIT). Those projects reverse-engineered the ring's Bluetooth protocol and confirmed pairing, auth and data sync on a real Ring 5. This app adds an Android Bluetooth layer, a Readiness / Sleep / Activity scoring engine, daytime stress, workouts, tags, Health Connect export and a full Compose UI.

**Status: first release, not yet tested against a physical ring.** CI builds it, the Rust core's tests pass, and demo mode runs the whole data path. But the Android Bluetooth code has never talked to a real ring. Expect the first pairing to need fixes, and use Ring → Diagnostics → Copy to report what happened. This is an independent project, not affiliated with Oura, and not a medical device.

## What it does (vs. the Oura app)

| | Oura app | This app |
|---|---|---|
| Sleep: stages, hypnogram, total/efficiency/latency, restfulness, timing | ✅ | ✅ ring's on-device staging, or a **personal staging model trained on your Oura hypnograms** |
| Sleep score (7 contributors) | ✅ | ✅ same contributors; curves and weights **calibrated to your own Oura history** (see [Accuracy](#accuracy)) |
| Readiness score (9 contributors, incl. sleep regularity) | ✅ | ✅ same contributors and Oura's published thresholds; calibrated to your history |
| Activity score, goal, steps, calories, distance, MET timeline, inactivity | ✅ | ✅ calibrated; steps from a per-user model fitted to your Oura step counts (≈ without an import) |
| Resting HR, HRV, overnight HR/HRV charts, recovery index | ✅ | ✅ |
| Body temperature deviation | ✅ | ✅ |
| Blood oxygen (SpO₂), breathing rate | ✅ | ✅ |
| Daytime heart rate (hourly ranges), live heart rate | ✅ | ✅ |
| Sleep debt, bedtime guidance, naps | ✅ | ✅ / ≈ |
| Symptom radar | ✅ | ✅ (open_health's model-free version) |
| Daytime stress, resilience | ✅ | ≈ Oura's published design (HR + HRV + finger temperature vs. a 5-day+ baseline; 14-day resilience), levels matched to your history |
| Cardio capacity (VO₂ max) | ✅ | ≈ resting-HR method anchored to your last Oura (or lab) VO₂ max |
| Your Oura history | ✅ | ✅ import the Membership Hub export: baselines, trends (1 year), workouts |
| Workouts: live tracking with HR | ✅ | ✅ live HR, zones, calories, auto-reconnect |
| Workout auto-detection | ✅ (cloud ML) | ≈ detects activity bouts; you choose the type |
| Tags, rest mode | ✅ | ✅ |
| Trends (7/30/90 days, 1 year) | ✅ | ✅ 18 metrics, including imported Oura history |
| Browse back to any date (calendar) | ✅ | ✅ ring days scored as of that day; imported days show Oura's own scores and hypnogram |
| Battery, find my ring / case | ✅ | ✅ (signal-strength finder) |
| Measurement settings (daytime HR, SpO₂, steps, workout HR) | ✅ | ✅ |
| Health Connect | ✅ | ✅ write-only, 11 data types |
| Background sync | ✅ | ✅ WorkManager, 30 min – 4 h |
| Data export | partial | ✅ SQLite backup, research CSVs, journal JSON |
| Oura Advisor (AI), Health Radar / blood-pressure signals, cardiovascular age | ✅ | ❌ cloud services or proprietary models |
| Meals & glucose, Health Records, care, community | ✅ | ❌ Oura services |
| Firmware updates | ✅ | ❌ see below |
| Cycle insights | ✅ | ❌ not built yet |

≈ means reconstructed: the app uses the same inputs and structure, but the numbers won't match Oura's exactly. Every score shows its contributors so you can see why it is what it is.

## Install

**Releases (recommended).** Each version is published under **Releases** with a signed `Oura-Ring-vX.Y.Z.apk`. In [Obtainium](https://github.com/ImranR98/Obtainium), add `https://github.com/bags156/Oura-Ring` to get updates.

**Debug builds.** Every push builds one: **Actions → Build Android APK →** open a run **→ Oura-Ring-debug**.

Every build is signed with the same public key in `signing/` (see `signing/README.md`), so any build installs over any other. Needs Android 8+ on a 64-bit ARM phone.

**Publishing a release:** change `version.txt` and push.

## Set up your ring

You can try everything first with **Explore with demo data** (45 days of generated data). It's kept separate from your real ring data.

Pairing takes the ring over from the Oura app:

1. **Sync in the Oura app one last time, then request your data export** (Membership Hub → My account → Export data; free, may take a few days to arrive). Import it later under Ring → *Oura history & calibration* — see [Accuracy](#accuracy).
2. **Factory-reset the ring** from the Oura app (your ring's settings → Factory reset).
3. **Don't set it up in the Oura app again.** That installs Oura's key and locks this app out until another reset.
4. Put the ring on its charger next to the phone, open this app and tap **Pair my ring**.
5. The app bonds over Bluetooth, installs a fresh random key on the ring, turns on the standard measurements and runs the first sync.
6. **Back up the key** (Ring → Ring key). The ring never reveals it again. If you lose it (new phone, reinstall), the ring has to be factory-reset to pair again. Your synced data on the phone is unaffected.

To go back to the Oura app: Ring → Ring key → Factory reset, then set the ring up in the Oura app as new.

**Firmware updates** need Oura's servers. If you want one, sync here, reset, update in the Oura app, then reset again and pair here using your saved key (*I have a key from an earlier pairing*).

## Accuracy

The ring measures heart beats, HRV, temperature, SpO₂, movement and its own sleep stages; those raw measurements are the same ones Oura used. The scores are where an independent app can drift from Oura, so this app **calibrates to you**:

- **Import your Oura export** (Ring → *Oura history & calibration*). Every day in it pairs Oura's raw metrics with Oura's own sub-scores and scores. The app fits, per contributor, an isotonic / binned / linear curve from the raw metric to *your* Oura sub-score, re-fits the combiner weights, learns your activity-goal rule, a steps-per-minute model from your MET minutes to Oura's step counts, a calorie factor, your typical stressed/restored minutes, your resilience level cut-points, your VO₂ max anchor, and your deep/REM distribution.
- A fitted curve is used only if it beats the built-in curve on your own history under blocked cross-validation, and the screen shows each score's held-out error before and after (e.g. *Sleep score ±0.5 pts · was ±5.7*).
- Baselines (resting HR, HRV balance, sleep and activity balance) are mature on the first night, and Trends reach back a year.

Sleep stages: the import also trains a **personal staging model** on Oura's own hypnograms of your nights (from the 5-minute HR/HRV and 30-second movement the ring measures), shown with its agreement on held-out nights. Steps can additionally be calibrated against your phone's step count via Health Connect.

What calibration can't fix: it reproduces Oura's **scoring** from the same inputs. Where the ring's on-board result differs from what Oura's phone software would have produced — chiefly sleep staging and Oura's Real Steps model, both proprietary and not used here — the app aligns deep/REM minutes to your Oura distribution after three weeks, and steps to your Oura history, but per-night differences remain. Details and sources per metric: [docs/ACCURACY.md](docs/ACCURACY.md).

## How it works

```
Ring 5 ──BLE──▶ RingLink (Kotlin, GATT)  ──frames──▶  RingSession (Rust, open_oura's OuraClient)
                                                           │ auth → stream setup → time sync → history drain
                                                           ▼
                                                    oura.db (SQLite, open_oura schema)
                                                           │
                         oura_summary::build_summary (open_health) + view.rs (scores, stress, trends)
                                                           ▼
                                                 view-model JSON ──▶ Compose UI
```

- `rust/ring-core`: the Rust core, exposed to Kotlin with UniFFI. `upstream.rs` is open_health's `oura-core` session code. `ext.rs` adds battery, live HR, latest vitals and measurement features. `view.rs` holds the scoring and view model. `journal.rs` stores tags, workouts and rest mode. `history.rs` imports the Oura export; `calib.rs` holds the shared features, built-in curves and per-user calibration. `demo.rs` generates synthetic ring history that goes through the real decoders, and `synth.rs` a synthetic Oura export with a known truth (used by the tests and demo mode).
- `app/`: Kotlin + Jetpack Compose. `ble/` (scan, bond, GATT link), `ring/` (session orchestration, foreground service, background worker, Keystore-encrypted key), `data/` (view model), `health/` (Health Connect), `ui/`.
- The auth key is encrypted with an Android Keystore key and excluded from backups. Health data never leaves the phone unless you export it or turn on Health Connect.

Scores are reconstructions: Oura computes them on the phone in a native engine whose constant tables can't be read cleanly. The default contributor weights come from open_oura's calibration against real Oura exports ([score-weights.md](https://github.com/Th0rgal/open_oura/blob/main/docs/algorithms/score-weights.md)); the built-in curves follow Oura's published thresholds and are documented in `calib.rs`; with your export, both are fitted to you. Oura's encrypted machine-learning models aren't used or included.

## Build

Needs JDK 17, Android SDK 36 + build-tools 35, an Android NDK, Rust with `aarch64-linux-android`, and `cargo-ndk`:

```sh
rustup target add aarch64-linux-android && cargo install cargo-ndk
export ANDROID_HOME=/path/to/sdk          # NDK picked from $ANDROID_HOME/ndk
./gradlew assembleDebug                   # runs scripts/build-rust.sh first
(cd rust && cargo test --lib)             # core tests: demo data → scores, journal, protocol
```

`scripts/build-rust.sh` builds `libringcore.so` and generates the Kotlin bindings into `app/build/`. CI does the same (`.github/workflows/build.yml`).

Hardware checks are in [docs/HARDWARE_TESTING.md](docs/HARDWARE_TESTING.md). Third-party licenses are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
