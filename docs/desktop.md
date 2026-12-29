# Desktop guide

Last-updated: 2026-12-29

Start the packaged `melt` executable without arguments. For a source checkout,
use `make run` after `make ui-install`; it starts the frontend server before
the Tauri process. The main navigation is **Printers**, **Control**,
**Cameras**, **Smart plugs**, **Configuration** and **Files** (the File library view). Historical
plans call Printers “Manage printers”; the [screenshot gallery](screenshots.md)
now captures the current labels with sanitized sample data.

## Printers and Control

**Printers** lists the configured fleet, online/printing counts and per-printer
actions. Add a profile manually or discover Bambu printers, then verify and
save it. Editing can update the connection and profile name. Bambu credentials
and TLS pins are verified and saved through the keychain. Moonraker discovery
is not implemented. New address observations are suggestions requiring an
explicit edit, never automatic endpoint changes.

Printer, camera and smart plug timeout fields accept positive whole-number
durations with `ms`, `s`, `m` or `h` units, such as `1500ms` or `10s`. Format
hints and inline validation appear before saving.

Open **Control** for a printer's job, camera, temperatures, fans, lights,
motion, storage files and AMS inventory. The current job exposes progress,
preparation stage, layers, remaining time, plate metadata and available
thumbnail. Informational HMS events remain diagnostic; actionable errors and
warnings appear as printer alerts.

