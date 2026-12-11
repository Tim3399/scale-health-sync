# Development

## Rust core

Runs on Windows, Linux and macOS:

```sh
cargo test -p scale-core
cargo clippy -p scale-core --all-features --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc -p scale-core --no-deps --all-features
```

## iOS app (macOS with Xcode)

```sh
brew install xcodegen
export BUNDLE_ID=com.example.scalehealthsync DEVELOPMENT_TEAM=YOURTEAMID
scripts/build-xcframework.sh      # Rust → ios/Generated/ (XCFramework + Swift bindings)
cd ios && xcodegen generate       # creates ScaleHealthSync.xcodeproj
open ScaleHealthSync.xcodeproj
```

`project.yml` reads `BUNDLE_ID` and `DEVELOPMENT_TEAM` from the environment. HealthKit and Bluetooth need a real iPhone; the simulator only builds. The simulator build is arm64-only (Apple-silicon Macs).

## Test coverage

Tests sit at the end of each file in `crates/scale-core/src/` (`#[cfg(test)]`).

| File | Covers |
|---|---|
| `parse.rs` | Real BF500/openScale captures, imperial units, all optional fields, "Measurement Unsuccessful" (0xFFFF), calendar edge cases, truncated or junk packets (no panic) |
| `measurement.rs` | Merging weight and composition, several stored readings in a row, identical sync ID for re-sent readings, reading without analysis, other user, mismatching time stamp |
| `session.rs` | First registration, known slot, rejected consent, full slots, duplicate or late responses, timeouts, disconnect with a pending reading, clamped profile values |
| `commands.rs` | Byte layout of every write command |

## Adding a scale

Add a session type next to `Bf500Session` in `session.rs` that reuses the parsers and the `Assembler`, plus its vendor UUIDs in `gatt.rs`, and expose it through `ffi.rs`.
