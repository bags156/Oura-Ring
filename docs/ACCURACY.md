# Accuracy: how each metric compares with the Oura app

The ring is the same, so anything the ring measures itself is the same data Oura used. Accuracy questions are about what's computed afterwards: scores, steps, stress and VO₂ max. For each metric below: what Oura does (from its own documentation), what this app does, and what's left.

**Calibration** means importing your Oura data export (Ring → *Oura history & calibration*). Each day in the export pairs Oura's raw metrics with Oura's own sub-scores and scores. From those pairs the app learns your curves, and it reports each fit's error on days held out of that fit.

## Measured by the ring: same data as Oura

| Metric | Notes |
|---|---|
| Resting (lowest) HR, average HRV | The nightly lowest HR and mean RMSSD, the same definitions as Oura's `lowest_heart_rate` / `average_hrv`. |
| Skin temperature, deviation | The ring's own temperature. Deviation is measured against your own previous nights. |
| SpO₂, breathing rate, live and daytime HR | The ring's own measurements. |
| Sleep stages | The ring's **on-board** hypnogram. Oura re-stages each night on the phone with its own model, which isn't used here (proprietary). With calibration, deep and REM minutes are mapped onto your Oura distribution once the ring has 21 nights of its own. The mapping is blended in gradually and noted on the contributor ("≈ 72 min on Oura's scale"). |

## Scores

| Score | Built-in (no import) | Calibrated |
|---|---|---|
| **Sleep** (7 contributors) | open_oura's recovered weights (35/15/10/10/10/10/10). Curves follow Oura's guidance, e.g. 90 min or more of REM is optimal. | Per-contributor isotonic, binned or linear curves fitted to your sub-scores, plus re-fitted weights (non-negative least squares on the simplex). |
| **Readiness** (9 contributors) | Oura's current set, including **sleep regularity**, and Oura's published windows and thresholds: <br>• resting HR vs. your 2-month average, penalised at +3–5 bpm or −10–15 bpm<br>• HRV: recency-weighted 14 days vs. 3 months<br>• Recovery index: hours after your heart rate stabilises, with 6 h or more optimal<br>• previous-day activity: ≤ 8 h of inactivity is fine<br>• sleep and activity balance: 2 weeks vs. 2 months | Same, plus:<br>• the "stabilised" tolerance for the Recovery index (0–6 bpm)<br>• the HRV and resting-HR curves<br>• the weights, which now include sleep regularity |
| **Activity** (6 contributors) | Inactive time, hour-long inactive stretches, days meeting target, training days and volume, easy days. | Curves, weights, and which "training day" threshold (15/30/45 min) explains your scores. |
| **Activity goal** | Your setting, adjusted ±15–25% by readiness. | Your own Oura rule: target = base + slope × (readiness − 75), fitted to your history. |

Without calibration, the scores are reconstructions with the right structure. With it, the screen shows each score's held-out error, side by side with the built-in curves' error on the same days.

Calibration is only as good as its inputs. If the ring's input differs from what Oura would have used, the score inherits that difference. Sleep staging is the main case.

## Steps and calories

Oura's **Real Steps** is a machine-learning pedometer that classifies step patterns from accelerometer features. Those features are what the ring's `real_step` events carry, but decoding them needs Oura's model, so they aren't used here.

**Steps without an import.** Steps come from minute-level MET values, through a cadence curve anchored on the CADENCE-Adults findings: about 100 steps/min at 3 METs and about 130 at 6. That's better than the earlier flat estimate, but still an estimate. Cycling or rowing can produce high METs with no steps.

**Steps with an import.** The export has Oura's minute-level MET series *and* its daily step counts. The app fits *your* steps-per-minute curve from those (box-constrained ridge regression with cross-validation) and reports the median daily error. On the synthetic test export, the error falls from about 22% to about 3%.

**Active calories.** Calculated as Σ max(MET − 1, 0) × weight / 60. With an import, this also gets a per-user factor fitted to Oura's active calories.

## Daytime stress and resilience

Oura has described both algorithms in its white paper (*Innovating Health*, 2024).

**Stress** is computed every 15 minutes, using only times you're awake, wearing the ring and still. It compares HR, HRV (RMSSD) and finger temperature with your own baseline. That baseline needs at least 5 days and updates daily. Stressed and Restored mean significant deviations from your baseline; Engaged and Relaxed are the band around it. A day gets a label when at least 25% of its readings are in that level; an even split counts as Normal. This app follows that design.

Oura doesn't publish its thresholds. With an import, the app sets them so that your typical day matches the stressed and restored minutes Oura used to report for you.

**Resilience** combines three components over the last 14 days, weighted toward recent days, with at least 5 days of each:
- sleep recovery: Sleep score, resting HR, HRV balance, Recovery index
- daytime recovery
- stress

With an import, the component curves, their weights and the level cut-points are fitted to your Oura resilience levels. The screen shows how many days match.

## VO₂ max

Oura's Cardio Capacity uses a walking test. The app's options:

- **No import:** the mean of two estimates. One is the heart-rate-ratio method (Uth et al., 2004), from your measured resting HR and age-predicted max HR, with an age-adjusted factor. The other is open_health's non-exercise model. This is a population estimate.
- **With an import, or a value you enter from a lab or device:** your personal HRmax/HRrest factor carries that value forward as your resting HR changes, capped at ±15%.

## What isn't reproduced

- Oura's phone-side sleep staging and Real Steps models (proprietary).
- Cardiovascular age.
- Health Radar.
- Automatic workout-type recognition.

## Sources

- Oura support, *Readiness contributors*: windows and thresholds for each contributor; rating bands 85+ Optimal, 70–84 Good, 60–69 Fair.
- Oura, *Innovating Health* white paper (2024): Daytime Stress and Resilience algorithms.
- Oura API v2 OpenAPI spec: field names of the export (`daily_sleep`, `daily_readiness` incl. `sleep_regularity`, `daily_activity` incl. `met` / `target_calories`, sleep periods incl. `heart_rate` samples, `daily_stress`, `daily_resilience`, `vo2_max`).
- open_oura, `docs/algorithms/score-weights.md`: recovered combiner weights and the calibration approach.
- Tudor-Locke et al., CADENCE-Adults: walking cadence vs. METs.
- Uth, Sørensen, Overgaard & Pedersen (2004), *Eur J Appl Physiol* 91:111–115: VO₂max from the HRmax/HRrest ratio.
