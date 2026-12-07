#!/usr/bin/env bash
# Builds the Rust core for iOS device + simulator, generates Swift bindings and packs
# everything into ios/Generated/. Runs on macOS (local Mac or GitHub macos runner).
set -euo pipefail
cd "$(dirname "$0")/.."

CRATE=scale-core
LIB=libscale_core.a
OUT=ios/Generated
PROFILE=${PROFILE:-release}

rustup target add aarch64-apple-ios aarch64-apple-ios-sim >/dev/null

for t in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build -p "$CRATE" --features ffi --profile "$PROFILE" --target "$t"
done

# Host build only to read UniFFI metadata from the library.
cargo build -p "$CRATE" --features ffi --profile "$PROFILE"
rm -rf "$OUT" build/headers && mkdir -p "$OUT" build/headers
cargo run -q -p uniffi-bindgen -- generate \
  --library "target/$PROFILE/libscale_core.dylib" \
  --language swift --out-dir build/bindings

cp build/bindings/scale_core.swift "$OUT/"
cp build/bindings/scale_coreFFI.h build/headers/
cp build/bindings/scale_coreFFI.modulemap build/headers/module.modulemap

xcodebuild -create-xcframework \
  -library "target/aarch64-apple-ios/$PROFILE/$LIB" -headers build/headers \
  -library "target/aarch64-apple-ios-sim/$PROFILE/$LIB" -headers build/headers \
  -output "$OUT/ScaleCore.xcframework"

echo "OK: $OUT/ScaleCore.xcframework + $OUT/scale_core.swift"
