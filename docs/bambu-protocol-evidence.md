# Bambu protocol evidence policy

Last-updated: 2026-12-29

Melt treats undocumented printer behavior as qualified evidence, not as a
permanent product truth. This policy covers identity aliases, capabilities,
firmware quirks, transport probes, and physical-printer qualification.

## Evidence and scope

When sources conflict, prefer: sanitized physical capture; executable
conformance test; implementation source tied to a commit; detailed protocol
documentation tied to a commit; then README, issue, or anecdotal report. A
higher-ranked source still applies only to the models, hardware revisions, and
module firmware it demonstrates.

Every checked-in fixture set has a `manifest.json` conforming to
`fixtures/bambu/manifest.schema.json`. It records provenance, source revision,
confidence, printer identity and module versions, sanitization, the supported
assertion, qualification steps, conflicts, and a removal condition.

Fixtures must not contain access codes, private keys, cloud tokens, Wi-Fi
credentials, user paths, IP/MAC addresses, or unsalted identifiers. Replace
serials consistently with documented test identifiers. Certificate fingerprints
are allowed only for generated test certificates. Inspect decoded and raw forms;
binary fixtures need a reproducible textual summary.

`make bambu-evidence-check` enforces the manifest contract and scans every
referenced textual artifact for common secret, private-key, user-path, private
network, and MAC-address forms. This is a conservative floor, not proof of
anonymity: contributors must still inspect semantic identifiers and decoded/raw
forms before commit. The integration test mirrors the manifest contract with
typed validation; it is not a general JSON Schema engine. It also rejects
symlinked artifacts, undeclared files and self/unknown conflict references.

## Checked-in evidence

`mqtt/rack-telemetry` contains synthetic H3C bypass and P3C tool-change
reports based on ha-bambulab revision `f68d1d3a58fb8f871b51065f0c412b3b0df71194`.
The same revision's `test_p2s_external_storage.py` supplies the capacity
example. BambuHelper `4ec7d3a` describes incremental AMS 3H slots.
Bambuddy `3a1da1f21` documents rejection during preparation. Bambu Studio
`9d78c04efd9d0bb9354c1b7ee547a291c5d9f50e` in `DeviceManager.cpp` defines
the object skip payload. Bambuddy `f39d21e6aba817aa35575ffbfbd46f83ce60249f`
reads `s_obj`, plate names and drying transitions. These are provisional
source observations. Qualify each on the intended model and firmware
before treating it as a physical guarantee.

The original executable Bambu manifest is
`tunnel-6000-upload-frag-id`, under
`fixtures/bambu/tunnel-6000/upload-frag-id`. It is `executable-test` evidence
with `qualified` confidence, tied to upstream revision
`7f8ba03057f394e844a6a336414425786d0a68c1`. It demonstrates top-level upload
`frag_id` and typed/sequence-correlated replies using a synthetic device and
zeroed bytes. It does not qualify a physical printer or a firmware range.

`mqtt/p2s-monitoring` retains a whitelisted subset of ha-bambulab's P2S sample at
revision `0e027ff135a6d9265cb756d3e246747954c76722`. Its OTA inventory identifies
`01.01.00.00`; the subset records humidity, extruder and AMS fields without
serials, credentials, endpoints or tag identifiers. This is provisional
`source` evidence, not an independently collected physical capture. Bambu Bar
copies the same upstream report and must not be counted as corroborating
capture evidence. The upstream MIT notice accompanies the subset.

`discovery/notify-broadcast` is a `NOTIFY` announcement written by hand from
the header list in Open Bambu Networking's SSDP notes at revision
`09e98c8f1d34104a036ba4678e911d9d5e83a865`, which describe one P2S broadcasting
to UDP port 2021. The serial, name and address are placeholders. This is
provisional `source` evidence and the regression input for the announcement
parser; Melt has not captured the datagram from a physical printer.

`mqtt/print-stage-names` records, by hand from Bambu Studio revision
`2273faba1db5df289d62bb06884547c632bb9768`, the names its stage table gives
`print.stg_cur` 50 and 67–76. This is provisional `source` evidence for the
stage identifiers. It is not scoped to a model or firmware, and no physical
capture of these stages is checked in.

`mqtt/set-fan-percent` is a hand-written `set_fan` command derived from Bambu
Studio's builder at revision `2273faba1db5df289d62bb06884547c632bb9768`: the
speed is a whole percentage, and Studio's only caller sends multiples of ten.
ha-bambulab `0aedefdd16df0d101cd314c657063a55df25a55d` publishes the same unit.
This is provisional `source` evidence; no physical printer has confirmed the
exchange or how firmware treats other values.

