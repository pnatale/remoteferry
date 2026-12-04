#!/bin/sh
# Build the Rust viewer core (crates/android over crates/mobile) for Android
# phones (arm64-v8a) and the x86_64 emulator, into app/src/main/jniLibs.
# Gradle runs this before every build; run it by hand after Rust changes too.
#   android/build-rust.sh            release (default)
#   android/build-rust.sh debug      faster to build, slower to run
# Needs: rustup targets aarch64-linux-android x86_64-linux-android,
# cargo-ndk, and an NDK (ANDROID_NDK_HOME, or found next to the SDK).
set -e
cd "$(dirname "$0")/.."
MODE=${1:-release}
# Compiled files stay on this computer (thousands of small files are slow on
# a network share). Safe to delete at any time.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/RemoteFerry/target-android}"
if [ -z "$ANDROID_NDK_HOME" ]; then
  SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
  [ -z "$SDK" ] && [ -f android/local.properties ] && SDK=$(sed -n 's/^sdk.dir=//p' android/local.properties)
  NDK=$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)
  [ -n "$NDK" ] && export ANDROID_NDK_HOME="$NDK"
fi
# 16 KB memory pages (required by Google Play for apps targeting Android 15+).
PAGES="-C link-arg=-Wl,-z,max-page-size=16384"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="$PAGES"
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="$PAGES"
FLAG=""; [ "$MODE" = release ] && FLAG="--release"
ABIS="${RF_ANDROID_ABIS:-arm64-v8a x86_64}"
TARGETS=""; for A in $ABIS; do TARGETS="$TARGETS -t $A"; done
cargo ndk $TARGETS --platform 26 -o android/app/src/main/jniLibs build -p rf-android $FLAG
echo "Built rf-android ($MODE) for: $ABIS"
