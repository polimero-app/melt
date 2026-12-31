# Android (experimental)

Last-updated: 2026-12-31

Melt builds a native `arm64-v8a` debug APK for sideloading onto a Galaxy Tab
S10 Ultra. It reuses the Vue UI, Tauri IPC, and Rust printer drivers. Phases 2
to 5 of the port are in: the APK stores profiles and secrets privately,
monitors printers on the local network while it is on screen, keeps a
private file library, shows cameras, and posts notifications while it is
open. Still missing:

- Android IPC accepts only the commands on an allowlist (`MOBILE_COMMANDS`
  in `app.rs`): profiles, status, printer controls, printer files, the
  file library, cameras, smart plugs, discovery, firmware checks, and
  uploads from the library (`printer_file_upload` only reads files inside
  it).
  Everything else is
  refused with `unsupportedOnAndroid`. `app_info` reports the matching
  `features`, and the interface hides slicers and the library folder
  picker. Printers are added by address.
- Android Back closes the topmost dialog, menu, or panel, and otherwise
  moves Melt to the background (`leave_app`) instead of finishing it.
- The printer monitor, smart plug poller, discovery (presence) scan, and
  firmware checks run on Android only while Melt has network access; a
  firmware check that falls due in the background waits for Melt to return.
- System notifications need Android's notification permission, asked for in
  Configuration. They only arrive while Melt is on screen, because nothing
  monitors printers in the background; there are no screen-off alerts.
  In-app alerts and printer controls work without the permission. Once the
  prompt has been refused, the button opens Melt's notification settings.
- Discovery finds Bambu printers on the tablet's own subnet only: they
  announce themselves by broadcast, which does not cross subnets. On another
  subnet, add printers by address.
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
# Vendored OpenSSL looks for aarch64-linux-android-ranlib, which the NDK no longer ships.
export RANLIB_aarch64_linux_android=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib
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

## Storage and secrets

Setup points Melt at Tauri's app-private config directory (on Android, the
app's data root, `/data/user/0/app.polimero.melt`) before anything loads a
profile, and at `app_cache_dir()/thumbnails` for preview thumbnails.
`MELT_CONFIG_DIR` still wins when set.

The `keyring` crate's Android build only keeps secrets in memory, so Android
does not use it. Access codes, TLS fingerprints, and camera and plug
credentials are sealed instead with an AES-256-GCM key that never leaves
Android Keystore (alias `melt-secrets`, Kotlin `SecretBox`). Each secret is
one file under `secrets/`, named by a hash of its service and account, which
also serve as the authenticated data. Files are written atomically with mode
`0600` in a `0700` directory. If the Keystore is unavailable, saving or
reading a secret fails with `keychainFailed`; there is no plaintext or
in-memory fallback.

Android backup and device-to-device transfer are off (`allowBackup="false"`
and `data_extraction_rules.xml`): sealed files are useless without their
Keystore key, which never migrates, and a restored permission flag would stop
Melt from asking for local-network access. A new device starts empty.

## File library

The library is one app-private folder, `Library` in the app's data directory,
and Melt asks for no storage permission. Every library path the interface
sends back is resolved (including `..` and symlinks) and refused unless it is
inside that folder, so listing, navigation, deletion, previews, print checks,
and printing cannot reach anything else. The folder picker is hidden.

- **Import** uses the system document picker. Kotlin copies the picked
  document into a hidden `.staging` file through Android's `ContentResolver`,
  and Rust publishes it under the provider's name only if that is a plain,
  visible file name, numbering it (`cube (2).3mf`, `plate (2).gcode.3mf`)
  rather than replacing a file. Only `content://` documents from other apps
  are accepted, never `file://` or Melt's own providers.
- **Download** from a printer is written to a staging file, checked against
  the expected size, and only then copied to the document picked in the save
  dialog. The save dialog creates that document up front, so a failed or
  cancelled download deletes it again.
- **Export** writing can fail partway (a provider error, a full disk). A new
  document is then deleted; an existing one the user chose to replace gets
  its previous contents back from a copy kept in the library's staging
  folder, so a failed export never leaves a truncated file that looks
  complete. Once an export starts, Kotlin alone cleans up: Rust no longer
  discards the document afterwards. A document that never opened is left
  alone, and an existing one is never deleted: if even the restore fails,
  the copy is published to the library and the error names it. The JVM tests
  for this run with `./gradlew :app:testUniversalDebugUnitTest` from
  `crates/melt-desktop/gen/android`.
- **Send to printer** in a library file's menu copies it to a printer's
  storage without printing, asking before it replaces a file already there.
  A download in progress has a Cancel button next to its progress.
- Cancelled or failed transfers delete their staging file, and anything left
  in `.staging` after a crash is removed at the next start, so a partial file
  never appears in the library. If Melt is killed mid-download, the empty
  document from the save dialog stays behind.
- Opening the system picker puts Melt in the background, so its printer
  connections drop and reconnect when the picker closes.
- Temporary files go to the app's cache folder; the system temp folder is not
  writable by apps.

## Cameras

Built-in printer cameras and added Tapo cameras play in the WebView. Melt
tries WebRTC first, then H.264 through WebCodecs, then MJPEG, as on desktop.
The WebView may use plain HTTP only for `127.0.0.1`, Melt's own camera proxy
(`res/xml/network_security_config.xml`); every other cleartext load is
refused, in debug builds too.

