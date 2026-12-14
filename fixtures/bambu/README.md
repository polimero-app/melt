# Bambu protocol fixtures

Last-updated: 2026-12-14

Sanitized evidence is grouped under `discovery`, `mqtt`, `tunnel-6000`, `ftps`,
and `camera`. Each evidence directory must contain a `manifest.json` validated
against `manifest.schema.json`. Raw captures are optional; decoded assertions
and executable transcripts are preferred. See
[`docs/bambu-protocol-evidence.md`](../../docs/bambu-protocol-evidence.md).

Run `make bambu-evidence-check` before committing a fixture. The check enforces
the manifest contract, unique/cross-referenced IDs, safe relative file paths,
referenced-file existence, UTF-8 textual summaries, and common credential,
private-key, user-path, private-IP, and MAC-address redaction failures.

Physical captures must also follow the staged safety, capture, sanitization,
review, and quirk-promotion procedure in
[`docs/bambu-physical-qualification.md`](../../docs/bambu-physical-qualification.md).

## Current fixture set

| Evidence ID | Provenance | Scoped assertion |
| --- | --- | --- |
| `tunnel-6000-upload-frag-id` | Executable test, upstream revision `7f8ba03057f394e844a6a336414425786d0a68c1`, captured 2026-08-04 | Upload `frag_id` is top-level; replies match command type and sequence |
| `discovery-notify-broadcast-source` | Source, upstream revision `09e98c8f1d34104a036ba4678e911d9d5e83a865`, reviewed 2026-12-14 | The UDP 2021 announcement is an HTTP-style `NOTIFY` with `USN`, `NT` and `Dev*.bambu.com` headers |
| `ipcam-liveview-disabled-source` | Source, Bambu Studio revision `2273faba1db5df289d62bb06884547c632bb9768`, reviewed 2026-12-14 | `print.ipcam.rtsp_url` equal to `disable` means LAN Only Liveview is switched off |
| `camera-classic-liveview-reject` | Documentation, Open Bambu Networking revision `09e98c8f1d34104a036ba4678e911d9d5e83a865`, reviewed 2026-12-14 | A refused classic live-view request is answered with an 8-byte non-JPEG payload |
| `camera-classic-liveview-profiles` | Source, Bambu Studio revision `2273faba1db5df289d62bb06884547c632bb9768`, reviewed 2026-12-14 | The P1P, P1S, A1 mini, A1 and A2L profiles name the port-6000 live-view transport for every firmware block |
| `ftps-cleartext-421-refusal` | Source, Bambuddy revision `16b6d5676a314adf05811c45837576117be9244e`, reviewed 2026-12-14 | A printer with no FTP session left answers port 990 with a cleartext `421` |
| `project-file-ams-mapping-source` | Source, Bambu Studio revision `2273faba1db5df289d62bb06884547c632bb9768`, reviewed 2026-12-14 | `project_file` `ams_mapping` and `ams_mapping2` are indexed by project filament; unused entries are `-1` and `255`/`255`; a spool holder is `-1` and its own id |
| `project-file-calibration-flags-source` | Source, ha-bambulab revision `efb3ba96ee081232cd42bd814bc5f9eb7d6f4b45`, reviewed 2026-12-14 | `project_file` `auto_bed_leveling` and `extrude_cali_flag` are 1 or 0 with their booleans |
| `h2c-user-cancel-source` | Source, ha-bambulab revision `efad4189991d19d77db24e0666e3e2fe9a5004ef`, reviewed 2026-12-14 | An H2C rests in `FAILED` with `print_error` 0 and the user-cancel code in `fail_reason` |
| `p1p-failed-at-rest-source` | Source, ha-bambulab revision `efad4189991d19d77db24e0666e3e2fe9a5004ef`, reviewed 2026-12-14 | A P1P rests in `FAILED` with `print_error` 0, an empty `hms` list and no `fail_reason` field |

The transcript uses a synthetic device and zeroed file bytes. Its qualified
confidence applies to that executable assertion, not a physical model/firmware
pair. The source- and documentation-derived rows, including the hand-written
FTPS greeting, are provisional and are not physical captures. No physical
Bambu no-update capture or completed qualification row is present.

`make bambu-evidence-check` runs the manifest/redaction integration test. The
core unit test also exercises the transcript:

```sh
cargo test -p melt-core executable_upload_transcript_keeps_frag_id_top_level --locked
```

The integration test mirrors the schema with typed validation, checks every
artifact is declared, rejects symlinks and verifies conflict references. It is
not a general-purpose JSON Schema validator. Keep changes scoped to one
assertion per directory. Tapo fixtures are maintained separately under
[`fixtures/tapo`](../tapo/README.md).
