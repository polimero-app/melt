# Screenshots

Last-updated: 2026-12-31

Twenty-four captures of the current production Vue interface, including the
**Printers** label, **Cameras** view, **Camera feed** selector, playback badges,
camera settings, large file preview, **Smart plugs** (list, settings, power-off
confirmation and the offline printer view with plug controls) and a printer
whose last job failed (control view and print dialog), plus the Android
banner shown while the local-network permission is missing and the Printers,
control, file library, and Configuration views as Android shows them.

These screenshots use sanitized sample printer/camera status, filenames,
documentation-network addresses and illustrated media. The camera scene is
explicitly labeled as simulated; its H.264 frames pass through the real
WebCodecs player before capture. The images illustrate the UI and do not
establish live hardware, firmware availability or native-OS qualification.
See [desktop usage](desktop.md) and [IP cameras](ip-cameras.md) for behavior.

Capture settings: dark theme, English, UTC, 1600×1100 CSS viewport at 2× pixel
scale. The plate dialog uses a viewport PNG. Other views use full-page PNGs.
Native title bars and browser chrome are excluded.
[The capture manifest](../screenshots/capture-manifest.json) records the source
commit/hash, sample fixture hash, actual capture time, fixed scenario time,
image dimensions and checksums.

## Printers

Fleet overview: total, online, and printing counts, plus per-printer status,
model, host, and quick actions.

![Current Printers view with three sample profiles, fleet counts and Open control actions](../screenshots/manage-printers.png)

## Configuration

Notifications including the optional AMS drying alert, firmware sources,
registered slicer applications, material presets, appearance, and version/license information.

![Configuration view with notifications, firmware sources, and slicers](../screenshots/configuration.png)

## File library

Browsing a directory of model files with size and modified date, ready to
organize, slice, or print.

![Current File library view with sample STL, XYZ point-cloud, FreeCAD, Fusion, BGCode, GLB, Blender and SolidWorks thumbnails, folder navigation, sorting and search](../screenshots/file-library.png)

## File preview

The large preview dialog keeps the file's metadata and print/slicer/delete
actions together. This capture uses an illustrated sample model preview.

![File preview dialog showing the cable organizer sample and file actions](../screenshots/file-preview.png)

## Firmware & software

Per-printer comparison of installed module versions against printer-advertised,
device-catalogue, and public-stable evidence. Module serial numbers are
masked until revealed with the eye toggle.

The assessment distinguishes a newer public stable release from an update
confirmed by the printer; a public release is not an actual release offer.

![Firmware and software comparison view for a single printer](../screenshots/firmware-software.png)

## Printer control — idle

Camera, current job, temperatures, fans, lights, motion controls, printer
files, and AMS/material systems for an idle printer.

The camera card includes the built-in/external feed picker and the H.264
playback badge. The sample also shows active AMS HT drying telemetry.

The idle H2C shows the active right nozzle, its temperature and the 170 °C
minimum for filament movement. Air duct mode and the air filter sit below
Lights. The mounted hotends appear beside six numbered rack slots, with
separate indications for empty slots and an unidentified hotend.

![Printer control view for an idle printer](../screenshots/printer-control-idle.png)

## Print plate selection

The printer file dialog shows a slicer-provided name beside the plate
number. The second sample plate has no custom name. This fixed dialog
uses the viewport capture to preserve the scrolled file list behind it.

![Plate selector with Plate 1 · Cable guides](../screenshots/print-plate.png)

## Printer control — printing

The same control view mid-print, with job progress, layer count, time
remaining, and live AMS slot assignments. The selected nozzle, air duct mode
and rack position stay visible while their controls are locked.

The job is the sample Cable organizer, plate 1 of 2. Busy-state explanations
remain visible above locked temperatures and motion controls.

![Printer control view for a printer actively printing](../screenshots/printer-control-printing.png)

## Printer control — preparing

A job that has just started: the progress bar shows preparation instead of
layers, and the stage reported by the printer replaces the generic state.
The sample reports Bambu stage 74, heatbed surface foreign-object detection.

![Printer control view for a printer preparing a print, with the current preparation stage](../screenshots/printer-control-preparing.png)