`mqtt/h2s-airduct-fans` retains only the `device.airduct` block of
ha-bambulab's H2S sample at revision
`0aedefdd16df0d101cd314c657063a55df25a55d`, whose OTA inventory identifies
`01.01.00.00`. Part states are whole percentages and every `range` is
`6553600` (minimum 0, maximum 100). Bambu Studio at
`2273faba1db5df289d62bb06884547c632bb9768` keeps the low eight bits of
`state`; the sample sets no upper bits, so their meaning stays unestablished.
It is provisional `source` evidence with the upstream MIT notice alongside.

`mqtt/upgrade-new-ver-list` records the keys of a
`print.upgrade_state.new_ver_list` entry (`name`, `cur_ver`, `new_ver`) as
Bambu Studio revision `2273faba1db5df289d62bb06884547c632bb9768` reads them. It
is provisional `source` evidence written by hand with synthetic versions, and
qualifies no model or firmware line. The core unit test
`update_report_combines_installed_and_advertised_modules` exercises it.

`mqtt/version-module-targets` records how the same revision reads a target
listed on an `info.get_version` module: `sw_new_ver`, or `new_ver` only when
the module also carries `visible`. It is provisional `source` evidence written
by hand; the bambu-bar H3C sample that shows `new_ver` beside `visible` is a
third-party report and qualifies nothing. The core unit test
`update_report_reads_targets_listed_on_inventory_modules` exercises it.

`mqtt/version-module-names` lists `info.get_version` module names as the same
revision recognises them: with or without an `/index` suffix, the unit index in
a separate `id`, and the accessory types `n10a`, `n11a`, `he<N>`, `ahbc`, `aps`
and `ht`. It is provisional `source` evidence written by hand and combines
names one printer would not report together. The core unit test
`identifies_accessory_modules_named_without_an_index_suffix` exercises it.

`mqtt/print-fun-hex` records that the same revision reads `print.fun` as a
hexadecimal string. It is provisional `source` evidence with a synthetic mask.
It says nothing about bit 29, which Bambu Studio never reads. The core unit
test `provisional_fun_bit_is_diagnostic_only` exercises it.

`mqtt/print-flag3-authorization` records the integer `print.flag3` and the
meaning ha-bambulab revision `efad4189991d19d77db24e0666e3e2fe9a5004ef` gives
its bit 4: set while signed commands are required. It is provisional `source`
evidence carrying one reported P1S value. Bambu Studio does not read that
bit, and the observation is inactive. The core unit test
`provisional_flag3_bit_is_diagnostic_only` exercises it.

`discovery/h3c-profile-identity` and `discovery/p3c-profile-identity` hold the
identity strings of Bambu Studio's `resources/printers/N10.json` and
`N11.json` at revision `2273faba1db5df289d62bb06884547c632bb9768`: display
name, model code, printer type and serial prefix. They are provisional
`source` evidence for the H3C and P3C identity-table rows only. No printer
produced them, and they establish no family, transport, capability or
material-system behavior.

`mqtt/rack-ams-tray-index` holds two hand-written reports for the AMS types
Bambu Studio numbers 6 (AMS 3H) and 7 (AMS 3P) at the same revision: flat tray
indices `28 + slot` and `37 + slot`, and the same bit positions in
`tray_exist_bits`. It is provisional `source` evidence for the shared parser.
The unit ids and slot counts in the samples follow community reports and the
hotend counts of Studio's profiles, not a capture.

`mqtt/extruder-snow-unassigned` is a hand-written report for Studio's
unassigned-path rule at the same revision: with one extruder reported, a
`snow` slot byte of `0xff` means no assigned filament whatever the unit byte.
It is provisional `source` evidence. Studio gives the value no meaning on a
multi-extruder printer, so Melt keeps that case unknown.

`mqtt/extruder-count-state` holds two hand-written reports for Studio's
extruder count at the same revision: `device.extruder.state` bits 0–3, capped
at two, and one when more than two external inputs are reported. It is
provisional `source` evidence. Studio calls the external-input rule a
workaround for nozzle-rack firmware; neither sample shows what that firmware
sends.

`mqtt/h2d-active-extruder-temperature` is a hand-written sample derived from
BambuHelper at revision `041243c6e8cb7ee5aa2bb15634ca045c1064dd6b`. It records
that a dual-nozzle report's flat nozzle pair is not the nozzle in use, while
the `device.extruder.info` entry named by `state` bits 4–7 is. The readings are
synthetic and no module firmware is asserted; it is provisional `source`
evidence, not a physical capture.

