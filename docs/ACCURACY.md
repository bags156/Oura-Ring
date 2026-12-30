# Accuracy: how each metric compares with the Oura app

The ring is the same, so anything the ring measures itself is the same data Oura used. Accuracy questions are about what's computed afterwards: scores, steps, stress and VO₂ max. For each metric below: what Oura does (from its own documentation), what this app does, and what's left.

**Using the app with the Oura app (Oura account mode)?** Then none of this applies: every score, contributor, sleep stage, stress and resilience level and VO₂ max is read from your Oura account through the Oura API and shown unchanged. This page is about direct ring mode, where the app computes those itself.

**Calibration** means importing your Oura data export (Ring → *Oura history & calibration*). Each day in the export pairs Oura's raw metrics with Oura's own sub-scores and scores. From those pairs the app learns your curves, and it reports each fit's error on days held out of that fit.

## Measured by the ring: same data as Oura

| Metric | Notes |
|---|---|
| Resting (lowest) HR, average HRV | The nightly lowest HR and mean RMSSD, the same definitions as Oura's `lowest_heart_rate` / `average_hrv`. |
| Skin temperature, deviation | The ring's own temperature. Deviation is measured against your own previous nights. |
| SpO₂, breathing rate, live and daytime HR | The ring's own measurements. |
| Sleep stages | See *Sleep stages* below. |

## Sleep stages

Oura stages sleep on the phone with a model this app can't use: open_oura found it ships encrypted, with the key delivered by Oura's servers. Its published predecessor (Altini & Kinnunen, *Sensors* 2021) is a gradient-boosted tree classifier. It uses accelerometer, temperature, HRV and circadian features, each normalised within the night. In that study, agreement with polysomnography across four stages was:

| Features | Agreement |
|---|---|
| Movement only | 57% |
| + temperature | 60% |
| + HRV | 76% |
| + circadian | 79% |

**Personal staging model (with an import).** The export holds Oura's own 30-second stages for every night. Alongside them it has 5-minute heart rate and RMSSD and 30-second movement classes.

The ring computes those 5-minute values on board (`hrv_event`). Its `motion_period` events carry four motion levels, matching Oura's four movement classes. So the app trains the same kind of model on your nights, with Oura's stages as labels:

- 24 features per epoch: per-night robust-normalised HR and HRV, their rolling means and spread, movement counts and time since and until movement, night progress, clock time, and a homeostatic decay term.
- Gradient-boosted trees with a softmax output.
- Optional HMM smoothing using your own stage transitions.
- Tested on your newest 20% of nights, which it never saw. The app reports epoch agreement, Cohen's κ, per-night deep/REM/light/awake error, and a time-of-night-only baseline for comparison.

The model replaces the ring's own staging only if it reaches 60% agreement and κ 0.4. You can also choose the source yourself.

On the synthetic test export it reaches 93% (baseline 67%). Real nights will be lower. The metrics shown are measured on your own data.

**Without an import.** The ring's on-board staging is used. If an export without hypnograms was imported, deep and REM minutes are mapped onto your Oura distribution after 21 nights.

## Scores

| Score | Built-in (no import) | Calibrated |
|---|---|---|
| **Sleep** (7 contributors) | open_oura's recovered weights (35/15/10/10/10/10/10). Curves follow Oura's guidance, e.g. 90 min or more of REM is optimal. | Per-contributor curves fitted to your sub-scores, plus re-fitted weights (see *How fast tuning starts*). |
| **Readiness** (9 contributors) | Oura's current set, including **sleep regularity**, and Oura's published windows and thresholds: <br>• resting HR vs. your 2-month average, penalised at +3–5 bpm or −10–15 bpm<br>• HRV: recency-weighted 14 days vs. 3 months<br>• Recovery index: hours after your heart rate stabilises, with 6 h or more optimal<br>• previous-day activity: ≤ 8 h of inactivity is fine<br>• sleep and activity balance: 2 weeks vs. 2 months | Same, plus:<br>• the "stabilised" tolerance for the Recovery index (0–6 bpm)<br>• the HRV and resting-HR curves<br>• the weights, which now include sleep regularity |
| **Activity** (6 contributors) | Inactive time, hour-long inactive stretches, days meeting target, training days and volume, easy days. | Curves, weights, and which "training day" threshold (15/30/45 min) explains your scores. |
| **Activity goal** | Your setting, adjusted ±15–25% by readiness. | Your own Oura rule: target = base + slope × (readiness − 75), fitted to your history. |

