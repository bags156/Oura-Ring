#!/usr/bin/env bash
# Builds the Rust core for Android and generates its Kotlin bindings.
#
#   scripts/build-rust.sh            # arm64-v8a (phones)
#   ABIS="arm64-v8a x86_64" scripts/build-rust.sh   # + emulator
#
# Needs: rustup targets (aarch64-linux-android …), cargo-ndk, and an Android NDK
# (ANDROID_NDK_HOME, or the newest one under $ANDROID_HOME/ndk).
# Outputs (both gitignored, consumed by app/build.gradle.kts):
#   app/build/rustJniLibs/<abi>/libringcore.so
#   app/build/generated/uniffi/io/github/bags156/oura/core/ringcore.kt
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RUST="$ROOT/rust"
OUT_LIBS="$ROOT/app/build/rustJniLibs"
OUT_KT="$ROOT/app/build/generated/uniffi"
ABIS="${ABIS:-arm64-v8a}"

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if [ -n "${ANDROID_NDK_LATEST_HOME:-}" ]; then
    export ANDROID_NDK_HOME="$ANDROID_NDK_LATEST_HOME"
  elif [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk" ]; then
    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$(ls "$ANDROID_HOME/ndk" | sort -V | tail -1)"
  fi
fi
echo "NDK: ${ANDROID_NDK_HOME:-<not set>}"

cd "$RUST"
# 1. Kotlin bindings, generated from an unstripped host build (release builds strip
#    the metadata UniFFI reads).
cargo build -p ring-core --lib
HOST_LIB=""
for f in target/debug/libringcore.so target/debug/libringcore.dylib; do
  [ -f "$f" ] && HOST_LIB="$f" && break
done
[ -n "$HOST_LIB" ] || { echo "host library not found" >&2; exit 1; }
rm -rf "$OUT_KT" && mkdir -p "$OUT_KT"
cargo run -q -p ring-core --bin uniffi-bindgen -- generate --library "$HOST_LIB" \
  --language kotlin --out-dir "$OUT_KT" --config ring-core/uniffi.toml --no-format

# 2. The Android libraries.
args=()
for abi in $ABIS; do args+=(-t "$abi"); done
mkdir -p "$OUT_LIBS"
cargo ndk "${args[@]}" --platform 26 -o "$OUT_LIBS" build --release -p ring-core --lib
find "$OUT_LIBS" -name '*.so' -exec ls -la {} \;
