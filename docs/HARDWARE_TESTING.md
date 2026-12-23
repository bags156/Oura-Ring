# Hardware testing

None of this has been run against a physical ring yet. Work through it in order. If a step fails, copy **Ring → Diagnostics** (it contains no health data or keys) into an issue.

## 0. Before pairing

- [ ] Install, choose **Explore with demo data**, look around every tab, then turn demo off (Ring tab).
- [ ] Ring → Find my ring: the ring (and charging case) show up with changing signal strength.

## 1. Pairing (ring factory-reset in the Oura app, on its charger)

- [ ] Pair my ring → Find my ring lists the ring (not the charging case).
- [ ] Android's Bluetooth pairing prompt appears; accept it.
- [ ] "Paired" screen with the serial; the first sync starts.
- [ ] Ring → Ring key shows a 32-character key. Copy it somewhere safe.
- [ ] Diagnostics shows `subscribed to N characteristics` (N = 3–4 on a Ring 5) and `paired <serial>`.

If pairing fails with "is the ring factory-reset?", the ring still has a key. If it fails while subscribing, forget the ring in Android's Bluetooth settings and retry.

## 2. Sync

- [ ] Sync from the Today header: progress shows events; "Synced just now".
- [ ] Close the app and reopen after 20 minutes: it syncs again by itself.
- [ ] Leave the phone alone for 1–2 hours with background sync on: "Synced … ago" updates.
- [ ] Ring tab → Check battery shows a percentage. The battery chart fills in over a few days.
- [ ] Ring tab → Measurements: daytime HR, SpO₂, step detection and workout HR are on.

## 3. First night

- [ ] Morning sync: Sleep tab shows a hypnogram ("Stages from the ring's own sleep analysis"), times and contributors.
- [ ] If stages are missing, sync again 30–60 minutes after waking (the ring analyses the night after you get up).
- [ ] Readiness shows a score marked *still learning* for the first two weeks.
- [ ] Today → Heart rate shows hourly bars. Stress appears after a few days of daytime wear.

## 4. Live features

- [ ] Heart rate → Measure live heart rate: beats appear within ~20 s (ring worn, hand still).
- [ ] Workout → Start tracking → lock the phone for 5 minutes → unlock: still recording, notification shows bpm.
- [ ] Finish & save: workout appears on Today with calories and an HR chart.

## 5. Health Connect

- [ ] Ring → Health Connect → turn on → grant permissions → "Exported N records".
- [ ] Health Connect app → Data and access → sleep, heart rate and steps from this app.

## 6. Recovery paths

- [ ] Turn Bluetooth off mid-sync: the sync fails cleanly; the next sync resumes.
- [ ] Ring → Ring key → Factory reset (only when you want to go back to the Oura app).

## Things to watch

- **Clock warnings on Today**: the ring dates its history from time-sync anchors. One appearing after a fresh pairing usually clears after the next sync.
- **Steps** are estimated from movement intensity. Oura's own step counter is server-gated, and this app doesn't decode its output yet.
- **Charging indicator**: the meaning of the ring's "charging progress" field is inferred, not confirmed.
