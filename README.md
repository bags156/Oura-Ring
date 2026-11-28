# Oura Ring for Android

A replacement for the Oura app that talks to your **Oura Ring 5** (also Gen 3 and Ring 4) directly over Bluetooth. Everything stays on your phone: there's no Oura account, membership, cloud or analytics.

It builds on [open_oura](https://github.com/Th0rgal/open_oura) and [open_health](https://github.com/Th0rgal/open_health) (MIT). Those projects reverse-engineered the ring's Bluetooth protocol and confirmed pairing, auth and data sync on a real Ring 5. This app adds an Android Bluetooth layer, a Readiness / Sleep / Activity scoring engine, daytime stress, workouts, tags, Health Connect export and a full Compose UI.

**Status: first release, not yet tested against a physical ring.** CI builds it, the Rust core's tests pass, and demo mode runs the whole data path. But the Android Bluetooth code has never talked to a real ring. Expect the first pairing to need fixes, and use Ring → Diagnostics → Copy to report what happened. This is an independent project, not affiliated with Oura, and not a medical device.

## What it does (vs. the Oura app)

| | Oura app | This app |
|---|---|---|
| Sleep: stages, hypnogram, total/efficiency/latency, restfulness, timing | ✅ | ✅ uses the ring's own on-device staging |
| Sleep score (7 contributors) | ✅ | ≈ same contributors, open_oura's recovered weights (R² 0.999 vs. Oura) |
| Readiness score (8 contributors) | ✅ | ≈ same contributors and weights, transparent curves |
| Activity score, goal, steps, calories, distance, MET timeline, inactivity | ✅ | ≈ steps are estimated from movement intensity |
| Resting HR, HRV, overnight HR/HRV charts, recovery index | ✅ | ✅ |
| Body temperature deviation | ✅ | ✅ |
| Blood oxygen (SpO₂), breathing rate | ✅ | ✅ |
| Daytime heart rate (hourly ranges), live heart rate | ✅ | ✅ |
| Sleep debt, bedtime guidance, naps | ✅ | ✅ / ≈ |
| Symptom radar | ✅ | ✅ (open_health's model-free version) |
| Daytime stress, resilience | ✅ | ≈ this app's own estimates from HR + HRV + movement |
| Cardio capacity (VO₂ max) | ✅ | ≈ non-exercise estimate |
| Workouts: live tracking with HR | ✅ | ✅ live HR, zones, calories, auto-reconnect |
| Workout auto-detection | ✅ (cloud ML) | ≈ detects activity bouts; you choose the type |
| Tags, rest mode | ✅ | ✅ |
| Trends (7/30/90 days) | ✅ | ✅ 18 metrics |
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

1. **Sync in the Oura app one last time.** Your history stays in your Oura account. This app starts from what's on the ring.
2. **Factory-reset the ring** from the Oura app (your ring's settings → Factory reset).
3. **Don't set it up in the Oura app again.** That installs Oura's key and locks this app out until another reset.
4. Put the ring on its charger next to the phone, open this app and tap **Pair my ring**.
5. The app bonds over Bluetooth, installs a fresh random key on the ring, turns on the standard measurements and runs the first sync.
6. **Back up the key** (Ring → Ring key). The ring never reveals it again. If you lose it (new phone, reinstall), the ring has to be factory-reset to pair again. Your synced data on the phone is unaffected.

To go back to the Oura app: Ring → Ring key → Factory reset, then set the ring up in the Oura app as new.

**Firmware updates** need Oura's servers. If you want one, sync here, reset, update in the Oura app, then reset again and pair here using your saved key (*I have a key from an earlier pairing*).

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

- `rust/ring-core`: the Rust core, exposed to Kotlin with UniFFI. `upstream.rs` is open_health's `oura-core` session code. `ext.rs` adds battery, live HR, latest vitals and measurement features. `view.rs` holds the scoring and view model. `journal.rs` stores tags, workouts and rest mode. `demo.rs` generates synthetic history that goes through the real decoders.
- `app/`: Kotlin + Jetpack Compose. `ble/` (scan, bond, GATT link), `ring/` (session orchestration, foreground service, background worker, Keystore-encrypted key), `data/` (view model), `health/` (Health Connect), `ui/`.
- The auth key is encrypted with an Android Keystore key and excluded from backups. Health data never leaves the phone unless you export it or turn on Health Connect.

Scores are reconstructions: Oura computes them on the phone in a native engine whose constant tables can't be read cleanly. The contributor weights come from open_oura's calibration against real Oura exports ([score-weights.md](https://github.com/Th0rgal/open_oura/blob/main/docs/algorithms/score-weights.md)), and the contributor curves are documented in `view.rs`. Oura's encrypted machine-learning models aren't used or included.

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
