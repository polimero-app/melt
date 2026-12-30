# Android (experimental)

Last-updated: 2026-12-30

Melt builds a native `arm64-v8a` debug APK for sideloading onto a Galaxy Tab
S10 Ultra. It reuses the Vue UI, Tauri IPC, and Rust printer drivers. This is
phase 1 of the Android port. The APK starts the bundled UI, but it is not
usable for printers yet:

- No background network workers start on Android. Monitoring, firmware,
  presence, and plug pollers wait for a lifecycle controller that gates them
  on foreground state and local-network permission.
- Credentials have no Android Keystore backend yet.
- Slicer commands are not registered over Android IPC.
- Discovery, cameras, file transfer, and system notifications are
  unqualified.
- Model previews render on the CPU. Set `MELT_PREVIEW_RENDERER=gpu` only
  for Vulkan measurements.

## Toolchain

These versions built the APK:

| Component | Version |
| --- | --- |
| Rust (rustup) | 1.101.0, target `aarch64-linux-android` |
| Tauri CLI | 2.13.1 (`cargo install tauri-cli --version 2.13.1 --locked`) |
| Android NDK | 30.0.16248370 |
| JDK | 25 (Android Studio's bundled JBR) |
| Gradle / Android Gradle Plugin / Kotlin | 9.9.2 / 9.5.2 / 2.2.10 |
| compileSdk / targetSdk / minSdk | 37 / 37 / 24 |

Install the NDK and the command-line tools from Android Studio's SDK Manager,
then export:

```sh
export ANDROID_HOME=$HOME/Android/Sdk
export NDK_HOME=$ANDROID_HOME/ndk/30.0.16248370
export JAVA_HOME=/opt/android-studio/jbr
```

## Build and sideload

The Android Studio project under `crates/melt-desktop/gen/android` is
committed. Build from it without running `cargo tauri android init` again:

```sh
make ui-install ui-build
cargo tree --locked -p melt-desktop --target aarch64-linux-android
(cd crates/melt-desktop && cargo tauri android build --debug --apk --target aarch64)
adb install -r crates/melt-desktop/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

The debug APK is about 560 MB because it keeps the native library's debug
symbols. CI's `android` job runs the same build and fails if the build
rewrites any committed file.

## Native pieces

- **OpenSSL** is built from source with the NDK compiler (the openssl crate's
  `vendored` feature), on Android only.
- **HTTPS verification** goes through Android's trust manager via
  `rustls-platform-verifier`. `MainActivity` calls the JNI hook
  `initTls(applicationContext)` before `super.onCreate`, so the hook runs
  before Tauri starts. Gradle pulls the verifier's Kotlin component at the
  version `Cargo.lock` pins for `rustls-platform-verifier-android`. A ProGuard
  rule keeps its classes. Bambu TLS pinning is unchanged.
- **WGPU, OpenH264 and WebRTC** compile and link for Android. They are not
  gated yet.
- **The desktop-only parts** (the `melt-cli` dependency, Tauri's `tray-icon`
  feature, and the CLI entry point) are built for desktop targets only.