- When Melt loses network access (background, screen off, or permission
  revoked), every camera viewer and its camera connection is closed. The
  interface starts the camera again once access returns, not merely when the
  page becomes visible again.
- Snapshots are saved through the system save dialog, written privately
  first, like downloads.
- The WebRTC answer offers host candidates on the LAN as well as loopback, as
  on desktop. Media needs the ICE credentials and DTLS fingerprint exchanged
  over IPC.

## Local network and lifecycle

The manifest declares `INTERNET`, `ACCESS_NETWORK_STATE`, and Android 17's
`ACCESS_LOCAL_NETWORK`. Below SDK 37 the permission counts as granted.

`MainActivity` reports to Rust whether the app is visible (between `onStart`
and `onStop`) and the permission state, on every start, resume, stop, and
permission result. It asks for the permission on the first resume. Melt uses
the network only while it is visible **and** holds the permission:

- While blocked, the monitor loop idles and IPC refuses every printer command
  with `networkUnavailable`. Local commands still work: listing and removing
  profiles, preferences, the library, and cached readings
  (`OFFLINE_COMMANDS` in `app.rs`).
- Losing access drops every pooled printer session, which ends Bambu MQTT,
  and discards results from the ended session. Readings stay on screen
  marked stale until a new observation succeeds; readings saved by an earlier
  run start stale too.
- Regaining access (resume, grant, or Android reporting the default network
  available again) starts a new session whose first poll skips the UI cache
  and the retry backoff.
- If the permission is missing while Melt is on screen, a banner explains why
  printers do not update. Its button asks again, or opens Melt's system
  settings once Android stops prompting.

These were checked on the tablet (Android 17) against a fake Moonraker:
the prompt on first launch, grant, denial and retry, the settings fallback,
revocation, background and resume (including rapid repeats), screen lock,
and Wi-Fi recovery. No requests went out before permission, while it was
denied, while backgrounded, or while locked, and a single polling loop ran
throughout.

A self-signed HTTPS Moonraker is refused before any request is sent, and is
reached only when the profile opts out with `insecure`.

With two Bambu printers on the LAN, each profile held one MQTT connection.
Backgrounding closed both and none reopened while hidden; resuming, even four
times in quick succession, reopened exactly two. After Wi-Fi was off for 15
seconds, both were live again about 10 seconds after it returned. A profile
pointed at the other printer's address was refused for its whole run and kept
its original pin, connecting again once its address was restored.

## Tablet qualification

Phase 3, on the Galaxy Tab S10 Ultra (Android 17):

| Driver | Device | Result |
| --- | --- | --- |
| Bambu LAN | Two Bambu Lab A1 mini printers on the LAN | Qualified: manual add, live status, lamp on and off, edit, removal, reopen after force-stop without re-entry, and the phase 2 recovery checks |
| Moonraker | Simulated server only | Not qualified: needs a real Klipper printer |

Phase 4 file checks, against an A1 mini: a sliced `.gcode.3mf` imported from
Downloads (byte-identical) and a `.gcode` from device storage, a duplicate
import, CPU previews, the print panel with its plate picker, printer files
listed and downloaded through the save dialog (7.4 MB and 6.8 MB, sizes
matching), a download cancelled at 1.2 MB, and one killed mid-transfer. Crafted
paths outside the library and `file://` or Melt-owned URIs were refused.
Starting a print from the tablet was not part of the checks.

Phase 5 checks: an A1 mini's built-in camera played over MJPEG, and an H.264
RTSP camera (a GStreamer test server with Digest auth, standing in for the
offline Tapo C510W) over WebRTC and WebCodecs. Both kept playing through
rotation, returned within seconds of resuming from the background (their
connections closed while in it), and WebRTC video resumed within about five
seconds of the camera itself restarting. Snapshots saved through the save
dialog were valid JPEGs. Later, the real Tapo C510W (H.264 Main, 2304×1296)
played over WebRTC, closed its RTSP connection in the background and
reopened it on resume, and gave a JPEG snapshot. Notifications: the permission prompt, a system
notification when a printer disconnected, no system notification but an
in-app alert after revoking the permission, printer controls still usable,
and the path to Android settings after a permanent refusal. Discovery,
with the tablet on the printers' subnet: every scan found both A1 minis with
their model and serial, without a Wi-Fi multicast lock; the background scan
ran only while Melt was on screen. From another subnet a scan finds nothing,
as on desktop. Firmware checks read alaska's installed versions over MQTT
and fetched Bambu's public catalogue over HTTPS, verified by the Android
certificate store through `rustls-platform-verifier`.
Dakota (an H2C, added from the tablet with the same TLS pin as on
desktop) streams over WebRTC at 1680×1080 once High-profile cameras match
Android's plain High offer. An upload of a library file to alaska's storage arrived intact; a source
outside the library was refused before anything reached the printer.

Smart plugs: a Tapo P110 added on the tablet showed its relay and power
draw, switched on (13 W) and back off by touch, and was read every second
while Melt was on screen, with no traffic in the background.

The interface was checked in landscape and portrait, including rotating while
editing a profile (the draft survives, the activity is not recreated), the
soft keyboard (the focused field stays visible), scrolling, dialogs, and
Android Back. On touchscreens, controls are at least 48 dp. In split-screen
beside Settings, Melt reflows at half width and keeps monitoring while the
other app has focus, because it counts as visible.