`mqtt/a1-chamber-placeholder` keeps the temperature fields of Bambu Bar's A1
report at revision `62e0a7511eaf1b129a71836f7665b1a35254473c`, which its
upstream note attributes to firmware `01.08.01.00`. An idle A1 reports
`chamber_temper` 5 beside a room-temperature nozzle and bed. This is
provisional `source` evidence for one model; the other models without a
chamber sensor rest on their Bambu Studio printer profiles.

`mqtt/a1-ams-lite-placeholders` keeps the unit-level fields of the AMS Lite
entry in the same Bambu Bar report. The unit names itself type 2 in `info`
and reports ordinal humidity 5, raw humidity 0, temperature 0.0 and
`dry_time` 0, with no `ams_type` field. It is provisional `source` evidence
that these fields are fillers on a unit without a humidity sensor or heater.

`mqtt/ams-ht-parked-drying-countdown` is a hand-written sample derived from
Bambuddy at revision `5be58d7f14fe00732e34dad7e5165fdafdd201d6`: an AMS HT that
accepted a drying command while feeding a print keeps `dry_time` at the
requested duration while its phase stays Off. The values are synthetic and no
module firmware is asserted; it is provisional `source` evidence that a
countdown alone does not show a running cycle.

`mqtt/ipcam-liveview-disabled` is a hand-written status sample for Bambu
Studio revision `2273faba1db5df289d62bb06884547c632bb9768`, whose parser reads
`print.ipcam.rtsp_url` equal to `disable` as LAN Only Liveview switched off.
It is provisional `source` evidence for camera negotiation, not a capture, and
names no model or module firmware.

`camera/classic-liveview-reject` summarizes the port-6000 reply to the classic
live-view auth block as described by Open Bambu Networking's protocol notes at
revision `09e98c8f1d34104a036ba4678e911d9d5e83a865`: an 8-byte non-image
payload, after which the printer closes. It is provisional `documentation`
evidence for classic frame validation, with header words the notes do not
state left out.

`camera/classic-liveview-profiles` summarizes the camera field of five Bambu
Studio printer profiles at revision
`2273faba1db5df289d62bb06884547c632bb9768`: P1P, P1S, A1 mini, A1 and A2L set
`print.ipcam.liveview.local` to `local` in their base block and no later
firmware block changes it. It is provisional `source` evidence for those
models' exact-model default camera transport and qualifies no firmware line.

`ftps/cleartext-421-refusal` records the greeting a printer sends on port 990
when its FTP service has no session left: a cleartext `421` in place of a TLS
handshake. It is provisional `source` evidence, written by hand from the reply
quoted in Bambuddy revision `16b6d5676a314adf05811c45837576117be9244e`, which
reports it on an H2S and elsewhere on a P2S; ha-bambulab revision
`f246f7e49978536f076a36b4b38c467bc43ac70d` reports a non-TLS answer on an H2D.
No module firmware is recorded and it is not a physical capture. The core unit
test `a_cleartext_421_on_the_ftps_port_is_a_busy_file_service` replays it.

`mqtt/project-file-ams-mapping` is a hand-written `project_file` sample derived
from Bambu Studio's mapping builder
(`SelectMachineDialog::get_ams_mapping_result`) at revision
`2273faba1db5df289d62bb06884547c632bb9768`. It records that `ams_mapping` is
indexed by zero-based project filament, with `-1` for a filament the plate
does not use, and that `ams_mapping2` pairs the same positions with an AMS
unit and slot, `255`/`255` when unused. A spool holder is `-1` in
`ams_mapping` and named only in `ams_mapping2`; the manifest records that
Studio's print-from-storage branch differs there. This is provisional
`source` evidence: the closed network plugin writes the JSON keys and nothing
was captured from a printer. The core unit test
`maps_project_filaments_as_the_evidenced_project_file_does` reproduces the
sample.

`mqtt/project-file-calibration-flags` is a hand-written sample derived from
ha-bambulab's `project_file` builder at revision
`efb3ba96ee081232cd42bd814bc5f9eb7d6f4b45`. It records that `bed_leveling` and
`flow_cali` are each paired with an integer, `auto_bed_leveling` and
`extrude_cali_flag`, that is 1 when the boolean is true and 0 when it is
false. It is provisional `source` evidence, reproduced by the core unit test
`calibration_integers_follow_their_booleans`.

