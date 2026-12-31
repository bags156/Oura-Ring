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
# The emulator's own launcher often shows "isn't responding" right after boot; hide such
# dialogs, and let the launcher settle before the first screenshot.
adb shell settings put global hide_error_dialogs 1 || true
sleep 20
adb install -r -g app/build/outputs/apk/debug/app-debug.apk
adb logcat -c || true

# Taps the centre of the first on-screen element whose text contains $1.
tap_text() {
  adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1 || return 0
  adb shell cat /sdcard/ui.xml > ui.xml 2>/dev/null || return 0
  local point
  point=$(python3 - "$1" <<'PY'
import re, sys, xml.etree.ElementTree as ET
needle = sys.argv[1]
try:
    nodes = ET.parse("ui.xml").iter("node")
except Exception:
    nodes = []
for node in nodes:
    if needle in (node.get("text") or ""):
        x1, y1, x2, y2 = map(int, re.findall(r"\d+", node.get("bounds")))
        print((x1 + x2) // 2, (y1 + y2) // 2)
        break
PY
)
  [ -n "$point" ] && adb shell input tap $point
}

dismiss_system_dialogs() {
  for _ in 1 2 3; do
    adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1 || return 0
    if adb shell cat /sdcard/ui.xml 2>/dev/null | grep -q "isn't responding"; then
      tap_text "Wait"
      sleep 2
    else
      return 0
    fi
  done
}

shoot() {
  sleep "${2:-3}"
  dismiss_system_dialogs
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

for screen in readiness trends stress heart workout resilience symptoms radar labs glucose cardioage pair goals sync; do
  launch --es demo 1 --es screen "$screen"
  shoot "03-$screen" 6
  scroll_down; shoot "03-$screen-2" 2
done

launch --es demo 1 --ei day 9
shoot 04-today-rough-day 6

# browsing back: the calendar, and a day from the imported Oura history
launch --es demo 1 --es screen calendar
shoot 06-calendar 8
launch --es demo 1 --ei daysago 80
shoot 06-oura-history-day 10
scroll_down; shoot 06-oura-history-day-2 2
launch --es demo 1 --ei daysago 80 --es tab sleep
shoot 06-oura-history-sleep 10

# Oura history & calibration (demo mode imports a synthetic Oura export)
launch --es demo 1 --es screen calibration
shoot 05-calibration 8
scroll_down; shoot 05-calibration-2 2
scroll_down; shoot 05-calibration-3 2
scroll_down; shoot 05-calibration-4 2

# "Use with the Oura app": the welcome's two modes, the account setup, then the whole
# app on a synthetic Oura account (demo mode of the account mode)
launch --es onboarding 1
shoot 07-welcome-modes 4
tap_text "Use with the Oura app"
shoot 07-account-setup 3
scroll_down; shoot 07-account-setup-2 2
scroll_down; shoot 07-account-setup-3 2

launch --es source cloud --es demo 1
shoot 08-cloud-today 18
scroll_down; shoot 08-cloud-today-2 2
scroll_down; shoot 08-cloud-today-3 2
scroll_down; shoot 08-cloud-today-4 2
for tab in sleep activity health ring; do
  launch --es source cloud --es demo 1 --es tab "$tab"
  shoot "08-cloud-$tab" 6
  scroll_down; shoot "08-cloud-$tab-2" 2
  scroll_down; shoot "08-cloud-$tab-3" 2
done
for screen in heart readiness stress resilience workout account calendar; do
  launch --es source cloud --es demo 1 --es screen "$screen"
  shoot "09-cloud-$screen" 6
  scroll_down; shoot "09-cloud-$screen-2" 2
done
launch --es source cloud --es demo 1 --es screen battery
shoot 09-cloud-battery 6
scroll_down; shoot 09-cloud-battery-2 2
# the demo ring was off one evening three days ago (no level, starts again that night)
launch --es source cloud --es demo 1 --es screen battery --ei day 3
shoot 09-cloud-battery-off 6
launch --es source cloud --es demo 1 --es screen battery --ei day 2
shoot 09-cloud-battery-restart 6
launch --es source ring --es demo 1 --es screen battery
shoot 05-battery-ring 6
launch --es source cloud --es demo 1 --ei daysago 200
shoot 09-cloud-old-day 10

# crashes / errors from this app
adb logcat -d -v time > "$OUT/logcat-full.txt" || true
grep -E "AndroidRuntime|FATAL|Ring/|$PKG|jna|UnsatisfiedLink|uniffi" "$OUT/logcat-full.txt" > "$OUT/logcat.txt" || true
rm -f "$OUT/logcat-full.txt"
echo "done"
