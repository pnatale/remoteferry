#!/bin/sh
# Build the Rust viewer core (crates/mobile) for iPhone/iPad and the Apple
# silicon simulator, and wrap both in ios/build/RFMobile.xcframework, which
# the Xcode project links. Run again after changing any Rust code.
#   ios/build-rust.sh            release (default)
#   ios/build-rust.sh debug      faster to build, slower to run
set -e
cd "$(dirname "$0")/.."
MODE=${1:-release}
# Compiled files stay on this Mac (thousands of small files are slow on a
# network share). Safe to delete at any time.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/RemoteFerry/target}"
FLAG=""; [ "$MODE" = release ] && FLAG="--release"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
for T in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build -p rf-mobile --lib --target "$T" $FLAG
done
# The xcframework is large too: it lives next to the target directory and
# ios/build is a link to it.
BUILD="${RF_BUILD_DIR:-$HOME/Library/Caches/RemoteFerry/build}"
mkdir -p "$BUILD"
[ -L ios/build ] || { [ -e ios/build ] && mv ios/build ios/build-old; ln -s "$BUILD" ios/build; }
OUT="$BUILD/RFMobile.xcframework"
rm -rf "$OUT"
xcodebuild -create-xcframework \
  -library "$CARGO_TARGET_DIR/aarch64-apple-ios/$MODE/librf_mobile.a" -headers crates/mobile/include \
  -library "$CARGO_TARGET_DIR/aarch64-apple-ios-sim/$MODE/librf_mobile.a" -headers crates/mobile/include \
  -output "$OUT"
echo "Built $OUT ($MODE)"
