# Build from source

Needs a stable Rust toolchain and a C linker.

```sh
cargo build --release          # corrode and corrode-view for this machine
cargo test --workspace          # render tests need a graphics adapter
scripts/build-web.sh           # browser viewer, into dist/web
scripts/build-js.sh            # JavaScript library, into dist/js
```

The Android APK is built with [cargo-apk](https://crates.io/crates/cargo-apk)
and needs the Android SDK and NDK:

```sh
cargo apk build -p corrode-view --lib
```
