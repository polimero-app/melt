# Bambu compatibility and qualification

Last-updated: 2026-12-29

Undocumented behavior and physical-printer captures follow the
[protocol evidence policy](bambu-protocol-evidence.md). Live observations and
safe probes outrank defaults; unresolved conflicts never become unconditional
model rules.

Secure first contact binds the self-signed leaf certificate's common name to
the configured printer serial before storing its SHA-256 pin. Every later TLS
transport requires that serial identity and the stored pin; a mismatch never
falls back to insecure mode or silently rewrites a profile.

Camera fan-out operates on complete encoded media units. RTSPS sources retain
their original RTP packets for WebRTC and Annex-B access units for WebCodecs;
they enable the software JPEG decoder only while a snapshot or MJPEG consumer
is attached. Classic camera sources expose complete JPEG frames, each checked
for its start-of-image marker. This boundary
permits snapshots and multiple viewers to share one upstream without
transcoding native H.264 viewers.

The shared camera manager keys Bambu sources by the normalized printer serial
and a credential-free connection revision. External Tapo sources use the
immutable camera ID, quality and connection revision in the same manager;
see [IP cameras](ip-cameras.md). Each subscriber mailbox retains only its
newest complete media unit under backpressure. The most recent decoded JPEG is
also retained for snapshots. The first subscriber opens the upstream; dropping
the last subscriber interrupts its socket, and connection changes invalidate
the previous generation.

Desktop MJPEG previews, WebRTC offers, WebCodecs streams, and snapshots all
subscribe through this manager. Native-video subscriptions receive only H.264
access units, while preview subscriptions receive only JPEG frames, so one slow
consumer cannot fill another media type's bounded queue. The WebCodecs bridge
uses an authenticated loopback binary stream rather than base64 IPC messages.
The browser waits for a keyframe, converts its normalized Annex-B NAL units to
length-prefixed AVC, and supplies an AVC decoder configuration record from the
SPS/PPS. This avoids WebKitGTK's rejection of Annex-B input without decoder
configuration. Later keyframe parameter-set changes reconfigure the decoder;
unchanged keyframes do not. This changes framing only, not video encoding.
WebRTC remains the first choice, with WebCodecs next and MJPEG as the final
fallback when native H.264 playback fails.
Each desktop viewer has an independent backend `viewerId`. Stopping a viewer
releases only its subscription, so other viewers of the source keep running.
The desktop releases subscriptions when their Control/Cameras view or the
application window is hidden and reconnects when visible again.

On Linux, WebRTC availability depends on the installed WebKitGTK build;
WebCodecs can render H.264 even when `RTCPeerConnection` is unavailable.
The webview never opens the printer's RTSPS URL directly, so
`WEBKIT_GST_ALLOWED_URI_PROTOCOLS` is not required for Melt's camera viewer.
Authentication and TLS pinning remain in Rust, and the player leaves decoder
hardware selection to the browser.

## Authorization policy

Melt resolves LAN authorization only from explicit live security fields or
future evidence-qualified rules. A proven `signingRequired` mode blocks file
writes, print start/control, motion, thermal, fan, light, and speed commands
before any mutating transport work, resolving live status first when the
client has not yet observed it. Emergency stop is gated only by an already
resolved mode: it must never block on a status exchange or the reusable
session lock, and the printer's own rejection remains its backstop. Read-only
status and diagnostics remain available. Unknown authorization retains
attempt-and-observe behavior.

Signed mutations are deliberately outside Melt's supported security model.
Melt does not accept a signing certificate, private key, CRL, or extracted
vendor application credentials, and it does not fall back to a signing helper.
When live evidence reports `signingRequired`, Developer Mode/LAN-only mode is
the supported path for control; otherwise the printer remains read-only in
Melt. This boundary applies even when another client could sign the same
command.

The community-reported meanings of `print.fun` bit 29 and `print.flag3` bit 4
are retained as inactive, provisional observations. `fun` is a hexadecimal
string and is read as one; firmware that sends it empty or omits it yields no
observation. `flag3` is an integer; ha-bambulab reports bit 4 set while
Developer Mode is off, including on firmware that sends no `fun`. Both
observations are visible for qualification but cannot block a command until
independent physical evidence scopes them to the affected model and module
firmware. Conflicting explicit fields block mutations conservatively and are
surfaced rather than guessed.

The CLI and desktop surface these as distinct actionable errors. Use
`melt printer capabilities <name>` to refresh and inspect the live model,
module firmware, authorization resolution, selected transports, observation
provenance, and active/inactive quirks. Add `--output json` when capturing sanitized
qualification evidence; observed values that could contain endpoints or
credentials remain summarized by type rather than serialized.

## Camera transport selection

Fresh, host-validated `print.ipcam` advertisements outrank qualified quirks,
exact-model defaults, and family hints. Advertised URLs may target only the
configured printer and may not embed credentials. Stale or rejected
advertisements fall through to a non-mutating probe. TLS pin and certificate
identity failures are terminal and never cause a fallback.

An advertised `rtsp_url` of `disable` is a state, not a URL: the printer has
LAN Only Liveview switched off. While that report is fresh, the shared camera
owner opens no camera connection and probes neither transport. The desktop
viewer reports the preview as unavailable, and its compatibility diagnostics
show the advertisement and name the printer setting to enable. One-shot CLI
camera commands do not read the status report; on such a printer they end in
the live-view rejection described below. This follows Bambu Studio's status
parser; the evidence (`mqtt/ipcam-liveview-disabled`) is source-derived and
provisional, not a physical capture.

Only a frame proves the classic transport. Upstream protocol notes report
that a printer completes TLS and takes the auth packet even when it refuses
live view, then answers with a short non-image reply. Opening or probing the
classic transport therefore succeeds only after one JPEG frame arrives within
the caller's deadline, and a later non-JPEG frame is a stream failure that
reconnects instead of reaching viewers. A first answer that is not a JPEG
frame is reported as a live-view rejection naming the LAN Only Liveview
setting; it is never published as a frame, saved as a snapshot, or cached as
the working transport. The reply shape (`camera/classic-liveview-reject`) is
documentation-derived and provisional.

