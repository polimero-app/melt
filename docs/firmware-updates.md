# Firmware update evidence

Last-updated: 2026-12-14

Melt's firmware check is read-only. It compares installed versions with
printer-local and optional public evidence, but it does not download a package,
start an upgrade, or log in to Bambu Cloud.

## Evidence sources

Each component carries the exact bounded version observations used to derive
the compatibility fields shown by older clients:

- `Installed` — Bambu `info.get_version` inventory. When the inventory has no
  version for a module, the `cur_ver` of its `new_ver_list` entry stands in and
  is recorded with the `bambuLanAdvertisement` source.
- `PrinterAdvertised` — Bambu `print.upgrade_state`: the `new_ver` of each
  `new_ver_list` entry (`name`, `cur_ver`, `new_ver`) and the legacy named
  `*_new_version_number` fields; and a target an `info.get_version` module
  lists for itself (`sw_new_ver`, or `new_ver` when the module also carries
  `visible`). For Bambu these are the only sources that can populate legacy
  `availableVersion` or `required` fields.
- `DeviceCatalogue` — the read-only Bambu `upgrade.get_history` response.
- `PublicStable` — the latest stable-looking version from an allowlisted
  official Bambu model page, when explicitly enabled.
- `UpstreamCurrent` — the existing Moonraker Update Manager result.

The report retains `source` and `availability` for compatibility and adds an
overall `assessment`, `evidenceSources`, and per-component `evidence`. A public
or history version is never copied into `availableVersion` as if the printer
had offered it.

Moonraker retains its existing `availableVersion` for the Klipper updater and
records that observation as `UpstreamCurrent`. Component kinds distinguish
`printerFirmware`, `accessoryFirmware` and `printerSoftware`. JSON enum values
are camelCase (for example `printerAdvertised`, `bambuLanHistory`,
`confirmedAvailable`); the capitalized names here describe Rust variants.

Reports are bounded to 64 components and 16 issues, with 64-byte component IDs
and versions and 128-byte labels. Unknown modules stay visible when useful
version evidence exists. Issues describe malformed, conflicting or unavailable
sources without copying raw credentials or network payloads.

A Bambu component's `label` is the module's `product_name` (for example
`AMS 2 Pro (1)`, `Air Pump`), then `project_name`, then its code. Most boards
send neither, so the desktop names known codes itself — `ap`/`ap2`/`rv1126`
main board, `mc` motion controller, `mc-sub` motion sub-controller, `th`
toolhead, `ext` extension board, `ahb` AMS hub, `wtm` hotend, `wtm*/N` rack
hotend `N − 15`, and `ams`, `ams_f1`, `n3f`, `n3s` units numbered from 1 — and
shows the raw code beneath. Unconfirmed codes (`tm`, `smc`, `ixmj`, `xm`) keep
their code as the name. A module is listed under the name the printer sent:
firmware that omits the `/index` suffix and reports a separate `id` (`n10a`,
`he0`) keeps its bare code, and the `id` is not folded into it.

Bambu components carry an optional `serial` taken from the module's own `sn`
in `get_version` (for example an AMS unit or the motion controller). Blank or
invalid values are omitted rather than truncated. The desktop masks module
serials behind the same reveal toggle as the printer serial and hides one that
equals the printer's own. `melt firmware check --output json` includes them; the
shareable compatibility report never does.

## CLI

The default is LAN-only and preserves the existing behavior:

```sh
melt firmware check workshop
```

Use `--include-history` to request the printer's read-only catalogue. Add
`--include-public-catalogue` to query the public stable page for a known Bambu
model. The public option is HTTPS-only, has a bounded response body, refuses
redirects, and never sends an access code, serial number, cookie, or token.
The response limit is 2 MiB, and requests are restricted to `bambulab.com`,
`www.bambulab.com` and `wiki.bambulab.com`. The model-to-page allowlist lives in
`crates/melt-core/src/bambu/public_catalogue.rs`; unknown models are not routed
to a similar printer's page.

