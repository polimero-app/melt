//! Print preflight composition and stable stages shared by CLI and desktop.

use std::path::Path;

use serde::Serialize;

use crate::moonraker::AmsData;

use super::{
    FilamentMapping, JobNames, MappingStatus, PackageError, PackageIssue, PackageIssueSeverity,
    PlateManifest, PrintPackage, derive_job_names, inspect_print_package, reconcile_filaments,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PrintStage {
    Inspect,
    ResolveCapabilities,
    ResolveDestination,
    ReconcileMaterials,
    CheckStorage,
    Upload,
    Verify,
    SendCommand,
    AwaitAcceptance,
    AwaitPrintStart,
    Finished,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintStageEvent {
    pub stage: PrintStage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_transferred: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintPreflight {
    pub package: PrintPackage,
    pub selected_plate: PlateManifest,
    pub names: JobNames,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_mapping: Option<FilamentMapping>,
    pub issues: Vec<PackageIssue>,
    pub ready: bool,
}

pub fn preflight_print_package(
    source: &Path,
    display_name: Option<&str>,
    plate_index: Option<u32>,
    inventory: Option<&AmsData>,
) -> Result<PrintPreflight, PackageError> {
    let package = inspect_print_package(source)?;
    let mut issues = package.issues.clone();
    let selected_plate = plate_index
        .and_then(|index| package.plate(index))
        .or_else(|| {
            plate_index
                .is_none()
                .then(|| {
                    package
                        .plates
                        .iter()
                        .find(|plate| !plate.gcode_path.is_empty())
                })
                .flatten()
        })
        .cloned()
        .unwrap_or_else(|| {
            issues.push(PackageIssue {
                severity: PackageIssueSeverity::Error,
                code: "plate_not_found",
                message: plate_index.map_or_else(
                    || "the package has no printable plate".into(),
                    |index| format!("plate {index} is not present or is not printable"),
                ),
            });
            PlateManifest {
                index: plate_index.unwrap_or(1),
                ..PlateManifest::default()
            }
        });
    let names = derive_job_names(source, display_name, selected_plate.name.as_deref());
    let filament_mapping = inventory.map(|inventory| {
        let mapping = reconcile_filaments(&selected_plate, inventory);
        if mapping.status != MappingStatus::Exact {
            // Without an AMS the printer feeds from its spool holder (trays
            // 254 and 255) whatever the slice names, so nothing can be chosen.
            let has_ams = inventory
                .units
                .iter()
                .flat_map(|unit| &unit.trays)
                .any(|tray| tray.tray_index.is_some_and(|index| index < 254));
            issues.push(PackageIssue {
                severity: if has_ams {
                    PackageIssueSeverity::Error
                } else {
                    PackageIssueSeverity::Warning
                },
                code: "filament_mapping_unresolved",
                message: "the sliced filaments could not be mapped uniquely to loaded trays".into(),
            });
        } else if mapping
            .assignments
            .iter()
            .any(|assignment| assignment.color_mismatch)
        {
            issues.push(PackageIssue {
                severity: PackageIssueSeverity::Warning,
                code: "filament_color_mismatch",
                message: "a filament is mapped to the only loaded tray of its material, whose color differs from the slice".into(),
            });
        }
        mapping
    });
    if !selected_plate.filaments.is_empty() && inventory.is_none() {
        issues.push(PackageIssue {
            severity: PackageIssueSeverity::Warning,
            code: "filament_inventory_unavailable",
            message: "filament requirements were found but no live AMS inventory was supplied"
                .into(),
        });
    }
    let ready = package.sliced
        && !selected_plate.gcode_path.is_empty()
        && !issues
            .iter()
            .any(|issue| issue.severity == PackageIssueSeverity::Error);
    Ok(PrintPreflight {
        package,
        selected_plate,
        names,
        filament_mapping,
        issues,
        ready,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;
    use zip::{ZipWriter, write::SimpleFileOptions};

    use crate::moonraker::{AmsTray, AmsUnit};

    use super::*;

    fn package() -> NamedTempFile {
        let mut file = NamedTempFile::new().unwrap();
        {
            let mut writer = ZipWriter::new(file.as_file_mut());
            writer
                .start_file("Metadata/plate_2.gcode", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"G28").unwrap();
            writer
                .start_file("Metadata/slice_info.config", SimpleFileOptions::default())
                .unwrap();
            writer
                .write_all(
                    br##"<config><plate>
                        <metadata key="index" value="2"/>
                        <metadata key="filament_maps" value="1 1 1"/>
                        <filament id="2" tray_info_idx="GFA00" type="PLA" color="#FFFFFF"/>
                    </plate></config>"##,
                )
                .unwrap();
            writer.finish().unwrap();
        }
        file
    }

    #[test]
    fn composes_package_names_plate_and_exact_mapping() {
        let source = package();
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![AmsTray {
                    tray_index: Some(3),
                    tray_info_id: Some("GFA00".into()),
                    color: Some("FFFFFFFF".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let preflight = preflight_print_package(
            source.path(),
            Some("Customer part"),
            Some(2),
            Some(&inventory),
        )
        .unwrap();
        assert!(preflight.ready);
        assert_eq!(preflight.names.display_name, "Customer part");
        assert_eq!(preflight.selected_plate.filaments[0].index, 1);
        assert_eq!(
            preflight.filament_mapping.unwrap().ams_mapping,
            vec![-1, 3, -1]
        );
    }

    #[test]
    fn unmatched_filament_blocks_only_when_an_ams_could_feed_it() {
        let source = package();
        let mut inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                id: 254,
                trays: vec![AmsTray {
                    tray_index: Some(254),
                    tray_info_id: Some("GFL99".into()),
                    color: Some("000000FF".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let holder_only =
            preflight_print_package(source.path(), None, Some(2), Some(&inventory)).unwrap();
        assert!(holder_only.ready);
        assert_eq!(holder_only.issues[0].code, "filament_mapping_unresolved");
        assert_eq!(
            holder_only.issues[0].severity,
            PackageIssueSeverity::Warning
        );

        inventory.units[0].trays[0].tray_index = Some(0);
        let with_ams =
            preflight_print_package(source.path(), None, Some(2), Some(&inventory)).unwrap();
        assert!(!with_ams.ready);
        assert_eq!(with_ams.issues[0].severity, PackageIssueSeverity::Error);
    }

    #[test]
    fn another_color_of_the_sliced_material_is_a_warning_not_a_refusal() {
        let source = package();
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![AmsTray {
                    tray_index: Some(0),
                    tray_info_id: Some("GFA00".into()),
                    color: Some("000000FF".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let preflight =
            preflight_print_package(source.path(), None, Some(2), Some(&inventory)).unwrap();
        assert!(preflight.ready);
        assert_eq!(preflight.issues[0].code, "filament_color_mismatch");
        assert_eq!(preflight.issues[0].severity, PackageIssueSeverity::Warning);
        assert_eq!(
            preflight.filament_mapping.unwrap().ams_mapping,
            vec![-1, 0, -1]
        );
    }

    #[test]
    fn missing_plate_is_a_blocking_preflight_issue() {
        let source = package();
        let preflight = preflight_print_package(source.path(), None, Some(1), None).unwrap();
        assert!(!preflight.ready);
        assert!(
            preflight
                .issues
                .iter()
                .any(|issue| issue.code == "plate_not_found")
        );
    }
}