When neither transport opens, a TLS pin or certificate-identity failure is
always the one reported, whichever attempt it came from. Otherwise the failure
that explains more is reported. A port-6000 file service is reported to reject
the classic handshake whatever the access code is, so an access code that the
RTSPS server refused is reported as a camera authentication failure, never as
that rejection. The rejection in turn outlives a port that did not answer,
such as RTSPS on a classic-only printer. Upstream notes and clients describe a
printer with live view switched off as closing port 322, or read an RTSP 404,
454 or 503 as that state; none describes it refusing credentials. This is
unverified on a physical printer.

P1P, P1S, A1, A1 mini and A2L default to the classic TLS-MJPEG transport.
Bambu Studio's per-model profiles (`C11`, `C12`, `N1`, `N2S`, `N9`) set
`print.ipcam.liveview.local` to `local` in their base block and no later
firmware block changes it, which settles at source level the earlier
disagreement between community implementations about P1S. This is an
exact-model default resting on source-derived, provisional evidence
(`camera/classic-liveview-profiles`); no firmware line is physically
qualified. A fresh advertisement still outranks it, and when the default
transport cannot be opened the camera owner probes RTSPS within the caller's
deadline and caches whichever transport worked. One-shot CLI camera commands
open only the default transport for these models, and `camera stream --format
h264` refuses them without contacting the printer. The two P1S registry
entries remain visible as diagnostic-only: the port-6000 report is expired
because the default supersedes it, and the RTSPS report is contradicted.

The WebRTC adapter contains an arrival-clock RTP repair path, but it is enabled
only by an applicable qualified firmware quirk. It assigns one 90 kHz timestamp
to every packet in an access unit, preserves valid source deltas and wraparound,
and repairs frozen or regressing values from monotonic arrival time. The current
P2S report remains provisional, so production streams do not activate this path.

## MQTT command correlation

Command acknowledgements are matched by MQTT document section, command name,
and sequence ID together. Unsolicited full or delta status remains eligible to
update telemetry and to prove a requested state transition, but cannot
acknowledge an unrelated command. Full `pushall` status owns an independent
sequence namespace. Locally generated sequence IDs remain positive and within
the signed 32-bit range, including after wrap, to avoid exposing future
AMS-facing commands to known unsafe oversized identifiers.

Print start requires a correlated acknowledgement and `RUNNING` or
`PRINTING`. `PREPARE` and `SLICING` keep the printer busy while Melt watches
for a refusal. A return to `FAILED`, `IDLE` or `FINISH` during preparation
ends the wait. Only status refreshes are retried. The CLI's `skip-object`
command sends `skip_objects` with one numeric ID in `obj_list` and waits
for both the acknowledgement and the ID in `s_obj`.

