//! Safe, read-only inspection of sliced Bambu-compatible 3MF print packages.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};
use serde::Serialize;
use thiserror::Error;
use zip::ZipArchive;

const MAX_PACKAGE_SIZE: u64 = 1 << 30;
const MAX_ENTRIES: usize = 10_000;
const MAX_EXPANDED_SIZE: u64 = 4 << 30;
const MAX_METADATA_SIZE: u64 = 8 << 20;
const MODEL_SETTINGS_PATH: &str = "Metadata/model_settings.config";
const SLICE_INFO_PATH: &str = "Metadata/slice_info.config";
/// Bambu Studio's `MAX_PHYSICAL_FILAMENT_COUNT`.
pub(super) const MAX_PROJECT_FILAMENTS: u32 = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageIssueSeverity {
    Warning,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageIssue {
    pub severity: PackageIssueSeverity,
    pub code: &'static str,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilamentRequirement {
    /// Zero-based position among the project's filaments.
    pub index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nozzle_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_info_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_grams: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlateObject {
    pub identify_id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlateManifest {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<PlateObject>,
    pub index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub gcode_path: String,
    pub thumbnail_paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_grams: Option<f64>,
    /// Filaments configured in the project, including those this plate does
    /// not use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_filament_count: Option<u32>,
    pub filaments: Vec<FilamentRequirement>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintPackage {
    pub source: PathBuf,
    pub source_file_name: String,
    pub size_bytes: u64,
    pub sliced: bool,
    pub plates: Vec<PlateManifest>,
    pub metadata_entries: BTreeMap<String, u64>,
    pub issues: Vec<PackageIssue>,
}

impl PrintPackage {
    #[must_use]
    pub fn is_printable(&self) -> bool {
        self.sliced
            && !self
                .issues
                .iter()
                .any(|issue| issue.severity == PackageIssueSeverity::Error)
    }

    #[must_use]
    pub fn plate(&self, index: u32) -> Option<&PlateManifest> {
        self.plates.iter().find(|plate| plate.index == index)
    }
}

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("print package is not a regular file")]
    NotAFile,
    #[error("print package exceeds the 1 GiB inspection limit")]
    TooLarge,
    #[error("print package could not be opened")]
    Io,
    #[error("print package is not a valid 3MF archive")]
    InvalidArchive,
    #[error("print package contains an unsafe archive path")]
    UnsafePath,
    #[error("print package contains duplicate archive paths")]
    DuplicatePath,
    #[error("print package exceeds archive safety limits")]
    ArchiveLimit,
    #[error("print package metadata is invalid")]
    InvalidMetadata,
}

/// Inspects a Bambu/Orca-style 3MF without extracting files to disk.
pub fn inspect_print_package(path: &Path) -> Result<PrintPackage, PackageError> {
    let metadata = path.metadata().map_err(|_| PackageError::Io)?;
    if !metadata.is_file() {
        return Err(PackageError::NotAFile);
    }
    if metadata.len() > MAX_PACKAGE_SIZE {
        return Err(PackageError::TooLarge);
    }
    let source_file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or(PackageError::NotAFile)?
        .to_owned();
    let file = File::open(path).map_err(|_| PackageError::Io)?;
    let mut archive = ZipArchive::new(file).map_err(|_| PackageError::InvalidArchive)?;
    if archive.len() > MAX_ENTRIES {
        return Err(PackageError::ArchiveLimit);
    }

    let mut paths = BTreeSet::new();
    let mut metadata_entries = BTreeMap::new();
    let mut expanded = 0_u64;
    let mut plate_paths: BTreeMap<u32, PlateManifest> = BTreeMap::new();
    let mut slice_info = None;
    let mut model_settings = None;

    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|_| PackageError::InvalidArchive)?;
        let enclosed = entry.enclosed_name().ok_or(PackageError::UnsafePath)?;
        let name = enclosed.to_string_lossy().replace('\\', "/");
        if !paths.insert(name.clone()) {
            return Err(PackageError::DuplicatePath);
        }
        expanded = expanded
            .checked_add(entry.size())
            .filter(|size| *size <= MAX_EXPANDED_SIZE)
            .ok_or(PackageError::ArchiveLimit)?;
        if name.starts_with("Metadata/") {
            metadata_entries.insert(name.clone(), entry.size());
        }
        if name == MODEL_SETTINGS_PATH {
            model_settings = Some(index);
        }
        if name == SLICE_INFO_PATH {
            slice_info = Some(index);
        }
        if let Some((plate, suffix)) = plate_entry(&name) {
            let manifest = plate_paths.entry(plate).or_insert_with(|| PlateManifest {
                index: plate,
                ..PlateManifest::default()
            });
            match suffix {
                "gcode" => manifest.gcode_path = name,
                "png" => manifest.thumbnail_paths.push(name),
                _ => {}
            }
        }
    }

    if let Some(index) = slice_info {
        let xml = read_metadata_entry(&mut archive, index)?;
        apply_slice_info(&mut plate_paths, &xml)?;
    }

    // Optional labels must never make a valid slice unprintable.
    if let Some(index) = model_settings
        && let Ok(xml) = read_metadata_entry(&mut archive, index)
        && let Ok(names) = plate_names(&xml)
    {
        for (index, name) in names {
            if let Some(plate) = plate_paths.get_mut(&index) {
                plate.name = Some(name);
            }
        }
    }

    let mut plates = plate_paths
        .into_values()
        .filter(|plate| !plate.gcode_path.is_empty() || !plate.thumbnail_paths.is_empty())
        .collect::<Vec<_>>();
    plates.sort_by_key(|plate| plate.index);
    let sliced = plates.iter().any(|plate| !plate.gcode_path.is_empty());
    let mut issues = Vec::new();
    if !sliced {
        issues.push(PackageIssue {
            severity: PackageIssueSeverity::Error,
            code: "package_not_sliced",
            message: "the 3MF contains no Metadata/plate_N.gcode entry".into(),
        });
    }
    for plate in &plates {
        if plate.gcode_path.is_empty() {
            issues.push(PackageIssue {
                severity: PackageIssueSeverity::Warning,
                code: "plate_not_sliced",
                message: format!("plate {} contains no embedded G-code", plate.index),
            });
        }
    }

    Ok(PrintPackage {
        source: path.to_owned(),
        source_file_name,
        size_bytes: metadata.len(),
        sliced,
        plates,
        metadata_entries,
        issues,
    })
}