Public checks read every allowlisted page for the model and report the highest
stable version among them, since Bambu updates its sources independently (the
A1 Mini wiki listed 01.09.00.00 while the download page still offered
01.08.01.00). A page that cannot be fetched or has no usable version does not
mask one that answered. A1 Mini and H2C checks read the official firmware
download page and their official Bambu Wiki release histories:

- [A1 Mini firmware release history](https://wiki.bambulab.com/en/a1-mini/manual/a1-mini-firmware-release-history)
- [H2C firmware release history](https://wiki.bambulab.com/en/h2c/manual/h2c-firmware-release-history)

Wiki checks verify the model in the page title and read release headings,
excluding beta releases and accessory or application versions in the notes.
The internal public-release result retains the URL that supplied the version;
the public report's per-component evidence contains source, role, version and
required status, rather than a URL field. The same request limits and cache
policy apply to both sources.

For Moonraker, the ordinary check reads Update Manager status and `--refresh`
requests metadata refresh only. It reports the configured `klipper` entry,
not MCU firmware or all host packages. Busy-printer/updater refresh rejection
is a classified operation error. A missing Update Manager or unsupported
Klipper updater reports `capability_unsupported` with exit 5. Optional Bambu
history/public flags do not add those sources to Moonraker.

## Desktop

Choose **Printers → printer's overflow menu → Firmware** to open the
**Firmware & software** screen. It shows installed, printer-advertised,
device-catalogue, and public-stable rails separately. History checks are
read-only and cached with the normal firmware result. **Refresh** re-runs the
check against the sources enabled under **Configuration → Firmware sources**, so a
LAN-only setup never contacts Bambu. **Also check Bambu.com** is a one-shot
opt-in that adds public-catalogue evidence without changing that preference;
a failed optional source leaves the other evidence visible and records a
bounded issue.

Bambu publishes firmware per model, so the one-shot check needs a known model.
The desktop uses the configured model or derives one from the TLS-bound serial,
with discovery as an advisory fallback. Discovery can fill the model when
adding a printer; a hand-added/unknown printer may still need a model set on
the printer form. Runtime authenticated model observations remain authoritative
for capability detection and the report.

Desktop result caching is separate from printer health: automatic checks begin
after ten seconds and recur every 30 minutes, without changing the five-second
status cadence. Passive view loads can reuse a fresh 30-minute result;
explicit refresh requests a new provider check. A failed check retains the last
useful report with an error; reports older than 24 hours are marked stale.
The cache is process-local and invalidated by connection/profile generations.

A successful public-catalogue result is cached in process per printer model for 24 hours
and shared by every profile of that model, and concurrent checks for the same
model wait for a single request. The one-shot check is served from that cache
while it is valid, so repeatedly checking never repeatedly contacts Bambu.
Failures are not cached and are retried on the next check.

## Interpretation

Assessment priority is `Required`, `ConfirmedAvailable`, `Conflict`,
`DeviceCatalogueNewer`, `PublicReleaseNewer`, then the base availability
(`Current`, `Unknown` or `Unsupported`).
“Public release newer” means only that an official page has a newer stable
version than the installed inventory; it is not proof of regional rollout,
device eligibility, or a staged update on the printer.

No physical Bambu no-update capture is checked in. Missing/empty printer
advertisements therefore remain `unknown`; matching optional public/history
versions do not prove that the printer is current. Moonraker can report
`current` from its explicit upstream status: an update is available when the
Klipper checkout is behind its remote (`commits_behind`), so a checkout that
is ahead of or diverged from the remote is not reported as outdated. Servers
that omit that field fall back to the hash/version comparison. The assessment
and the legacy availability can differ: a public-only newer release can have
`assessment: publicReleaseNewer` while `availability` remains `unknown`.
An optional-source failure becomes a bounded issue without erasing installed
inventory or positive evidence from other sources.

See [Bambu evidence policy](bambu-protocol-evidence.md#firmware-update-evidence-boundary)
and [physical qualification](bambu-physical-qualification.md) before promoting
a model/firmware-specific no-update interpretation.