### How fast tuning starts

- **Part-scores:** a straight line from your measurement to Oura's part-score from **8 days**, checked by leaving each day out in turn. Free-form (isotonic or binned) curves join at **20 days**. A line may follow your data one range-width past the days it has seen, then holds. Parts built on 7-day windows (targets met, training days and volume, easy days, activity balance) skip a new account's first week, when Oura is still using new-member defaults.
- **Weights** that combine part-scores into a score: from **10 days**, fitted to Oura's own part-scores with a pull toward the built-in weights, its strength chosen on held-out days.
- Every piece is used only when it beats the built-in version on days it didn't learn from.

On one real account with 15 days (Dec 2026), tuning each morning only on the days before it gave: sleep 1.6 points from Oura (built-in 6.1), readiness 4.7 (8.1), activity 2.0 (3.0). The readiness figure includes a stricter built-in resting-heart-rate curve (about 7 points per bpm above your average) that was set from that same account, so it flatters the test a little.

With 22 days (Dec 29), over 14 mornings: readiness 3.7 points (79 % within 5), sleep 1.6 (100 %), activity 2.6 (92 %), steps about 10 % (median). The 7 mornings after that change were new data: readiness 2.7, sleep 1.7, activity 3.2. Those sleep figures use Oura's sleep stages. Re-scored with this app's own stages (its model trained only on earlier nights, 68 % epoch agreement with Oura), the sleep score was 4.0 points off over 10 nights: the realistic figure for direct ring mode. HRV balance can also use last night against the week before, which in a new account's first months follows Oura better (r = 0.72) than the 3-month comparison.

### Switching from the Oura app to direct ring mode

This app measures heart rate, HRV and breathing from the ring's raw beats with its own methods, so its numbers can sit a little above or below Oura's for the same night. Because readiness compares each night with your baseline, and that baseline starts as your Oura history, even a 2 bpm difference in method would look like a bad night every night (resting heart rate alone moves about 7 points per bpm).

So for its first 14 nights in direct mode, the app compares its own readings with your last 14 Oura nights and shifts them onto Oura's scale: resting heart rate and breathing by the difference in medians, HRV by their ratio. The shift is shrunk while there are few nights (n / (n + 2)) and needs at least 3. After 14 nights it stops moving, so a real change later on still shows. Temperature isn't shifted: both report it as a deviation from your own baseline. The calibration screen shows the shift as *Lining up with Oura*.

Without calibration, the scores are reconstructions with the right structure. With it, the screen shows each score's held-out error, side by side with the built-in curves' error on the same days.

Calibration is only as good as its inputs. If the ring's input differs from what Oura would have used, the score inherits that difference. Sleep staging is the main case.

## Steps and calories

Oura's **Real Steps** is a machine-learning pedometer. It reads gait features from the ring's `real_step` events (0x7e/0x7f): 27 quantised columns per window, which Oura's proprietary `steps_motion_decoder` turns into 11 gait features per 10 seconds. The column semantics aren't public, so the app doesn't decode them. It does count the packets, because the ring records them while you're stepping.

Independent validation found Oura's own step count correlates well at group level but with systematic individual bias (Kristiansson et al., 2023). Oura says Real Steps cut step counts by about 20% on average.

The app's step estimate is built in layers; the most specific available one is used:

1. **Default.** Minute-level METs through a cadence curve set for Oura's MET scale: no steps below 1.5 METs (sitting and fidgeting), a few from 1.5 to 2.5, a walking ramp from 3 to 4 METs, a walking plateau of about 90–115 steps/min up to 8, and running cadences only from 10. Oura's minute METs run higher than the lab tables (CADENCE-Adults puts about 100 steps/min at 3 METs), so a curve anchored there counted sitting minutes as steps and brisk walks as runs; on real Oura days that earlier curve was about 160% off, this one about 20%.
2. **With an Oura export** (and in *This app vs Oura*, from your Oura account). Your own MET→steps curve, fitted to Oura's daily step counts once there are 10 full days, and used only if it beats the default on held-out days. On the synthetic test export, median daily error fell from about 22% to about 3%.
3. **With your phone's steps (Health Connect).** Hourly step counts written by your phone's pedometer app become a personal answer key. The app fits a cadence curve plus steps per gait packet to hours when the ring was worn. Hours when the phone obviously stayed behind (its count far below what the ring's movement implies) are dropped. The result is used only if it beats layer 1 or 2 on held-out days.

**Active calories:** Σ max(MET − 1, 0) × weight / 60. With an export, the app also fits a per-user factor to Oura's active calories.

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

- Oura's own staging and Real Steps models (proprietary). The app approximates both: a personal staging model trained on your Oura stages, and steps calibrated to your Oura history and your phone.
- Cardiovascular age.
- Health Radar.
- Automatic workout-type recognition.

## Sources

- Oura support, *Readiness contributors*: windows and thresholds for each contributor; rating bands 85+ Optimal, 70–84 Good, 60–69 Fair.
- Oura, *Innovating Health* white paper (2024): Daytime Stress and Resilience algorithms.
- Altini & Kinnunen (2021), *Sensors* 21(13):4302: Oura's staging features and ablation.
- Kristiansson et al. (2023), *BMC Med Res Methodol* 23:50: validation of Oura step count and energy expenditure.
- open_oura `docs/algorithms/sleepnet.md` (why Oura's current staging model can't be used) and the `real_step` / `motion_period` / `hrv_event` decoders.
- Oura API v2 OpenAPI spec: field names of the export (`daily_sleep`, `daily_readiness` incl. `sleep_regularity`, `daily_activity` incl. `met` / `target_calories`, sleep periods incl. `heart_rate` samples, `daily_stress`, `daily_resilience`, `vo2_max`).
- open_oura, `docs/algorithms/score-weights.md`: recovered combiner weights and the calibration approach.
- Tudor-Locke et al., CADENCE-Adults: walking cadence vs. METs.
- Uth, Sørensen, Overgaard & Pedersen (2004), *Eur J Appl Physiol* 91:111–115: VO₂max from the HRmax/HRrest ratio.

## Body battery

A 0–100 energy gauge in the spirit of Garmin's Body Battery, which is built on Firstbeat's HRV analysis and isn't public. This one is the app's own, and Oura has nothing to compare it with, so treat it as a guide, not a measurement. It works the same in both modes, quarter-hour by quarter-hour, carrying over from day to day:

- **Sleep charges** toward 100, faster when each 5-minute stretch has a lower heart rate and higher HRV than your usual sleep, and in deep sleep; awake time in bed barely charges. 7½ average hours take you from 30 to about 85.
- **Daytime stress readings** (awake and still): stressed −10 an hour, engaged −3.2, relaxed −1.2, restored up to +3.2. With no reading (moving, or nothing measured), being awake costs 2.4 an hour.
- **Activity** costs 0.08 per MET above 2.5 per minute: about −7 for an hour's brisk walk, −22 for an hour's run.

With the Oura app, Oura's API has only each day's stressed and restored minutes, so the moments are placed from your 5-minute heart rate while you're still: quarters are compared with your own awake heart rate over the previous two weeks, and each day the highest are labelled stressed and the lowest restored, as many as Oura reported.

On one real account (21 days, Dec 2026), the level on waking tracked Oura's readiness (r = 0.79) and sleep score (r = 0.66), which is a consistency check, not a validation.