## Printer control — compact window

The control view at a 1280 px window: printer tabs stay in the header, and a
printer that reports only a read-only chamber reading (such as the A1 mini)
omits the chamber row. Like the A1 mini, it has a single extruder, no air
duct and no hotend rack. The nozzle is at 205 °C, so the two 10 mm filament
actions are available. The sample also shows an empty AMS slot as a dashed
outline.

![Printer control view in a 1280 px wide window](../screenshots/printer-control-compact.png)

## Cameras

Independent camera profiles, linked printers, per-viewer High/Low quality,
and the active H.264 playback badge.

![Cameras view showing two sample Tapo profiles and a decoded H.264 sample feed](../screenshots/cameras.png)

## Camera settings

Editing an existing profile shows the connection details, a blank password
field that retains the saved password, and the linked-printer checkboxes.
The sample contains no camera password or real credentials.

![Edit camera side panel with sample connection settings and linked printers](../screenshots/camera-settings.png)

## Printer control — offline

An unreachable printer keeps its smart plug controls so power can be restored.

![Offline printer view with the attached smart plug controls](../screenshots/printer-control-offline.png)

## Printer control — after a failed job

A failed job leaves the printer in its error state, with the fault shown above
the camera. Temperature targets, presets, motion and the print action in the
printer files table stay available so the next job can be prepared. Extruder
selection, filament movement and rack controls remain locked in this state.

![Printer control view for a printer whose last job failed, with its controls available](../screenshots/printer-control-failed-job.png)

## Print target — after a failed job

The library's print dialog lists that printer as a normal target. A printer
already printing is marked busy and cannot take another job.

![Print dialog listing three printers: the one whose last job failed is a target, the one printing is busy](../screenshots/print-target-failed-job.png)

## Send to printer

**Send to printer** in a library file's menu copies the file to a printer's
storage without starting a job, so the panel has no plate or job name. A
file already on the printer asks before it is replaced.

![Send to printer panel listing three printers, each with a Send button](../screenshots/send-to-printer.png)

## Smart plugs

Sample plugs cover relay on with power, relay off, unreachable (last known
state shown as stale), sign-in failed and unattached plugs.

![Smart plugs view with four sample plugs in different states](../screenshots/smart-plugs.png)

## Smart plug settings

Editing keeps the password blank (the saved one is retained) and shows the
attached printers and cameras.

![Edit smart plug side panel](../screenshots/smart-plug-settings.png)

## Smart plug power-off confirmation

Turning off lists the printers and cameras that lose power and their activity.
The capture never confirms; it asserts no switch command was sent.

![Turn off confirmation naming affected printers and cameras](../screenshots/smart-plug-power-off.png)

## Android — local network permission

