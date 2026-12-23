# Oura Ring for Android

A better-looking way to see your **Oura Ring 5** data (also Gen 3 and Ring 4). It works two ways:

- **Use with the Oura app (recommended).** Keep the ring set up in the Oura app as usual. This app signs in to your Oura account through Oura's official API and shows Oura's own numbers: scores, contributors, sleep stages, heart rate, stress, resilience, VO₂ max. Nothing is re-scored. Needs an Oura Membership (Oura's rule for the API).
- **Connect to the ring directly.** Skip the Oura app entirely: this app reads the ring over Bluetooth and computes everything on the phone. No account, membership or cloud. The Oura app can't use the ring at the same time.

You can switch between them under Ring → Oura account.

On your home screen, the [Launcher](https://github.com/bags156/Launcher)'s "Your apps" block can show today's readiness, sleep, activity and steps from this app, in either mode. The app shares only those numbers and a short note for each (a label, the night's total sleep, active calories, the step goal), only with the launcher (checked by its package and signing key), and only on the phone. Demo data is never shared.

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
| Workout auto-detection | ✅ (cloud ML) | ≈ detects activity bouts and guesses walking, running, cycling or hiking from movement, ring step events and heart rate; one tap to add, or change the type |
| Tags, rest mode | ✅ | ✅ |
| Trends (7/30/90 days, 1 year) | ✅ | ✅ 18 metrics, including imported Oura history |
| Browse back to any date (calendar) | ✅ | ✅ ring days scored as of that day; imported days show Oura's own scores and hypnogram |
| Battery, find my ring / case | ✅ | ✅ (signal-strength finder) |
| Measurement settings (daytime HR, SpO₂, steps, workout HR) | ✅ | ✅ |
| Health Connect | ✅ | ✅ write-only, 11 data types |
| Background sync | ✅ | ✅ WorkManager, 30 min – 4 h |
| Data export | partial | ✅ SQLite backup, research CSVs, journal JSON |
| Health Radar | ✅ | ≈ three areas against your own history: short-term strain (symptom radar), nighttime breathing (experimental: breathing disturbances an hour from overnight heart-rate surges and oxygen dips, scaled to your Oura history), heart strain (30-day resting HR and HRV vs. your usual, plus cuff blood-pressure readings you enter) |
| Blood pressure signals (cuffless) | ✅ | ❌ Oura's model; enter cuff readings instead |
| Cardiovascular age | ✅ | ≈ experimental: from overnight pulse-shape bursts (Pulse shape setting), the second-derivative aging index (Takazawa et al., 1998); shown as a range, and only once lined up with your Oura history's cardiovascular age |
| Oura Advisor (AI) | ✅ | ❌ not planned |
| Glucose | ✅ (Dexcom Stelo) | ✅ any monitor that writes to Health Connect, or finger-stick readings: time in range, GMI, variability, today's curve, the rise after meals you tag |
| Lab results | ✅ | ✅ 18 common markers you enter, with history and typical ranges (sex-specific where they differ; Lp(a) in mg/dL or nmol/L) |
| Meal photos, Health Records import, care, community | ✅ | ❌ Oura services |
| Firmware updates | ✅ | ❌ see below |
| Cycle insights | ✅ | ❌ not built yet |

≈ means reconstructed: the app uses the same inputs and structure, but the numbers won't match Oura's exactly. Every score shows its contributors so you can see why it is what it is.

## Install

**Releases (recommended).** Each version is published under **Releases** with a signed `Oura-Ring-vX.Y.Z.apk`. In [Obtainium](https://github.com/ImranR98/Obtainium), add `https://github.com/bags156/Oura-Ring` to get updates.

**Debug builds.** Every push builds one: **Actions → Build Android APK →** open a run **→ Oura-Ring-debug**.

Every build is signed with the same public key in `signing/` (see `signing/README.md`), so any build installs over any other. Needs Android 8+ on a 64-bit ARM phone.

**Publishing a release:** change `version.txt` and push.

## Use it with the Oura app

You can look around first with **Look around with demo data first** (a year of generated Oura data, kept apart from yours).

Oura only lets apps read your data through an API app registered to your own account. It's free and takes a couple of minutes, once:

1. Open the [Oura developer portal](https://developer.ouraring.com/applications) and sign in with your Oura account. Create a new application. Fill in any name, description, website, contact email, privacy policy and terms URL (it's only for you; this repo's URL works for all of them).
2. Under **Redirect URIs**, add exactly `http://localhost:47213/callback`.
3. Tick every data scope it offers (daily, heart rate, personal, workout, session, tag, SpO₂, stress, ring configuration, heart health).
4. Save, then copy the **Client ID** and **Client Secret**.
5. In this app: **Use with the Oura app** → paste both → **Sign in with Oura**. Your browser opens Oura's sign-in page. After you allow access, it comes back to the app, which reads the last year of your data.

Apps made on the newer portal get their tokens from `moi.ouraring.com`; older ones from `api.ouraring.com`. The app tries the first and falls back to the second, and remembers which one works.

After that it checks for new data in the background (Ring → Background sync) and whenever you open the app. Tokens and the client secret are stored encrypted on the phone and only sent to Oura. Tags and workouts you log here stay on the phone, because the Oura API is read-only.

Data is only as fresh as your Oura account, so open the Oura app now and then to let it upload from the ring. Live heart rate and ring settings need direct mode.

## Connect the ring directly

You can try everything first with demo data (45 days of generated data). It's kept separate from your real ring data.

Pairing takes the ring over from the Oura app:

1. **Sync in the Oura app one last time, then request your data export** (Membership Hub → My account → Export data; free, may take a few days to arrive). Import it later under Ring → *Oura history & calibration* — see [Accuracy](#accuracy).
2. **Factory-reset the ring** from the Oura app (your ring's settings → Factory reset).
3. **Don't set it up in the Oura app again.** That installs Oura's key and locks this app out until another reset.
4. Put the ring on its charger next to the phone, open this app and tap **Pair my ring**.
5. The app bonds over Bluetooth, installs a fresh random key on the ring, turns on the standard measurements and runs the first sync.
6. **Back up the key** (Ring → Ring key). The ring never reveals it again. If you lose it (new phone, reinstall), the ring has to be factory-reset to pair again. Your synced data on the phone is unaffected.

To go back to the Oura app: Ring → Ring key → Factory reset, then set the ring up in the Oura app as new.

**Firmware updates** need Oura's servers. If you want one, sync here, reset, update in the Oura app, then reset again and pair here using your saved key (*I have a key from an earlier pairing*).

## This app vs Oura

Signed in, Ring → **This app vs Oura** shows what the app would calculate if the ring were paired with it instead of the Oura app (direct ring mode), run on the same measurements Oura uploaded, next to Oura's own numbers: readiness, sleep and activity scores (how far apart, which way, the biggest miss, and how close once tuned to your history), steps, sleep-stage agreement once there are 20 nights to train and test on, the contributors that differ most, and a day-by-day table.

Signed in, the app also **carries what it learns into direct ring mode** after every sync: your Oura days and nights become direct mode's history (on top of any export you imported), Oura's workouts are added, and the calibration and personal sleep-staging model are refit whenever there's a new day, a new night or a revised score. So if you ever pair the ring with this app instead, it starts tuned to you, and every sync until then makes it a little closer to Oura. *This app vs Oura* shows how far it has got.

## Share your data

Signed in to your Oura account, Ring → **Share my data** saves everything the app has downloaded (Oura's own daily readiness, sleep scores, sleep sessions, activity, stress, resilience, SpO₂, VO₂ max, workouts and rest mode) as one JSON file and opens the share sheet, so you can save it or send it for analysis. Your profile and the 5-minute heart-rate stream are left out, and nothing leaves the phone unless you share the file. The first sign-in downloads your history back as far as the app's backfill setting.

## Accuracy

**With the Oura app:** every number is Oura's own, read from your account, so it matches the Oura app exactly (give or take a sync). The app's own additions are sleep debt (Oura's 14-day method against the usual need for your age), the bedtime window, and the symptom radar on Oura's nightly numbers.

**Direct ring mode:** the ring measures heart beats, HRV, temperature, SpO₂, movement and its own sleep stages; those raw measurements are the same ones Oura used. The scores are where an independent app can drift from Oura, so this app **calibrates to you**:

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