`mqtt/h2c-user-cancel` is a hand-written subset of ha-bambulab's H2C sample at
revision `efad4189991d19d77db24e0666e3e2fe9a5004ef` (OTA `01.01.00.00`). It
rests in `gcode_state: FAILED` with `print_error: 0`, an empty `hms` list and
`fail_reason: "50348044"` (`0x0300400C`, "The task was canceled."), next to
`"mc_print_error_code": "0"`. The same revision's `pybambu/models.py` records
that a user cancel sends `print_error: 50348044` and resets it to zero a couple
of seconds later. Bambuddy (`_HMS_USER_ACTION_CODES`), print-farm-manager
(`server/drivers/bambu.js`), BambuHelper (`src/hms_lookup.h`) and Kiln
(`printers/bambu.py`) treat `FAILED` after a stop as an ended job rather than
a fault; the second code, `0x0500400E`, comes from Bambuddy and BambuHelper.
This is provisional `source` evidence for one model at rest, not a capture of
a stop. The upstream MIT notice accompanies the subset.

`mqtt/p1p-failed-at-rest` is a hand-written subset of ha-bambulab's P1P test
sample at the same revision (OTA `01.07.00.00`). It rests in
`gcode_state: FAILED` with `print_error: 0`, `print_type: "idle"` and an empty
`hms` list, and publishes neither `fail_reason` nor `mc_print_error_code`.
print-farm-manager (`server/drivers/bambu.js`) and Kiln (`printers/bambu.py`)
read this shape as a settled stop, and Bambu Studio treats `FAILED` as a
finished job that accepts a new one (`DeviceManager.cpp`
`is_printing_finished`, `Jobs/PrintJob.cpp`). Bambuddy
(`print_scheduler.py`) and BambuHelper (`src/display_split.cpp`) record that a
failure's code can arrive one report after `FAILED`. This is provisional
`source` evidence of one report at rest; it does not show what preceded it.
The upstream MIT notice accompanies the subset.

`make bambu-evidence-check` validates manifests and sanitization. The transcript
is also exercised by the core unit test
`executable_upload_transcript_keeps_frag_id_top_level`, included in
`make cargo-test`. None of the three runtime camera quirks is active: the two
P1S reports are expired and contradicted, and the P2S one is provisional. Tapo
SDP captures follow their [separate camera fixture notes](../fixtures/tapo/README.md),
not the Bambu manifest schema.

## Conflict handling and runtime precedence

Conflicting evidence remains visible and cross-referenced. Narrow the affected
rule instead of replacing an older fixture. The disputed P1S camera reports,
for example, stay in the registry as expired and contradicted entries now that
the manufacturer's exact-model profile seeds a provisional classic default.
Live `print.ipcam` fields and a safe probe still outrank that default, and
only exact firmware-scoped physical evidence can qualify it.

Runtime behavior resolves in this order:

1. fresh explicit printer observation;
2. successful non-mutating probe;
3. exact model, module, hardware, and firmware quirk;
4. exact-model default;
5. family hint;
6. unknown, retaining safe attempt-and-observe behavior.

Unknown identifiers remain operable. Every registry entry names its evidence,
qualification status, owner, and removal condition. Expired or contradicted
entries are diagnostic-only. Release evidence identifies the exact Melt
commit and requires informed consent for captures from printers Melt's
maintainers do not own.

## Firmware-update evidence boundary

Melt reads installed module versions from the LAN `info.get_version` response
and treats only qualified fields as update advertisements. Under
`print.upgrade_state`, structured `new_ver_list` targets (each entry's
`new_ver`) and the legacy named `*_new_version_number` fields can establish
that a target is advertised; opaque numeric state values cannot. In
`info.get_version`, a module's own `sw_new_ver`, or its `new_ver` beside
`visible`, can do the same for that module and is held to the same rules: a
target that is not newer than the installed version stays unknown.

No sanitized physical no-update capture is checked in yet. Consequently, an
empty or missing advertisement is reported as `unknown` (“No update
advertised”), never `current`. A future claim that Bambu firmware is current
requires a manifest-governed physical fixture that identifies the exact model,
module versions, full-versus-delta report shape, and clearing behavior. Tests
with synthetic documents exercise parser safety but do not raise this physical
qualification level.

Optional device history and public stable releases remain separate evidence
sources; they never turn an absent printer advertisement into a confirmed
offer or no-update state. Public catalogue requests are opt-in and bounded,
and do not use cloud account credentials. See
[firmware update evidence](firmware-updates.md) for the current contract.