The app distinguishes connecting, synchronizing, live, recovering and offline
connections from the printer's own idle/printing/paused/error state. A Bambu
job that was cancelled, or that failed and has nothing left to report, leaves
the printer idle. The error state is kept for a job whose print error the
printer still reports; see
[Bambu compatibility](bambu-compatibility.md#mqtt-command-correlation). A
Klipper host that is still starting reads as unknown rather than idle, so no
control is offered until Klipper reports ready. Retained
telemetry keeps its observation timestamp while reconnecting; it is not a
fresh online sample. Local status polls target five-second cycles, with one
worker per configured printer, a three-second background status budget and independent retry
backoff up to one minute. Discovery scans recur every 15 seconds and retain
presence for 60 seconds. Closing the app stops these background workers.

Control availability follows observed inventory, printer state and driver
support. A visible temperature or fan may be telemetry-only. Busy-state notices
explain locked motion/temperature controls. A failed job does not lock them: in
the error state a new print, homing, jogging and temperature targets stay
available, and a printer that is actually faulted refuses them itself. The
library's print dialog offers such a printer as a target instead of labelling
it offline. Firmware authorization and safety
checks run again in Rust; a disabled control cannot be enabled by changing the
frontend. AMS drying controls appear only for a heater-equipped unit whose
printer advertises remote drying. See [Bambu compatibility](bambu-compatibility.md).

On Bambu printers, **Extruder** shows the nozzle temperature and the distance
each action moves filament. On dual-nozzle models, select Left or Right and
wait for the printer to confirm the active side. Retract and Extrude move
10 mm when the printer is idle or paused and the active nozzle is at least
170 °C. The card explains when movement is unavailable.

**Air duct mode** appears whenever the printer reports a duct, even without
fan readings. Mode changes are locked during printing. The air filter switch
appears in Cooling mode on printers that support it.

On printers with a **Hotend rack** such as the H2C, the mounted hotends appear
in the extruder selectors. The six numbered rack slots show stored hotends.
A dashed border marks an empty slot. An unidentified hotend still occupies its
slot. Use **Read all hotends** to refresh the inventory. To move the rack,
choose Row A, Home or Row B and confirm the printer and destination. Rack
controls are locked during a read, while the rack moves or while the printer
is busy.

Print cancellation, destructive actions and print dispatch use confirmation
flows. The dedicated emergency-stop button also asks for confirmation in the
desktop and is disabled without usable status. Once confirmed, its backend
path avoids the ordinary pooled command lock. The CLI's `emergency-stop`
command has no confirmation prompt; the two surfaces differ here.

TLS pin replacement uses the same confirmation dialog, naming the printer and
showing the captured fingerprint for review. Neutral confirmations use the
primary action color; destructive actions retain red.

## Cameras and feed selection

**Cameras** manages independent Tapo profiles, lists linked printers and opens
the selected camera's live view. Add/edit verifies the stream before saving
connection changes; a rename alone can succeed offline. On edit, a blank
password preserves the stored password. Linked printers can select the camera
through **Camera feed** in Control. An external feed remains usable when that
printer is offline.

High/Low quality is per viewer and is not saved. Views of the same external
camera at the same quality share an RTSP upstream, while different qualities
use separate streams. Built-in Bambu views share an owner per physical serial.
Each desktop viewer has its own backend session ID, so stopping one releases
only that subscription. Leaving the view or hiding the window releases camera
resources; returning opens them again. There are no background camera
thumbnail sessions.

H.264 playback tries WebRTC, then WebCodecs, then MJPEG. The badge reports the
active transport: **LIVE · WebRTC**, **LIVE · H.264** or amber **LIVE · MJPEG**.
Classic Bambu JPEG sources use MJPEG. Webview/codec support determines whether
native H.264 is available; Linux can use WebCodecs. See [IP cameras](ip-cameras.md)
for setup and [Wayland notes](../README.md#running-on-linux-wayland).

### Linux WebRTC status

Last reviewed: **2026-10-18**. The upstream tracker,
[tauri-apps/wry#85](https://github.com/tauri-apps/wry/issues/85), remains open.

Wry embeds WebKitGTK on Linux. The
[WebKitGTK 2.54.1 build defaults](https://github.com/WebKit/WebKit/blob/webkitgtk-2.54.1/Source/cmake/OptionsGTK.cmake)
set `ENABLE_WEB_RTC` to `OFF` and `ENABLE_WEB_CODECS` to `ON`. Builds using those
defaults do not expose JavaScript's `RTCPeerConnection`, even though they can
decode H.264 with WebCodecs. Distribution and custom/experimental builds can
differ; availability depends on the installed WebKitGTK build, not just the
Melt or Wry version. This is not a Wayland-only issue: switching to X11 or
XWayland cannot restore an API compiled out of the webview.

For H.264 printers and external cameras, **LIVE · H.264** is therefore an
expected Linux result, not the MJPEG fallback. Rust receives RTSP(S)/RTP and
sends complete H.264 access units through an authenticated loopback stream to
WebCodecs' `VideoDecoder`, which renders to a canvas. Annex-B-to-AVC conversion
changes framing only; there is no JPEG transcoding or H.264 re-encoding.
Decoder hardware selection remains the browser's responsibility. See
[camera transport details](bambu-compatibility.md) for the shared pipeline.

Capture permission handlers and desktop portals concern local camera,
microphone or screen capture; Melt's receive-only camera viewer needs none
of those permissions. Granting them cannot supply a missing
`RTCPeerConnection`. Neither can `GDK_BACKEND`, renderer environment overrides
or an update to the Rust `webrtc` sender crate. `WEBLOCK_USE_PORTAL` is not a
recognized Wry/WebKitGTK setting. Keep renderer troubleshooting separate;
the [Wayland notes](../README.md#running-on-linux-wayland) explain the settings
needed to preserve working WebCodecs playback.

When a WebKitGTK, Wry or distribution update claims to resolve this:

1. Record the distribution, WebKitGTK package version/build and display backend.
   Development hosts can query the version with
   `pkg-config --modversion webkit2gtk-4.1`. Recheck the upstream tracker and
   build configuration for that version; a version number alone is insufficient.
2. Inspect `typeof window.RTCPeerConnection` and `typeof window.VideoDecoder`
   in Melt's embedded webview, not an external browser. An `undefined` peer
   connection API rules out native WebRTC; a present API does not prove H.264
   codec or connection support.
3. Open a real H.264 feed and confirm moving video, the actual playback badge
   and **Configuration → About → Diagnostics**. Record the working transport or
   fallback reason, and confirm fallback playback still works. A connected
   peer or successful Rust build alone does not qualify native video playback.
4. Update this review date, reference version/source and observed platform
   results when support changes. Keep the WebCodecs/MJPEG fallbacks; closing
   the upstream issue alone does not qualify every supported WebKitGTK build.

## Smart plugs

**Smart plugs** manages Tapo P110 profiles: add or edit (the password is
verified before saving, and a blank password on edit keeps the stored one),
link printers and cameras, and remove. Each plug card has a Turn on or Turn
off button for the current relay state (both while it is unknown), the relay
state, current draw in watts, the last observation and connection health. The
same control also appears above a printer's Control view, including its
offline screen, and under an external camera's viewer.
Profiles from older builds without a device identity remain readable; edit
the plug and enter its password again to verify its identity before switching.
Verification does not change power, and a saved identity rejects a different
P110 at the same address.

Off asks for confirmation. The dialog names the plug, every attached printer
(with known printing, paused, heating or drying activity) and every attached
camera, because power is cut immediately. A button never shows a new state
before the device confirms it, and a failed or unconfirmed command keeps the
last observation marked stale. Melt reads each plug every 5 seconds, backing
off per plug up to 60 seconds; authentication failures stop automatic
attempts until the profile changes or you act; **Check status** on a plug
control reads the relay once on demand (for example after enabling Third-Party
Compatibility). Removing a plug warns if its
keychain password could not be deleted. See [smart plugs](smart-plugs.md).

## File library and slicers

The local library starts at the last browsed folder, or Documents/Melt on first
use. Browse directories, search/sort files by name/size/date, add files to the
current folder, and view model cards with file metadata. A directory watcher
refreshes changes made outside Melt. The library is local storage, separate
from the printer's storage file table in Control.

Name, Size and Modified table headers show sort icons; clicking the active
header reverses the order. The library's direction button reverses its selected
sort key. New keys default to A-Z names, largest sizes or newest modifications.

Model previews support STL, OBJ, 3MF, AMF, OFF, PLY, GLB/glTF, Collada,
VRML/X3D, 3DS and supported ZIP contents. XYZ/PTS/ASC, PCD, LAS, E57 and
faceless PLY show sampled point-cloud previews. G-code/GCO and
BGCode show stored PNG/JPEG/QOI thumbnails. UFP, FreeCAD, Fusion and LightBurn
projects show their stored previews when present. Blender, Rhino, SketchUp,
SolidWorks and Inventor files also use stored previews; missing images remain
unavailable. Clicking a
model thumbnail opens a larger static preview with metadata and available
print, slicer and delete actions. A loading indicator covers the larger render;
preview failure does not make the source file unprintable or undownloadable.
Embedded previews are preferred, and bounded software rendering handles models
without them. 3MF geometry includes component/build transforms and Bambu/Orca
references to model parts inside the package; stored PNG/JPEG thumbnails follow
package relationships. See [model previews](model-previews.md) for limits. Preview queues and memory/disk caches avoid repeated work.

Configure enabled slicers under Configuration and open a model with the
selected executable. Melt launches local slicer processes; it is not a slicer.
File actions follow the file type: Print appears only for G-code and 3MF files,
and "Open with" only for formats slicers import (3MF, STL, OBJ, STEP/STP, AMF,
PLY, G-code). Other files, such as images, offer only Delete.
An unsliced model must be sliced before print dispatch. For a sliced 3MF,
the print flow inspects the package, chooses the printer and plate, checks
materials/nozzles and destination, uploads with verification and waits for
observed print start. Printer file downloads expose progress and cancellation
and are finalized only after transfer integrity checks.

The print action in Control's printer files table opens the same dialog for
plate and display-name selection. Each plate keeps its number and shows the
custom name from the slicer when available. It never starts a print on the first click.
Printer-stored 3MFs are downloaded temporarily for read-only inspection. Confirming
starts the existing file on its original printer without uploading it again;
canceling sends no print command.

## Configuration, firmware and diagnostics

**Configuration** contains completion/failure/disconnection notifications,
firmware source opt-in, enabled slicers, temperature presets, theme and language,
plus About/version/license information and diagnostics. Slicer and preset
editing opens a side panel. English and Brazilian Portuguese are supported.
Restoring default temperature presets requires confirmation because it replaces
all presets, including custom ones, and cannot be undone.

Enable **AMS drying complete** under **Configuration → Notifications** to
receive an alert for each unit that finishes drying. It defaults to off.
Melt needs consecutive live readings showing cooling or the last minute of
drying followed by an idle unit with zero time left. A missing reading,
a disconnection or an observed stop can suppress an alert.

The completion notification is sent when a job runs to its end (Bambu
`FINISH`, Klipper `complete`), and the failure notification when a printer
enters the error state. A cancelled job sends neither. A Bambu job that failed
notifies while the printer reports a print error for it; when that error
arrives a report after the failed state, the notification follows with it. See
[Bambu compatibility](bambu-compatibility.md#mqtt-command-correlation).
See [configuration storage](configuration.md) for which choices persist where.

The **Printers** page summarizes total, online and printing counts on one line.
Each printer keeps **Open control** visible; **Firmware** lives in its overflow
menu alongside the other maintenance actions.

**Firmware & software** opens from that **Firmware** menu item. It separates installed,
printer-advertised, device-catalogue and public-stable evidence and leads with
the assessment. Refresh follows the saved source preference; **Also check
Bambu.com** is an explicit one-shot opt-in. No action installs firmware.
Only the requested action shows a spinner; both buttons stay disabled until it
finishes to avoid overlapping refreshes.
See [firmware evidence](firmware-updates.md) for interpretation and caches.

**Configuration → About → Diagnostics** exports printer compatibility,
firmware/capability/transport provenance, authorization, camera-owner and
external-camera stream state, and the most recent playback result and failure
reasons. Reports use local `printer-N` / `camera-N` labels and redact endpoints,
credentials, module serials and full fingerprints. Playback observations remain
available after a viewer closes, for the current app session. Unknown module
values are summarized by type rather than copied. Inspect exported reports
before sharing and keep raw configuration/protocol captures private.