On Android 17, Melt needs the local-network permission to reach printers.
Until it is granted, saved printers stay listed but do not update, printer
commands are refused, and this banner asks for the permission again (or opens
Melt's system settings once Android stops prompting). Desktop never shows it.

![Printers view with a banner explaining that local network access is off](../screenshots/android-network-permission.png)

## Android — printers and control

Android offers everything desktop does except slicers. The file library is
one private folder, so it has no folder picker.

![Printers view on Android with printer discovery](../screenshots/android-printers.png)

![Printer control view on Android with a live camera, smart plugs, and printer files](../screenshots/android-printer-control.png)

![File library on Android without the folder picker](../screenshots/android-file-library.png)

Configuration asks for Android's notification permission and says that
notifications arrive only while Melt is open. Slicers are not offered.

![Configuration on Android asking for notification permission](../screenshots/android-configuration.png)

## Reproducing the captures

Install the UI dependencies as described in [development](development.md).
The screenshot helper additionally needs Python with `playwright` and `Pillow`,
the Playwright Chromium browser, and `ffmpeg` with the `libx264` encoder.

```sh
python3 -m pip install playwright Pillow
python3 -m playwright install chromium
make screenshots
```

`make screenshots` builds the current UI and runs
[`scripts/capture_screenshots.py`](../scripts/capture_screenshots.py).
The helper serves `ui/dist` on an ephemeral loopback port, supplies only the
checked-in [sample IPC data](../fixtures/screenshots/state.json), blocks
external browser requests and refuses unsupported backend actions. It never
opens a printer connection, reads user configuration or accesses a keychain.
WebRTC is unavailable in this capture environment; the actual WebCodecs path
is attempted and MJPEG remains its fallback. Before capturing, it checks
navigation across all six views, retained file search, shared theme/locale
changes and camera teardown when leaving the Cameras view. After capturing
the controls, the fixture bridge records simulated commands for the air
duct, extruder and rack. The helper checks the drying notification toggle
and named plate selection. It checks that cancelling a rack move sends no
command, that air duct controls appear without fan readings, and that an
unknown active nozzle prevents filament movement.

To review files before replacing the repository images:

```sh
make ui-build
python3 scripts/capture_screenshots.py --output /tmp/melt-screenshots
```

The script fails if any `View` in `ui/src/app-types.ts` has no scenario, or
if the UI calls an IPC command the fixture bridge does not implement.

For renderer qualification, `--preview-bench /path/to/benchmark-output` replaces
three library previews with actual PNGs from the Rust `preview_bench` example.
The fixture's `previewBenchCases` maps the STL card to the reference cube, the
XYZ card to the reference point cloud, and the GLB card to the reference sphere.
These substitutions compare renderer appearance under the same sanitized file
labels; they do not test decoding those fixture filenames. Other previews and
camera media remain illustrated. The capture manifest records the benchmark
report hash, adapter, actual renderer of each saved first-sample image, and PNG
hashes. Use `--renderer gpu --require-hardware` when generating GPU evidence;
automatic mode may save a CPU image during background warmup.

Visually inspect every view, check the recorded playback, and retain the
manifest alongside the images. Rebuild and recapture whenever UI source or
dependencies change.

## Required UI PR evidence

Every PR that changes visible UI must include freshly captured **Before**
and **After** images in its description. This includes changes to layout,
styling, text, assets, and interactive states, regardless of which source
files implement the change. Changes with no visible UI effect are exempt.
Agents must follow this procedure as required by [AGENTS.md](../AGENTS.md).

1. Identify the affected views and states. Use the existing capture helper
   and sanitized fixtures; extend its scenarios if they do not exercise the
   change. Never use real printer/camera data or credentials.
2. Capture **Before** from the merge-base of the PR head and its actual
   target branch, in a separate disposable checkout. Do not reset or switch
   the working checkout or reuse its `ui/dist`. Install the prerequisites
   above, then run from the baseline checkout:

   ```sh
   make ui-install ui-build
   python3 scripts/capture_screenshots.py --output /tmp/melt-pr-before
   ```

3. Capture **After** from the checkout containing the final changes:

   ```sh
   make ui-install ui-build
   python3 scripts/capture_screenshots.py --output /tmp/melt-pr-after
   ```

   Use unique output directories outside both checkouts for each PR. Keep
   the fixture scenario, viewport, theme, locale, and browser version
   consistent between captures. For a new view, capture its predecessor or
   entry point as the baseline and explain that no direct equivalent existed.
4. Inspect the relevant image pairs to confirm they show the intended change
   without unexpected errors or layout regressions. Keep each
   `capture-manifest.json` with its images and record the baseline commit and
   after source commit/hash in the PR description. Recapture after any
   subsequent edits that affect the visible UI.
5. Upload the relevant PNGs to GitHub using the agent's available attachment
   support and embed the returned image URLs under **Before** and **After**
   headings in the PR description, labeled by view/state. Preserve the rest
   of the description. A PR comment, local file path, artifact download link,
   or existing gallery image is not a substitute for these inline images.

If attachment tooling is unavailable, ask the author to drag the PNGs into
the PR description in GitHub's editor. If capture or upload fails, report
the exact blocker and keep the PR in draft until the evidence is attached.
Do not commit comparison images to the repository unless updating the
documentation gallery is part of the requested change.

This is a contribution requirement, not an automated CI gate. The synthetic
browser captures do not replace native desktop or live-hardware checks.