Detailed status also preserves every nonzero HMS tuple with its raw
`AAAA-BBBB-SSSS-CCCC` identifier, firmware severity, normalized description,
and alert disposition. Error and warning events remain printer alerts; unknown
notification-severity events remain diagnostic-only. The known MQTT command
verification event and slot-scoped AMS auto-refill progress/completion events
are diagnostic-only regardless of their encoded severity, so they cannot
create false print-fault notifications. So is any event the catalogue lists
with blank text for the printer's model (see
[offline descriptions](#offline-hms-and-print-error-descriptions)). The
generic error for an `error` state that nothing explains is kept as a fallback.
The Bambu parser no longer produces such a state: it reports `error` only
together with the print error that explains it.

A job that did not complete, whether it failed or the user stopped it, rests in
`gcode_state: FAILED` until the next job starts. Melt reads that as `error`
only while the printer still reports a print error for the job, in
`print_error` or, once that is back to zero, in `fail_reason`. The error is
then listed. A user-cancel code, `0x0300400C` ("The task was canceled.") or
`0x0500400E` ("Printing was cancelled."), says how the job ended and is never
listed, and an internal code stays hidden. A `FAILED` report with nothing else
to report reads as `idle` with no error entry: the job is over and the printer
needs no attention. That is where a P1 sample rests, with `print_error` 0 and
no `fail_reason` field, and where upstream projects report P1 and A1 printers
settle a few seconds after a stop. HMS alerts are listed independently of the
job, as for any idle printer. A stop command is confirmed when the printer
leaves the job for `IDLE`, `FINISH` or `FAILED`, with or without a code.

The print error can arrive one report after `FAILED`. Such a failure reads
`idle` for that report and `error` from the next, and the desktop's failure
notification follows the error. A job that ends in `FAILED` without the
printer ever reporting an error for it raises none. This rests on
source-derived, provisional
[evidence](bambu-protocol-evidence.md#checked-in-evidence).

## Print preparation stages

Bambu stage codes 0–77 are mapped to stable identifiers and localized in the
desktop, following Bambu Studio's stage table (source evidence
`print-stage-names-source`). Code 50 is `adjusting_heatbed_temperature`
(previously `cooling_heatbed`) and code 74 is
`detecting_heatbed_surface_foreign_objects` (previously the generic
`preparing`). Codes absent from that table stay unmapped, including 82, which
ha-bambulab reports as heatbed stabilization on the H3C. The raw `stageCode`
is retained in detailed status for future firmware values. A stage is
displayed only while printing or paused, because some idle firmware continues
to report stage 0. Unknown active codes render as the conservative `Preparing`
label rather than an invented operation; idle sentinels -1 and 255 are
omitted.

## Temperature, fan, and light inventory

For an identified H3C or P3C, a unique mounted tool in
`device.nozzle.info` with live ID 0 and a valid rack address supplies the
current and target temperatures. Without that evidence Melt falls back to
the extruder or flat telemetry. A parked tool can keep reporting its own
cooldown through the extruder after a swap.

Detailed status exposes a `controls` inventory alongside the legacy portable
`temperatures`, `fans`, and `lights` fields. Inventory keys are stable command
identifiers; each entry carries its observed value, semantic kind, operating
mode where applicable, bounds when reported, and a per-item `controllable`
flag. The desktop renders every observed entry, but only shows an actuator when
that item is controllable. Read-only chamber temperature, automatic fans,
hotend/mainboard fan telemetry, and unknown lights therefore remain visible
without implying that Melt can command them. On H2-class printers, an
`off` airduct entry for Parts, Aux, or Exhaust is a user-adjustable switch state,
so those controls remain commandable just as they are in Bambu Studio.
Likewise, the H2 device-tree chamber controller (`device.ctc`) establishes a
writable chamber-temperature path when the legacy edit-support flag is absent;
an explicitly false support flag is still honored.

Printers without a chamber temperature sensor still publish a fixed filler in
`chamber_temper` (5 on an idle A1). Melt omits the chamber reading and its
inventory entry where Bambu Studio would not display one:
`support_chamber_temp_display` when stated, otherwise `support_chamber`.
Reports do not carry these keys, so they come from the
[exact-model defaults](#exact-model-capability-defaults) of the P1P, P1S, A1,
A1 mini and A2L. A key the printer states itself wins, and every other model,
including an unidentified one, keeps reporting what it sends.

Names follow Bambu Studio terminology: Nozzle (or Left Nozzle and Right
Nozzle), Bed, Chamber; Parts, Aux, Hotend, Exhaust, MC Board, and Heat; and one
logical Lamp. `chamber_light` and `chamber_light2` are combined into Lamp and
are switched together. Other reported nodes, including Work Light, remain
separate telemetry unless live data establishes a supported control path.

Legacy fan commands retain their M106 routing. Printers reporting the device
airduct schema use `set_fan` with the reported fan index and a whole-percent
speed (0–100), the unit Bambu Studio sends; Studio itself only sends multiples
of ten. Airduct reports are read as Studio reads them: a part's speed is the
low eight bits of `state` in whole percent, and `range` packs the minimum in
its low 16 bits and the maximum in its high 16 bits. The remaining bits of
`state` are not interpreted. Dual-nozzle printers use `set_nozzle_temp` with
Bambu's right/left extruder indices. Before any thermal, fan, or light
mutation, Melt refreshes status and rejects missing or telemetry-only
inventory entries.

A temperature target is checked against the inventory entry it addresses. That
entry's range, reported by the printer or supplied by an exact-model default,
is the limit whether it is tighter or wider than Melt's fixed caps. The caps
(300 °C nozzle, 120 °C bed and chamber) apply only when the entry has no
range. A target of zero switches the heater off and is always allowed for a
controllable entry, even when the range starts above zero, as in Bambu Studio.
Melt carries no per-model limit table beyond the seeded defaults below.

The portable `temperatures.nozzle` reading follows the nozzle in use. When a
report lists more than one extruder, it is the `device.extruder.info` entry
selected by the extruder ID in `state` bits 4–7, the same selection as the
[active filament path](#active-filament-path), because dual-nozzle firmware
keeps publishing a flat `nozzle_temper` pair that does not track the active
nozzle. Single-extruder and legacy reports keep the flat pair and read the
device tree only when it is absent; the flat pair is also kept when the active
extruder cannot be decided. Per-nozzle inventory entries are unaffected. This
source-derived rule remains provisional hardware evidence.

Legacy firmware may publish zero-valued Aux and Exhaust speed slots on models
without that hardware. Matching Bambu Studio, Melt includes those items in
the control inventory only when `support_aux_fan` or `support_chamber_fan`
confirms them. Heatbreak/Hotend speed remains visible as telemetry because it is
a real reported fan even though the legacy protocol does not expose a control.

Toolhead controls follow Bambu Studio. `select_extruder` switches between the
right (0) and left (1) extruder; the active one is `device.extruder.state`
bits 4-7. Extrude and retract move ±10 mm only when the active nozzle reads at
least 170 °C: printers reporting `cfg`, `fun`, `aux` and `stat` use
`set_extrusion_length`, others receive `M83` / `G0 E±10 F900`. `set_airduct`
switches mode (submode -1) or toggles the filter (submode 1/0, shown when
`fun` bit 46 is set); Exhaust is never offered and O-series models list only
Cooling and Heating. The H2C rack (`fun` bit 60 or `device.holder`) uses
`nozzle_holder_ctrl` actions 0/1/2 for Home/Row A/Row B and
`holder_nozzle_refresh` with id 255 to read every hotend. Hotend serial and
firmware details come from `get_version` and are not shown.

## Offline HMS and print-error descriptions

The bundled ha-bambulab catalogue supplies English and Brazilian Portuguese HMS
and print-error text without a network lookup. Model-specific variants take
priority over generic descriptions regardless of source iteration order.
Missing translations fall back to the English message; codes absent from the
catalogue retain Melt's explicit generic explanation and raw identifier.
Existing named explanations, severity and alert/diagnostic classification
remain unchanged, including command-verification and AMS-refill
notifications. The desktop accepts the API's existing snake-case error
identifiers as well as retained camel-case payloads.

A code the catalogue lists with blank text for the printer's model (or, with no
model-specific entry, generically) is vendor-internal: Bambu Studio hides it
and leaves it out of its error count. Melt does the same whatever the encoded
severity. Such an HMS event stays in detailed status with its raw identifier
but is diagnostic-only. Such a print error is not listed and does not make a
failed job read as `error`.

The print error is `print.print_error`, the field Bambu Studio displays.
Firmware that also publishes `mc_print_error_code` keeps it at `"0"`, so that
field is consulted only when `print_error` is zero or absent and a zero in it
never hides a reported `print_error`.

Official model-specific wiki paths are preferred to the existing HMS search
link when supplied by the pinned catalogue. These links open only when the
operator follows them; status parsing remains offline.

To update, set the pinned ha-bambulab revision in
`scripts/update_bambu_errors.py` and in the source URL of
`crates/melt-core/data/bambu-errors.LICENSE`, run
`python scripts/update_bambu_errors.py`, and review the generated model
variants and the notice.
Every model tag in the catalogue must resolve through the model identity
table; a unit test fails on a tag without a row, because that model would
silently receive the generic text. The H3C and P3C variants select text only
and qualify nothing about those printers.
`python scripts/update_bambu_errors.py --check` verifies a byte-identical regeneration.
The notice is also embedded in the generated catalogue shipped in the binary.
Neither flattened Bambu Bar tables nor vendor application code are copied.

## Exact-model capability defaults

The verified P2S baseline (`resources/printers/N7.json`, Bambu Studio revision
`79df7ae309be398ed30c9f397c13c9911c2edc57`, profile `00.00.00.00`) supplies
otherwise absent nozzle/bed bounds, auxiliary/exhaust fan support, AMS humidity,
bed-leveling mode, flow calibration, timelapse and send-to-storage capabilities.
The baseline is exact-model source evidence, not a claim that these are MQTT
wire fields. The P1P, P1S, A1, A1 mini and A2L carry only the chamber keys of
their profiles (`C11`, `C12`, `N1`, `N2S`, `N9`) at Bambu Studio revision
`2273faba1db5df289d62bb06884547c632bb9768`: `support_chamber` is false for all
but the P1S, whose profile sets `support_chamber_temp_display` to false
instead. No firmware-versioned section of those profiles overrides the keys.
Other models remain unseeded rather than inheriting family-wide assumptions.
Additional firmware-versioned profiles need their own review.

`modelDefaults` in runtime capabilities and exported diagnostics records the
source, revision, profile version and values separately from timestamped live
observations. Live values, including false, and retained live observations
outrank defaults even after identity is re-resolved. Status controls and command
confirmation use the same effective inventory; raw MQTT snapshots,
authorization, transport negotiation and delta merging are unchanged.

## AMS humidity

AMS humidity has two independent quantities. `humidityPercent` comes only from
the reported `humidity_raw` relative-humidity percentage; finite values from
0 through 100 are accepted, including fractional readings and zero.
`humidityIndex` is a presentation scale from 1 (dry) to 5 (wet), reversing the
printer's ordinal `humidity` field. The CLI and desktop prefer the measured
percentage and otherwise label the ordinal scale explicitly. An ordinal index
is never converted to an invented percentage or percentage range; the legacy
optional `humidityRange` field is no longer populated.

The AMS Lite has no humidity sensor. A unit whose `info` word names type 2
(AMS Lite) or 5 (the A2L's mixed AMS Lite) in bits 0–3 publishes the driest
ordinal level with a raw value of 0 as filler, so Melt reports neither
quantity for it. A unit that does not report `info` keeps its values.

Reports carry no unit type string. `kind` is derived from the same `info`
bits using Bambu Studio's product names: `AMS` (1), `AMS Lite` (2 and 5),
`AMS 2 Pro` (3) and `AMS HT` (4), plus `AMS 3H` (6) and `AMS 3P` (7).
Other or unreported types stay unnamed. External holders keep `external`.

The source-derived P2S fixture identifies OTA `01.01.00.00` and is provisional
evidence, not a new physical-printer qualification.

## Sliced package metadata

Plates are found from the archive's `Metadata/plate_N.gcode` and
`Metadata/plate_N.png` entries. Each plate's estimated time, weight and
filament requirements come from `Metadata/slice_info.config`, where Bambu
Studio writes them: one `<plate>` per sliced plate with `index`, `prediction`
(seconds), `weight` (grams) and `filament_maps` metadata, and one `<filament>`
per filament the plate uses (`src/libslic3r/Format/bbs_3mf.cpp`, Bambu Studio
revision `2273faba1db5df289d62bb06884547c632bb9768`). `Metadata/plate_N.json`
holds bounding boxes and is not read.

A filament `id` starts at 1 and names a project filament, so a plate may list
only filaments 1 and 3 of 3; a requirement's `index` is that number minus one.
`filament_maps` has one entry per project filament and gives
`projectFilamentCount`, capped at Bambu Studio's limit of 32. Malformed XML, or
a filament whose `id` is missing, repeated or outside 1–32, rejects the package
as invalid metadata. An optional `plater_name` in `Metadata/model_settings.config`
is matched by `plater_id`. Unusable labels leave numbered plates intact.
Preflight lists object names and numeric `identify_id` values from slice
metadata. No nozzle assignment is taken from the package. This is source-derived evidence; OrcaSlicer output
has not been compared.

## Physical AMS presence and print preflight

`present` is an optional per-tray physical-presence flag read from
`tray_exist_bits`, independently of retained filament identity, colour,
remaining quantity and firmware-variant `state`. Missing or malformed masks
and unsupported layouts remain unknown, not empty. The evidenced layouts
are ordinary units 0–3 with slots 0–3, HT units 128–152 with slot 0,
explicit type-5 mixed AMS Lite reports, and the type-6 AMS 3H and type-7
AMS 3P rack units. HT occupancy starts at bit 16 rather than bit 128; mixed
Lite slots start at bit 24. AMS 3H slots 0–8 start at bit 28 and AMS 3P
slots 0–6 at bit 37, whatever the unit id, and their canonical tray indices
are the same numbers. External holders have no internal occupancy bit.

The rack AMS ranges are source-derived from Bambu Studio revision
`2273faba1db5df289d62bb06884547c632bb9768`. For incremental updates to an identified rack, a
partial tray list replaces the named slots and preserves their siblings.
Empty lists clear inventory. A full report replaces the entire baseline.

On a single identified rack a loaded bypass input 247–253 can supply
monitoring data for slot `255 - input` when that slot has no physical
spool. The overlay exposes `virtualSlotId` and is excluded from automatic
filament assignment. Inputs 254 and 255 retain their ordinary meaning.
Per-zone readings and drying remain outside this mapping. Slots outside those ranges, and
a unit numbered 32 or above that reports no type, stay unknown rather than
taking an AMS HT index.

Explicitly absent trays cannot satisfy preflight filament requirements even
when their cached identity and colour match. CLI/desktop material cards show
them as empty without stale quantities; unknown presence retains the reported
metadata without claiming an empty slot. No universal tray-state heuristic is
used. These source-scoped rules remain provisional hardware evidence.

A requirement that no tray satisfies uniquely blocks preflight only when the
inventory holds an AMS tray. With nothing but spool holders (trays 254 and
255) the printer feeds from them whatever the slice names, so
`filament_mapping_unresolved` is a warning and the print starts without a
mapping.

A tray satisfies a requirement when it holds the sliced material: the filament
preset the file names, or its type when the file names none. The sliced colour
only picks among those trays, as it does in Bambu Studio. When no tray of the
material has that colour and exactly one tray of it is left, that tray is
mapped and preflight adds a `filament_color_mismatch` warning without
blocking. Several trays of the material in other colours stay ambiguous and
block; Melt does not pick the nearest colour. A tray that matches another
filament exactly is never taken this way.

## Print-start filament mapping

`project_file` carries one `ams_mapping` entry per project filament, indexed
by zero-based filament number: the global tray index for a filament the plate
uses and `-1` for one it does not. A plate that uses filaments 1 and 3 of 3
sends `[t1, -1, t3]`. The length is the project filament count from
`slice_info.config`, or the highest filament the plate uses when the count is
absent, and never exceeds 32; job options with longer mapping arrays are
rejected.

`ams_mapping2` has the same length and pairs each filament with the unit and
slot that feed it, as `{"ams_id": …, "slot_id": …}`: unit 1 slot 2 is tray 6
and `{1, 2}`, an AMS HT unit is its own tray index with slot 0 (`128` and
`{128, 0}`), and an unused filament is `{255, 255}`. Job options may omit
`ams_mapping2`; when present it must be as long as `ams_mapping`. Bambu Studio
builds both arrays the same way
(`SelectMachineDialog::get_ams_mapping_result` and `DevMapping.cpp`, revision
`2273faba1db5df289d62bb06884547c632bb9768`).

A filament fed from a spool holder (trays 254 and 255) stays `-1` in
`ams_mapping` and is named only in `ams_mapping2`, as `{254, 0}` or
`{255, 0}`. `use_ams` is true only when at least one filament maps to an AMS
tray, so a print fed from spool holders alone sends `use_ams: false`. Job
options that name an AMS tray with `use_ams` off, or carry 254 or 255 in
`ams_mapping`, are rejected. A single-extruder model reports its holder as
tray 254 but is addressed as 255, the id Bambu Studio gives a legacy
`vt_tray`; Bambuddy (`backend/app/services/bambu_mqtt.py`, revision
`2ddb5b51e2190813bea4bf9ce923fd1d1244c038`) reports that sending 254 there
targets AMS tray 0. Studio's print-from-storage branch leaves 254 and 255 in
`ams_mapping`; Melt follows its plater branch, which Bambuddy corroborates.

`project_file` also pairs each calibration boolean with an integer:
`bed_leveling` with `auto_bed_leveling` and `flow_cali` with
`extrude_cali_flag`. Melt sends 1 with `true` and 0 with `false`, the pairs
Bambu Studio sets for on and off (`SelectMachine.cpp`); ha-bambulab (revision
`efb3ba96ee081232cd42bd814bc5f9eb7d6f4b45`) reports that a P2S decides from
the integers and calibrates when they are missing. Studio's third mode,
automatic (`false` with 2), is not offered.

These rules are provisional source evidence, recorded in
`fixtures/bambu/mqtt/project-file-ams-mapping` and
`fixtures/bambu/mqtt/project-file-calibration-flags`, not physical-printer
qualification.

## Remaining filament quantities

Reported `remainingGrams` always wins, including zero. When it is unavailable,
an internal spool with a positive nominal weight and a remaining percentage
from 0 through 100 may expose a separately labelled `remainingGramsEstimate`,
rounded to the nearest gram. No default spool weight is invented. Invalid
percentages, missing weights, explicitly absent trays and external holders
produce no estimate. The desktop and detailed CLI mark estimates with `~`;
the desktop also supplies a localized screen-reader approximation label.

## Active filament path

`activeFilament` distinguishes a reported internal tray, an external holder,
and an explicitly unassigned path. An omitted field means unknown. Modern
reports select `device.extruder.info` by the extruder ID in `state` bits 4–7,
not by array position; its `snow` supplies the unit/slot pair. Ordinary,
HT, explicit mixed-Lite and rack (AMS 3H, AMS 3P) paths reuse the inventory's
canonical tray indices.
Unknown/duplicate active IDs and invalid assignments do not fall back to a
different nozzle or a retained legacy value.

Legacy reports fall back to `ams.tray_now`: 254 means external and 255 means
unassigned. A legacy external selection does not identify one holder when
multiple external holders exist; modern reports preserve unit 254 versus 255.
Manufacturer code clears a `snow` whose slot byte is `0xff` (`0xffff`, but
also `0xfeff` or `0x00ff`) only when the reported extruder count is one, so
the same value on a multi-extruder printer remains unknown rather than applying
Bambu Bar's single-printer interpretation universally.

That extruder count, also reported as the observed `extruderCount`, follows
manufacturer code: `state` bits 0–3, capped at two, and one when more than two
external inputs (`vir_slot`) mark a nozzle-rack printer. The number of `info`
entries decides nothing. A report without `state` leaves the count unknown, so
the model default or an earlier observation stands.

The CLI names unknown and unassigned separately. The desktop supplies a
selection ring, check mark and localized screen-reader label on the matching
slot, without a separate text summary. It never marks an explicitly absent
slot active.
The reported path does not by itself prove physical spool or filament presence.

## AMS drying

Only heater-equipped AMS units (AMS 2 Pro, AMS HT) expose a `drying` block in
detailed status, built from `dry_time` (minutes remaining). The classic AMS
and the AMS Lite publish a `dry_time` of 0 without a heater, so a unit whose
`info` word names type 1, 2 or 5 in bits 0–3 never gets a block; a unit that
does not name its type gets one whenever it reports `dry_time`.
The phase comes from bits 4–7 of the unit's `info` word (Off, Checking,
Drying, Cooling, Stopping, Error, HeatOutOfControl). A cycle is active while
time remains or the phase is Checking, Drying, or Cooling, because `dry_time`
reads 0 during the closing cooling phase. A countdown under an explicit Off
phase is the exception: it is parked, not running. An AMS HT can accept a
start while it feeds a print and never heat, leaving its timer at the full
duration, so Melt still reports the remaining time but not an active cycle.
HeatOutOfControl is never treated as an active cycle. H2-class firmware also
reports the active `dry_setting` and `dry_sf_reason` codes, which Melt
surfaces as stable identifiers (`already_drying`, `insufficient_power`, …).

A unit is `controllable` only when the printer advertises
`is_support_remote_dry` (`fun2` bit 5). P1-class firmware omits the bit and
acknowledges `ams_filament_drying` without acting on it, so Melt shows its
drying state but never sends it the command. Start (`mode` 1) and stop
(`mode` 0) pass the mutation authorization gate and complete only once the
targeted unit's reported phase confirms the transition. A start is confirmed
only by a Checking or Drying phase; a countdown alone is not proof, so a start
the unit parks times out instead of reporting success. Start refuses
outright when the unit is already active, and otherwise refuses only on a
blocking reason other than the stale `already_drying` code an idle unit can
still report; a parked countdown does not block it. Stop is a no-op only when
the unit is fully `Off` with no time remaining; every other state, including
the `Error` and `HeatOutOfControl` fault states, still sends the stop command.
Start falls back to the first loaded tray's filament type, then PLA, because
the firmware rejects an empty type.
Temperature bounds are 45–65 °C for units 0–3 and 45–85 °C for units 128–135;
duration is 1–24 h. Humidity-target mode, tray rotation, and scheduled drying
are not implemented.

## Storage preflight

Uploads respect destination-specific free space and write flags from
the tunnel. Recent `device.cam.tl_external_total_kb` and
`tl_external_free_kb` counters can supply missing capacity in KiB.
A `device.storage` list must identify USB when present. Older reports
use the storage bits in `home_flag`. Inconsistent or unavailable counts
leave free space unknown. External counters never apply to eMMC.

## Port 6000 transport

Control replies correlate by typed operation and sequence, and no more than 64
unrelated replies may be skipped for one request. Control JSON, binary frames,
paths, listings, uploads, downloads, and `SUB_FILE` output have independent
bounds. Upload `frag_id` remains at the proven top level. The checked-in
executable transcript under `fixtures/bambu/tunnel-6000` is the regression
authority when community prose differs from executable protocol behavior.

Printer-generated 3MF thumbnails are requested read-only through bounded
`SUB_FILE` candidates, including the firmware-observed `#thumbnail` form.
Responses must be PNG, at most 16 MiB, no larger than 4096 pixels on either
axis, and no more than 16 million pixels before they enter memory/disk caches.
The cache key includes physical printer identity, remote path, size, and
modification marker; preview failure never affects download or printing.

Large uploads, downloads, and printer-thumbnail reads share a bounded
per-serial transfer gate across all in-process clients. Transfers to different
printers remain concurrent, and MQTT control—including emergency stop—does not
acquire the storage gate. A complete FTPS upload sends its own TLS
`close_notify`, which a strict FTP service requires before it confirms the
file, and closes the data socket without waiting for the printer's, which can
stall on affected firmware. A failed upload closes without one, so a truncated
file cannot pass for complete. Melt then requires the final 226/250 control
reply before reporting success. Printers pause mid-file while writing to
storage and can confirm a large upload 30 s to minutes after its last byte, so
a stalled chunk and that final reply are given a transfer budget instead of the
command timeout: six command timeouts (one minute by default) or the time the
file needs at 64 KiB/s, whichever is longer. A reply that does not arrive
within the budget still fails the upload, which releases the gate.

A printer whose FTP service has run out of sessions answers implicit-TLS port
990 with a cleartext `421` instead of a handshake. After a failed FTPS
handshake Melt opens one plain connection, sends nothing on it, and reports a
`421` greeting as a busy file service rather than a TLS failure; the usual
remedy is to wait or restart the printer. The error stays terminal: it does not
fall back to another transport, and certificate identity or pin failures, which
follow a completed handshake, are never reclassified. The evidence is the
provisional `ftps/cleartext-421-refusal` fixture.

FTPS `LIST` entries that carry a clock time instead of a year are dated to the
latest year that places them no more than one day ahead of UTC now. A printer
that reports local time, up to 14 hours ahead, is therefore not dated a year
back, including across the new year.

## Compatibility diagnostics

Diagnostics identify printers only as report-local `printer-N` labels. They
include raw/canonical model names, the channel that identified the model and
any channel that disagreed, module software and hardware versions,
capability field names with provenance and age, authorization resolution,
camera/storage selection, active and inactive quirks, TLS-pin presence, and
redacted camera-owner state. Module serials, unknown module values, observed
URLs, hosts, complete fingerprints, credentials, and raw capability objects are
never serialized. Unknown values are represented only by their JSON kind.

The desktop additionally includes external cameras as `camera-N` entries with
per-quality RTSP stream state, subscriber counts and reconnect attempts. Both
printer and external camera reports retain the latest frontend playback
result (`webrtc`, `webcodecs`, `mjpeg`, or no successful transport) and bounded,
redacted failure reasons after a viewer closes. Playback state is session-local;
WebCodecs success is recorded only after a decoded frame. The camera badge
shows WebRTC, H.264 (WebCodecs), or MJPEG rather than implying all live feeds
use the same transport.

An active camera owner reconnects the same negotiated transport while it still
has subscribers, using interruptible exponential backoff from 250 ms through a
4-second cap. TLS pin or certificate-identity failures terminate immediately.
RTSPS recovery also requires unchanged SPS/PPS parameter sets; otherwise
subscribers are disconnected so a new WebRTC negotiation can establish the new
codec description. Diagnostics report the reconnect-attempt count.

Melt treats a reported Bambu model as a capability hint, not a complete
contract. Runtime observations and safe protocol probes take precedence over
the model family. Unknown models and unknown fields remain distinct from an
explicitly unsupported feature, so new firmware can degrade conservatively
without being misclassified.

### Model detection

Every LAN channel reports the model differently — `info.get_version` modules
carry a marketing `product_name` on current firmware, a `model_id` in
`project_name` on legacy A1/P1 firmware, and neither on the oldest X1/X1C
firmware, where only the serial prefix separates an X1 from an X1 Carbon. The
model is therefore resolved from four channels in a fixed trust order:

1. `info.get_version` module `product_name`
2. `info.get_version` module `project_name`
3. The leading three characters of the configured serial
4. The model string stored in the profile

Modules of attached hardware never name the printer: `ams`, `ams_f1`, `n3f`,
`n3s`, `n10a`, `n11a`, `ahb`, `ahbc`, `eef`, `aps`, `ht` and the rack hotends
`he<N>`. They are recognised by type, whether firmware appends the unit index
(`n3f/0`) or sends the bare name with a separate `id`.

The serial outranks the profile because it is bound to the pinned TLS
certificate, which carries it as the subject common name: a wrong serial makes
the connection fail rather than misreport. A typed `--model` is the only
channel a stale or mistaken profile can affect, so it ranks last.

SSDP is deliberately excluded from the order. `DevModel.bambu.com` is an
unauthenticated broadcast any host on the segment can send, so it stays
advisory input to `printer discover` and to presence, and never decides
capabilities on an authenticated connection.

The highest-ranked channel that resolves a known model wins, except that the
configured string decides only when the printer itself named nothing. A model
the table has never seen still outranks a recognised one typed by hand:
routing an unreleased printer as a P1S is a misclassification, and it would
erase the only evidence a new table row could be added from. Where both
firmware names are present, an unrecognised `product_name` still yields to a
`project_name` the table knows, because both are the printer's own
authenticated report.

Lower-ranked channels that named a *different* model are recorded as conflicts
and reported by diagnostics and `printer capabilities`; they never change the
resolved model. A conflict names the channel only, never the value it read, so
a serial prefix is never serialized. A raw value that matches nothing is
preserved verbatim with an unknown canonical model, so unreleased firmware
stays inventoried instead of being silently discarded.

Detection is observational. It re-derives the model-keyed defaults — camera and
storage transport, storage volumes, extruder count, quirk matches — before live
observations are merged, so observation still wins over every default. It never
rewrites the configured profile, in the same way discovery never rewrites an
endpoint.

Discovery reads two unauthenticated channels: replies to an SSDP search, and
the announcements printers broadcast to UDP port 2021. An announcement is
HTTP-style `NOTIFY` text carrying the headers of a search reply, so both go
through one parser; a JSON announcement is still accepted. Text must name the
`urn:bambulab-com:device:3dprinter:1` target, and an announcement must name a
serial or a model, which drops the searches other clients broadcast to the
same port. Printers send a bare address in `Location`; it is not followed, and
the datagram's source address is used. Only a `Location` that is a full URL
with a valid host, the form emulators send, names the host itself. The
`NOTIFY` shape rests on provisional source evidence
(`fixtures/bambu/discovery/notify-broadcast`), not on a physical capture.

A printer is found only once it announces, so a scan has to outlast the
announcement interval. `printer discover` and the desktop's on-demand scan
listen for twelve seconds by default: an A1 mini was observed announcing on
port 2021 every ten seconds and an H2C every five. Broadcasts are not
retransmitted, so a single scan can still miss a printer on a lossy network.

The `DevConnect`, `DevBind`, `Devseclink`, `DevInf` and `DevVersion` headers
are recorded on a discovered printer and its presence entry as the connect
mode, bind state, security link, interface and firmware the sender claims;
`printer discover` does not print them. `DevConnect` (`lan` or `cloud`) is the
printer's LAN-only toggle, which does not relax command signing, and
`Devseclink` (`secure`) is the link mode Bambu Studio passes to binding. None
of these values reaches authorization or capability decisions. Reading
`DevVersion` as the firmware version follows other clients and one observed
value; Bambu Studio keeps it only as an opaque `ssdp_version`.

Desktop discovery also runs continuously on a bounded cadence. Presence is
keyed by the normalized physical serial, retained for 60 seconds, and enriches
configured profiles with last-seen model/firmware observations. A newly
advertised address is displayed as a suggestion only: discovery never rewrites
the configured endpoint, TLS identity, certificate pin, or credentials.
Fresh authenticated status can provide the same advisory address from
`wifi_ip` or the packed little-endian `net.info[].ip` field. Invalid
unspecified, loopback, multicast, and broadcast values are discarded. Status
observations use the same explicit suggestion UI and likewise never rewrite a
profile.

## Implemented compatibility behavior

- Inspect sliced 3MF archives before upload, with limits on source size, entry
  count, expanded size, metadata size, duplicate names, and unsafe paths.
- Discover printable plates with their G-code and previews, and read each
  plate's time, weight and filament requirements from
  `Metadata/slice_info.config`.
- Keep source, project, plate, display, and remote storage names separate;
  sanitize and UTF-8 truncate only the remote name.
- Reconcile sliced filament requirements deterministically against live AMS
  trays and apply mappings only when every requirement has one unambiguous
  compatible tray. A different colour of the sliced material is a warning, not
  a refusal, when it is the only tray of that material. Colours compare as
  `RRGGBBAA`; a sliced `#RRGGBB` colour is opaque.
- Send a nozzle mapping only when every requirement carries a nozzle
  assignment; the package reader supplies none.
- Cache observed printer capabilities and successful storage transports. Safe
  connection/protocol failures may fall back; authentication, TLS identity,
  and destination-collision failures never do.
- Preserve storage capacity, writable state, timestamps, media classification,
  and transfer byte counts. Desktop downloads are finalized atomically only
  after integrity checks.
- Preserve preparation progress, plate/queue metadata, raw job states, and raw
  printer error/image identifiers alongside normalized status.
- Preserve raw HMS and stage codes while suppressing informational events from
  the actionable printer-alert list.
- Serialize heavy storage transfers per physical printer without blocking
  MQTT control or transfers to other printers.
- Execute local prints as explicit inspect, capability, material, destination,
  storage, upload, verify, send, acceptance, and observed-start stages.

Bambu Studio's exact private routing rules are not treated as facts merely
because a model name resembles a known family. A manufacturer profile tied to
a commit may seed a provisional exact-model default, which live observations
and safe probes outrank. Any other route addition or change needs sanitized
protocol evidence plus physical-printer qualification.

Qualified quirks may use inclusive numeric minimum/maximum bounds, but every
bounded rule names the exact firmware module it constrains. Suffixes such as
`-beta` are retained for diagnostics while range matching compares numeric
components with missing trailing components treated as zero. Registry tests
reject malformed/reversed ranges, duplicate IDs, missing evidence ownership or
removal criteria, and overlapping active MJPEG/RTSPS routes. Provisional,
contradicted, and expired entries remain visible but never alter runtime behavior.

## Read-only firmware availability

Firmware checks reuse the authenticated LAN MQTT session. They combine the
installed module inventory with explicit printer-advertised targets, optional
read-only `upgrade.get_history`, and opt-in official public stable pages.
They never send an upgrade/install command, download a package, or log in to
the Bambu cloud. Public HTTPS is separate from the default LAN-only CLI check;
desktop history checks are automatic, and public checks require a saved or
one-shot opt-in. See [firmware evidence](firmware-updates.md) for source
provenance, cache behavior and assessment fields.
Unknown modules with a qualified advertised target remain visible as accessory
firmware rather than being discarded.

An advertised target can be reported as available. Silence cannot prove that a
printer is current, so missing or empty target data remains unknown until the
physical-evidence workflow qualifies a no-update state for an exact firmware
line. Forced-update flags are retained as a required-update signal, while
malformed or lower targets remain unknown and produce a bounded issue.
Public/history versions retain their own evidence rails and do not become
printer-advertised `availableVersion` values. A newer public release is not
proof of that printer's eligibility or rollout.

## Automated qualification

The Rust tests cover legacy and structured status shapes, unknown fields,
numeric/string variants, archive safety limits, multi-plate selection, naming,
AMS exact/ambiguous/unavailable matches, nozzle assignment, storage fallback
classification, and partial-transfer rejection. CLI contract tests cover the
public preflight command. Run the complete gate with:

```sh
make ci
```

## Physical-printer matrix

Model identity parsing currently recognizes A1, A1 mini, A2L, P1P, P1S, P2S,
P3C, X1, X1 Carbon, X1E, X2D, H2D, H2D Pro, H2S, H2C and H3C; this is an
identity table, not a physical qualification claim. H2C has two protocol
model-code rows for the same canonical model. H3C and P3C are identity-table
entries only: their rows hold the display name, model code and serial prefix
stated by Bambu Studio's `N10` and `N11` profiles at revision
`2273faba1db5df289d62bb06884547c632bb9768`. They belong to no model family and
have no camera, storage, extruder-count, capability or public firmware page
default, so both stay on the unknown/probe path. None of the three checked-in
runtime quirks is active: the two P1S camera reports are expired and
contradicted, and P2S RTP timestamps remains provisional.

Each supported firmware line needs at least one completed row. Record the
exact marketed model, firmware, hardware/AMS configuration, transport actually
observed, and evidence location; do not infer one row from another.
No completed physical Bambu row is checked in yet. The current fixture is an
executable-test port-6000 transcript, not a physical printer capture.

| Family | Variants to qualify | Storage/protocol focus | Material-system focus |
| --- | --- | --- | --- |
| A1/A2 | mini and full-size | SD/FTPS and observed alternatives | none and AMS Lite |
| P1/P2 | base and upgraded variants | SD/FTPS and observed alternatives | none and classic AMS |
| X1/X2 | base and premium variants | SD, eMMC, USB, and observed alternatives | classic and multi-AMS |
| H2 | single-nozzle, dual-nozzle, and toolchanger variants | eMMC/USB and tunnel behavior | external spool, HT/Pro, and multi-AMS |
| Unknown/new | first observed firmware/model pair | conservative discovery and feature gating | inventory only until mapped |

For every row, verify and retain evidence for:

1. Discovery identity, certificate pinning, authentication, and reconnect.
2. Full and delta status streams, including unknown fields and printer errors.
3. File listing, capacity/writable metadata, upload, overwrite collision,
   verified download, delete, and interrupted/partial transfer behavior.
4. Single- and multi-plate sliced 3MF inspection, remote naming, preview,
   filament/nozzle metadata, and the selected plate sent to the printer.
5. Empty, unavailable, duplicated, and mixed AMS tray inventories; ambiguous
   matches must require correction instead of silently choosing a tray.
6. Capability gating for bed leveling, flow calibration, timelapse, temperature
   bounds, nozzle count, and any model-specific command options.
7. Command acknowledgement and one observed transition into printing. Confirm
   retry/reconnect behavior cannot create a duplicate start.
8. Authentication failure, TLS mismatch, storage exhaustion, destination
   collision, printer rejection, cancellation, and network loss at each stage.

Attach completed matrix evidence to the frozen release records described in
[`bambu-physical-qualification.md`](bambu-physical-qualification.md) and
`docs/release-qualification.md`. Until a row has real-device evidence, its
behavior is implemented and automatically tested, but not physically
qualified for that model/firmware pair.