fn plate_entry(name: &str) -> Option<(u32, &str)> {
    let rest = name.strip_prefix("Metadata/plate_")?;
    let (number, suffix) = rest.split_once('.')?;
    let plate = number.parse().ok()?;
    matches!(suffix, "gcode" | "png").then_some((plate, suffix))
}

fn read_metadata_entry(
    archive: &mut ZipArchive<File>,
    index: usize,
) -> Result<Vec<u8>, PackageError> {
    let entry = archive
        .by_index(index)
        .map_err(|_| PackageError::InvalidMetadata)?;
    if entry.size() > MAX_METADATA_SIZE {
        return Err(PackageError::ArchiveLimit);
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .take(MAX_METADATA_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PackageError::Io)?;
    Ok(bytes)
}

fn plate_names(xml: &[u8]) -> Result<BTreeMap<u32, String>, PackageError> {
    let mut reader = Reader::from_reader(xml);
    let mut names = BTreeMap::new();
    let mut block = None;
    loop {
        match reader
            .read_event()
            .map_err(|_| PackageError::InvalidMetadata)?
        {
            Event::Start(tag) if tag.local_name().as_ref() == "plate" => block = Some((None, None)),
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "metadata" => {
                let Some((id, name)) = &mut block else {
                    continue;
                };
                match attribute(&tag, "key")?.as_deref() {
                    Some("plater_id") => {
                        *id = attribute(&tag, "value")?.and_then(|value| value.parse::<u32>().ok())
                    }
                    Some("plater_name") => {
                        *name = attribute(&tag, "value")?.filter(|value| {
                            value.len() <= 256 && !value.chars().any(char::is_control)
                        })
                    }
                    _ => {}
                }
            }
            Event::End(tag) if tag.local_name().as_ref() == "plate" => {
                if let Some((Some(id), Some(name))) = block.take()
                    && names.insert(id, name).is_some()
                {
                    return Err(PackageError::InvalidMetadata);
                }
            }
            Event::Eof if block.is_none() => return Ok(names),
            Event::Eof => return Err(PackageError::InvalidMetadata),
            _ => {}
        }
    }
}

/// Reads the per-plate slicing results Bambu Studio writes to
/// `Metadata/slice_info.config`: one `<plate>` per sliced plate, holding
/// `<metadata key value>` pairs and one `<filament>` per filament it uses.
fn apply_slice_info(
    plates: &mut BTreeMap<u32, PlateManifest>,
    xml: &[u8],
) -> Result<(), PackageError> {
    let mut reader = Reader::from_reader(xml);
    let mut block: Option<(Option<u32>, PlateManifest)> = None;
    loop {
        match reader
            .read_event()
            .map_err(|_| PackageError::InvalidMetadata)?
        {
            Event::Start(tag) if tag.local_name().as_ref() == "plate" => {
                block = Some((None, PlateManifest::default()));
            }
            Event::Start(tag) | Event::Empty(tag) => {
                let Some((index, plate)) = &mut block else {
                    continue;
                };
                match tag.local_name().as_ref() {
                    "metadata" => {
                        let value = attribute(&tag, "value")?.unwrap_or_default();
                        match attribute(&tag, "key")?.as_deref() {
                            Some("index") => *index = value.parse().ok(),
                            Some("prediction") => {
                                plate.estimated_seconds =
                                    non_negative(&value).map(|seconds| seconds as u64);
                            }
                            Some("weight") => plate.estimated_grams = non_negative(&value),
                            // One entry per project filament, used or not.
                            Some("filament_maps") => {
                                plate.project_filament_count =
                                    u32::try_from(value.split_whitespace().count())
                                        .ok()
                                        .filter(|count| *count > 0)
                                        .map(|count| count.min(MAX_PROJECT_FILAMENTS));
                            }
                            _ => {}
                        }
                    }
                    "object" => {
                        if attribute(&tag, "skipped")?.as_deref() != Some("true")
                            && let Some(identify_id) = attribute(&tag, "identify_id")?
                                .and_then(|id| id.parse::<u32>().ok())
                        {
                            plate.objects.push(PlateObject {
                                identify_id,
                                name: attribute(&tag, "name")?,
                            });
                        }
                    }
                    "filament" => {
                        // The file numbers filaments from 1 and lists only the used ones.
                        let position = attribute(&tag, "id")?
                            .and_then(|id| id.parse::<u32>().ok())
                            .filter(|id| (1..=MAX_PROJECT_FILAMENTS).contains(id))
                            .map(|id| id - 1)
                            .filter(|position| {
                                plate.filaments.iter().all(|other| other.index != *position)
                            })
                            .ok_or(PackageError::InvalidMetadata)?;
                        plate.filaments.push(FilamentRequirement {
                            index: position,
                            nozzle_index: None,
                            tray_info_id: attribute(&tag, "tray_info_idx")?,
                            filament_type: attribute(&tag, "type")?,
                            color: attribute(&tag, "color")?,
                            used_grams: attribute(&tag, "used_g")?
                                .as_deref()
                                .and_then(non_negative),
                        });
                    }
                    _ => {}
                }
            }
            Event::End(tag) if tag.local_name().as_ref() == "plate" => {
                if let Some((Some(index), sliced)) = block.take()
                    && let Some(plate) = plates.get_mut(&index)
                {
                    plate.estimated_seconds = sliced.estimated_seconds;
                    plate.estimated_grams = sliced.estimated_grams;
                    plate.project_filament_count = sliced.project_filament_count;
                    plate.filaments = sliced.filaments;
                    plate.objects = sliced.objects;
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

fn attribute(tag: &BytesStart, name: &str) -> Result<Option<String>, PackageError> {
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(|_| PackageError::InvalidMetadata)?;
        if attribute.key.local_name().as_ref() == name {
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|_| PackageError::InvalidMetadata)?;
            return Ok(Some(value.trim().to_owned()).filter(|value| !value.is_empty()));
        }
    }
    Ok(None)
}

fn non_negative(value: &str) -> Option<f64> {
    value
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite() && *number >= 0.0)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    fn package(entries: &[(&str, &[u8])]) -> NamedTempFile {
        let mut file = NamedTempFile::new().unwrap();
        {
            let mut writer = ZipWriter::new(file.as_file_mut());
            for (name, contents) in entries {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(contents).unwrap();
            }
            writer.finish().unwrap();
        }
        file
    }

    /// Hand-written in the shape Bambu Studio's `slice_info.config` writer
    /// emits: a three-filament project whose plates use different subsets.
    const SLICE_INFO: &[u8] = br##"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <header>
    <header_item key="X-BBL-Client-Type" value="slicer"/>
  </header>
  <plate>
    <metadata key="index" value="1"/>
    <metadata key="prediction" value="1800"/>
    <metadata key="weight" value="12.50"/>
    <metadata key="filament_maps" value="1 1 1"/>
    <object identify_id="7" name="Bracket &amp; clip" skipped="false" />
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#101010" used_m="1.50" used_g="4.50"/>
    <filament id="3" tray_info_idx="GFG00" type="PETG" color="#F0F0F0" used_m="2.60" used_g="8.00"/>
    <warning msg="bed_temperature_too_high" level="1" error_code ="1000C001"  />
  </plate>
  <plate>
    <metadata key="index" value="2"/>
    <metadata key="prediction" value="300"/>
    <metadata key="weight" value="1.25"/>
    <metadata key="filament_maps" value="1 1 1"/>
    <filament id="2" tray_info_idx="" type="PLA" color="#C02020" used_m="0.40" used_g="1.25"/>
  </plate>
</config>
"##;

    #[test]
    fn optional_labels_match_plate_ids_and_objects_keep_slicer_ids() {
        let labels=br#"<config><plate><metadata key="plater_name" value=" Bracket &amp; clip "/><metadata key="plater_id" value="2"/></plate></config>"#;
        let file = package(&[
            ("Metadata/plate_1.gcode", b"G28"),
            ("Metadata/plate_2.gcode", b"G28"),
            (SLICE_INFO_PATH, SLICE_INFO),
            (MODEL_SETTINGS_PATH, labels),
        ]);
        let package_info = inspect_print_package(file.path()).unwrap();
        let plates = package_info.plates;
        assert_eq!(plates[0].name, None);
        assert_eq!(plates[1].name.as_deref(), Some("Bracket & clip"));
        assert_eq!(plates[0].objects[0].identify_id, 7);
        assert_eq!(plates[0].objects[0].name.as_deref(), Some("Bracket & clip"));
        let broken = package(&[
            ("Metadata/plate_1.gcode", b"G28"),
            (MODEL_SETTINGS_PATH, b"<plate></oops>"),
        ]);
        assert!(inspect_print_package(broken.path()).unwrap().is_printable());
    }

    #[test]
    fn inspects_sliced_multiplate_package() {
        let file = package(&[
            ("Metadata/plate_1.gcode", b"G28"),
            ("Metadata/plate_1.png", b"png"),
            (
                "Metadata/plate_1.json",
                br##"{"filament_colors":["#101010","#F0F0F0"],"filament_ids":[0,2],"version":2}"##,
            ),
            ("Metadata/plate_2.gcode", b"G28"),
            (SLICE_INFO_PATH, SLICE_INFO),
        ]);
        let result = inspect_print_package(file.path()).unwrap();
        assert!(result.is_printable());
        assert_eq!(result.plates.len(), 2);
        let plate = result.plate(1).unwrap();
        assert_eq!(plate.estimated_seconds, Some(1800));
        assert_eq!(plate.estimated_grams, Some(12.5));
        assert_eq!(plate.project_filament_count, Some(3));
        assert_eq!(
            plate.filaments,
            [
                FilamentRequirement {
                    index: 0,
                    nozzle_index: None,
                    tray_info_id: Some("GFA00".into()),
                    filament_type: Some("PLA".into()),
                    color: Some("#101010".into()),
                    used_grams: Some(4.5),
                },
                FilamentRequirement {
                    index: 2,
                    nozzle_index: None,
                    tray_info_id: Some("GFG00".into()),
                    filament_type: Some("PETG".into()),
                    color: Some("#F0F0F0".into()),
                    used_grams: Some(8.0),
                },
            ]
        );
        let plate = result.plate(2).unwrap();
        assert_eq!(plate.estimated_seconds, Some(300));
        assert_eq!(plate.filaments.len(), 1);
        assert_eq!(plate.filaments[0].index, 1);
        assert_eq!(plate.filaments[0].tray_info_id, None);
    }

    #[test]
    fn reports_unsliced_package_without_treating_it_as_an_archive_error() {
        let file = package(&[
            ("3D/3dmodel.model", b"model"),
            (SLICE_INFO_PATH, b"<config><header/></config>"),
        ]);
        let result = inspect_print_package(file.path()).unwrap();
        assert!(!result.is_printable());
        assert_eq!(result.issues[0].code, "package_not_sliced");
    }

    #[test]
    fn rejects_invalid_slice_info() {
        for slice_info in [
            &b"<config><plate></config>"[..],
            br#"<config><plate><filament type="PLA"/></plate></config>"#,
            br#"<config><plate><filament id="0"/></plate></config>"#,
            br#"<config><plate><filament id="33"/></plate></config>"#,
            br#"<config><plate><filament id="1"/><filament id="1"/></plate></config>"#,
        ] {
            let file = package(&[
                ("Metadata/plate_1.gcode", b"G28"),
                (SLICE_INFO_PATH, slice_info),
            ]);
            assert!(
                matches!(
                    inspect_print_package(file.path()),
                    Err(PackageError::InvalidMetadata)
                ),
                "{}",
                String::from_utf8_lossy(slice_info)
            );
        }
    }
}
