#!/usr/bin/env bash
# Run by .github/workflows/screenshots.yml inside a booted emulator: installs the debug APK,
# switches it to demo data (debug builds only) and captures every main screen.
set -uo pipefail

PKG=io.github.bags156.oura
OUT=shots
mkdir -p "$OUT"

adb shell settings put system screen_off_timeout 1800000 || true
adb shell svc power stayon true || true
adb shell wm dismiss-keyguard || true
adb install -r -g app/build/outputs/apk/debug/app-debug.apk
adb logcat -c || true

shoot() {
  sleep "${2:-3}"
  adb exec-out screencap -p > "$OUT/$1.png"
  echo "captured $1"
}

scroll_down() {
  adb shell input swipe 540 1800 540 700 600
}

launch() {
  adb shell am force-stop "$PKG"
  adb shell am start -W -n "$PKG/.MainActivity" "$@" > /dev/null
}

# 1. first run
adb shell pm clear "$PKG" > /dev/null
for p in BLUETOOTH_SCAN BLUETOOTH_CONNECT POST_NOTIFICATIONS; do adb shell pm grant "$PKG" "android.permission.$p" 2>/dev/null || true; done
launch
shoot 00-welcome 4

# 2. demo data (first launch generates 45 days on the phone through the Rust core)
launch --es demo 1
shoot 01-today 14
scroll_down; shoot 01-today-2 2
scroll_down; shoot 01-today-3 2
scroll_down; shoot 01-today-4 2

for tab in sleep activity health ring; do
  launch --es demo 1 --es tab "$tab"
  shoot "02-$tab" 6
  scroll_down; shoot "02-$tab-2" 2
  scroll_down; shoot "02-$tab-3" 2
done

for screen in readiness trends stress heart workout resilience symptoms pair goals sync; do
  launch --es demo 1 --es screen "$screen"
  shoot "03-$screen" 6
  scroll_down; shoot "03-$screen-2" 2
done

launch --es demo 1 --ei day 9
shoot 04-today-rough-day 6

# crashes / errors from this app
adb logcat -d -v time > "$OUT/logcat-full.txt" || true
grep -E "AndroidRuntime|FATAL|Ring/|$PKG|jna|UnsatisfiedLink|uniffi" "$OUT/logcat-full.txt" > "$OUT/logcat.txt" || true
rm -f "$OUT/logcat-full.txt"
echo "done"
