use std::{cmp::Ordering, collections::BTreeMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::firmware_updates::{
    FirmwareEvidenceRole, FirmwareEvidenceSource, FirmwareUpdateAvailability,
    FirmwareUpdateComponent, FirmwareUpdateComponentKind, FirmwareUpdateIssue,
    FirmwareUpdateReport, FirmwareUpdateSource, FirmwareVersionEvidence, MAX_COMPONENT_ID_BYTES,
    MAX_COMPONENT_LABEL_BYTES, MAX_VERSION_BYTES, bounded_provider_text, provider_data_truncated,
};

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareVersion {
    pub raw: String,
    pub numeric: Vec<u64>,
    pub suffix: Option<String>,
}

impl FirmwareVersion {
    pub fn parse(raw: impl Into<String>) -> Self {
        let raw = raw.into();
        let trimmed = raw.trim();
        let split = trimmed.find(|character: char| character != '.' && !character.is_ascii_digit());
        let (numbers, suffix) = split.map_or((trimmed, None), |index| {
            (&trimmed[..index], Some(trimmed[index..].to_owned()))
        });
        let numeric = numbers
            .split('.')
            .filter(|part| !part.is_empty())
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default();
        Self {
            raw,
            numeric,
            suffix,
        }
    }

    pub fn numeric_cmp(&self, other: &Self) -> Ordering {
        let length = self.numeric.len().max(other.numeric.len());
        (0..length)
            .map(|index| {
                self.numeric
                    .get(index)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&other.numeric.get(index).copied().unwrap_or(0))
            })
            .find(|ordering| *ordering != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareModule {
    pub name: String,
    pub software: FirmwareVersion,
    pub hardware: Option<String>,
    pub serial: Option<String>,
    pub project: Option<String>,
    /// Marketing name reported by modern firmware, for example
    /// `Bambu Lab P2S` on the `ota` module or `AMS 2 Pro (1)` on an
    /// accessory. Legacy firmware sends an empty string instead.
    pub product: Option<String>,
    pub unknown: BTreeMap<String, Value>,
}

/// Module types that belong to attached hardware rather than to the printer.
/// An `n3f/0` reports `AMS 2 Pro (1)` in the same `product_name` field the
/// printer uses for its own marketing name.
const ACCESSORY_TYPES: &[&str] = &[
    "ams", "ams_f1", "n3f", "n3s", "n10a", "n11a", "ahb", "ahbc", "eef", "aps", "ht",
];

impl FirmwareModule {
    /// Reading a model name from an accessory makes an A1 with an AMS Lite
    /// identify as its own filament changer.
    pub fn is_accessory(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        // Older firmware appends the unit index (`n3f/0`); newer firmware can
        // send the bare type and put the index in a separate `id`.
        let kind = name.split('/').next().unwrap_or_default();
        // Rack hotends are `he0`, `he1`, and so on.
        ACCESSORY_TYPES.contains(&kind)
            || kind
                .strip_prefix("he")
                .is_some_and(|slot| slot.bytes().all(|byte| byte.is_ascii_digit()))
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareInventory {
    pub modules: Vec<FirmwareModule>,
}

impl FirmwareInventory {
    pub fn from_version_info(info: &Value) -> Self {
        let modules = info
            .get("module")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .filter_map(|module| {
                let name = module.get("name")?.as_str()?.to_owned();
                let software = FirmwareVersion::parse(
                    module
                        .get("sw_ver")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                );
                let known = [
                    "name",
                    "sw_ver",
                    "hw_ver",
                    "sn",
                    "project_name",
                    "product_name",
                ];
                let unknown = module
                    .iter()
                    .filter(|(key, _)| !known.contains(&key.as_str()))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                Some(FirmwareModule {
                    name,
                    software,
                    hardware: module
                        .get("hw_ver")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    serial: module.get("sn").and_then(Value::as_str).map(str::to_owned),
                    project: named(module, "project_name"),
                    product: named(module, "product_name"),
                    unknown,
                })
            })
            .collect();
        Self { modules }
    }

    pub fn software(&self, name: &str) -> Option<&FirmwareVersion> {
        self.modules
            .iter()
            .find(|module| module.name == name)
            .map(|module| &module.software)
    }
}

/// Legacy firmware sends `"product_name": ""` on modules it has no marketing
/// name for, so an empty value is absence rather than a name.
fn named(module: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    module
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// A module can list its own update target in the inventory. Bambu Studio
/// reads `sw_new_ver`, and lets `new_ver` replace it on firmware that also
/// sends `visible`; neither is a `FirmwareModule` field, so both are read from
/// the keys the inventory retained.
fn module_target(module: &FirmwareModule) -> Option<&str> {
    let field = |key| module.unknown.get(key).and_then(Value::as_str);
    module
        .unknown
        .contains_key("visible")
        .then(|| field("new_ver"))
        .flatten()
        .or_else(|| field("sw_new_ver"))
        .filter(|value| meaningful_version(value))
}

/// Builds a conservative update report from an accumulated Bambu status
/// snapshot and the separately queried per-module inventory. An absent target
/// is deliberately unknown: it is not proof that the printer refreshed its
/// cloud-backed firmware catalogue.
pub fn update_report(status: &Value, inventory: &FirmwareInventory) -> FirmwareUpdateReport {
    let mut components = BTreeMap::new();
    let mut issues = Vec::new();
    let mut truncated = false;
    // A report without `print` or `upgrade_state` advertises nothing there.
    let empty = serde_json::Map::new();
    let print = status
        .get("print")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let upgrade = print
        .get("upgrade_state")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let required = [print, upgrade].into_iter().any(|fields| {
        fields
            .get("force_upgrade")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    });

    for module in &inventory.modules {
        let (id, id_truncated) = bounded_provider_text(&module.name, MAX_COMPONENT_ID_BYTES);
        if id.is_empty() {
            continue;
        }
        let label_source = module
            .product
            .as_deref()
            .or(module.project.as_deref())
            .unwrap_or(&module.name);
        let (label, label_truncated) =
            bounded_provider_text(label_source, MAX_COMPONENT_LABEL_BYTES);
        let (version, version_truncated) =
            bounded_provider_text(&module.software.raw, MAX_VERSION_BYTES);
        truncated |= id_truncated || label_truncated || version_truncated;
        components.insert(
            id.to_ascii_lowercase(),
            FirmwareUpdateComponent {
                kind: component_kind(&id),
                id,
                label,
                current_version: (!version.is_empty()).then_some(version.clone()),
                available_version: None,
                availability: FirmwareUpdateAvailability::Unknown,
                required: false,
                serial: module
                    .serial
                    .as_deref()
                    .map(str::trim)
                    .filter(|serial| super::validate_serial(serial).is_ok())
                    .map(str::to_owned),
                evidence: if version.is_empty() {
                    Vec::new()
                } else {
                    vec![FirmwareVersionEvidence {
                        source: FirmwareEvidenceSource::BambuLanInventory,
                        role: FirmwareEvidenceRole::Installed,
                        version: Some(version.clone()),
                        required: false,
                    }]
                },
            },
        );
        if let Some(target) = module_target(module) {
            merge_target(
                &mut components,
                &module.name,
                label_source,
                Some(target),
                None,
                required,
                &mut issues,
                &mut truncated,
            );
        }
    }

    if let Some(entries) = upgrade.get("new_ver_list").and_then(Value::as_array) {
        for entry in entries.iter().filter_map(Value::as_object) {
            let target = entry
                .get("new_ver")
                .and_then(Value::as_str)
                .filter(|value| meaningful_version(value));
            let Some(target) = target else {
                continue;
            };
            let id = ["name", "module", "dev_model_name"]
                .into_iter()
                .find_map(|key| entry.get(key).and_then(Value::as_str))
                .filter(|value| !value.trim().is_empty());
            let Some(id) = id else {
                push_issue(
                    &mut issues,
                    FirmwareUpdateIssue {
                        code: "updateTargetMissingModule",
                        message: "The printer advertised an update without a module identifier.",
                    },
                );
                continue;
            };
            let label = entry
                .get("product_name")
                .and_then(Value::as_str)
                .unwrap_or(id);
            merge_target(
                &mut components,
                id,
                label,
                Some(target),
                entry.get("cur_ver").and_then(Value::as_str),
                required,
                &mut issues,
                &mut truncated,
            );
        }
    }

    for (field, id, label) in [
        ("ota_new_version_number", "ota", "Printer firmware"),
        ("ams_new_version_number", "ams", "AMS firmware"),
        ("ahb_new_version_number", "ahb", "AHB firmware"),
        ("ext_new_version_number", "ext", "Extension firmware"),
    ] {
        let target = upgrade
            .get(field)
            .and_then(Value::as_str)
            .filter(|value| meaningful_version(value));
        if let Some(target) = target {
            merge_target(
                &mut components,
                id,
                label,
                Some(target),
                None,
                required,
                &mut issues,
                &mut truncated,
            );
        }
    }

    if required
        && !components
            .values()
            .any(|component| component.available_version.is_some())
    {
        merge_target(
            &mut components,
            "ota",
            "Printer firmware",
            None,
            None,
            true,
            &mut issues,
            &mut truncated,
        );
    }

    finish_report(components, issues, truncated)
}

/// Adds the read-only `upgrade.get_history` catalogue to an existing LAN
/// report. History is treated as a device catalogue, not as proof that the
/// printer has accepted or staged an update.
pub fn merge_history_report(
    mut report: FirmwareUpdateReport,
    history: &Value,
) -> FirmwareUpdateReport {
    let mut components = report
        .components
        .drain(..)
        .map(|component| (component.id.to_ascii_lowercase(), component))
        .collect::<BTreeMap<_, _>>();
    let mut issues = report.issues;
    let mut truncated = false;

    let Some(upgrade) = history.get("upgrade").and_then(Value::as_object) else {
        return FirmwareUpdateReport::from_components(
            report.source,
            components.into_values().collect(),
            issues,
        );
    };
    let firmware_optional = upgrade
        .get("firmware_optional")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    for entry in firmware_optional {
        let Some(firmware) = entry.get("firmware").and_then(Value::as_object) else {
            continue;
        };
        let Some(version) = firmware.get("version").and_then(Value::as_str) else {
            continue;
        };
        merge_catalogue_target(
            &mut components,
            "ota",
            "Printer firmware",
            version,
            false,
            &mut issues,
            &mut truncated,
        );
        for ams in entry
            .get("ams")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(ams_object) = ams.as_object() else {
                continue;
            };
            let id = ["device_id", "dev_model_name", "address"]
                .into_iter()
                .find_map(|key| ams_object.get(key).and_then(Value::as_str))
                .filter(|value| !value.trim().is_empty());
            let Some(id) = id else { continue };
            let label = ams_object
                .get("dev_model_name")
                .and_then(Value::as_str)
                .unwrap_or(id);
            for firmware in ams_object
                .get("firmware")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(version) = firmware.get("version").and_then(Value::as_str) else {
                    continue;
                };
                merge_catalogue_target(
                    &mut components,
                    id,
                    label,
                    version,
                    false,
                    &mut issues,
                    &mut truncated,
                );
            }
        }
    }
    if truncated {
        push_issue(&mut issues, provider_data_truncated());
    }
    FirmwareUpdateReport::from_components(report.source, components.into_values().collect(), issues)
}

/// Adds a public stable release candidate without replacing a printer-owned
/// advertisement. Public catalogue evidence is informational when the two
/// sources disagree.
pub fn merge_public_catalogue_report(
    mut report: FirmwareUpdateReport,
    version: &str,
) -> FirmwareUpdateReport {
    let mut components = report
        .components
        .drain(..)
        .map(|component| (component.id.to_ascii_lowercase(), component))
        .collect::<BTreeMap<_, _>>();
    let mut issues = report.issues;
    let mut truncated = false;
    merge_public_target(
        &mut components,
        "ota",
        "Printer firmware",
        version,
        &mut issues,
        &mut truncated,
    );
    if truncated {
        push_issue(&mut issues, provider_data_truncated());
    }
    FirmwareUpdateReport::from_components(report.source, components.into_values().collect(), issues)
}

fn merge_public_target(
    components: &mut BTreeMap<String, FirmwareUpdateComponent>,
    raw_id: &str,
    raw_label: &str,
    raw_target: &str,
    issues: &mut Vec<FirmwareUpdateIssue>,
    truncated: &mut bool,
) {
    let (id, id_truncated) = bounded_provider_text(raw_id, MAX_COMPONENT_ID_BYTES);
    let (label, label_truncated) = bounded_provider_text(raw_label, MAX_COMPONENT_LABEL_BYTES);
    let (target, version_truncated) = bounded_provider_text(raw_target, MAX_VERSION_BYTES);
    *truncated |= id_truncated || label_truncated || version_truncated;
    if target.is_empty() || !meaningful_version(&target) {
        return;
    }
    let key = id.to_ascii_lowercase();
    let component = components
        .entry(key)
        .or_insert_with(|| FirmwareUpdateComponent {
            kind: component_kind(&id),
            id,
            label,
            current_version: None,
            available_version: None,
            availability: FirmwareUpdateAvailability::Unknown,
            required: false,
            serial: None,
            evidence: Vec::new(),
        });
    component.evidence.push(FirmwareVersionEvidence {
        source: FirmwareEvidenceSource::BambuPublicCatalogue,
        role: FirmwareEvidenceRole::PublicStable,
        version: Some(target.clone()),
        required: false,
    });
    let Some(current) = component.current_version.as_deref() else {
        return;
    };
    let current = FirmwareVersion::parse(current);
    let target_version = FirmwareVersion::parse(&target);
    if current.numeric.is_empty() || target_version.numeric.is_empty() {
        push_issue(
            issues,
            FirmwareUpdateIssue {
                code: "uncomparablePublicVersion",
                message: "A public catalogue version could not be compared safely.",
            },
        );
        return;
    }
    match target_version.numeric_cmp(&current) {
        Ordering::Greater | Ordering::Equal => {}
        Ordering::Less => push_issue(
            issues,
            FirmwareUpdateIssue {
                code: "publicTargetNotNewer",
                message: "The public catalogue reported a version older than the installed version.",
            },
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_catalogue_target(
    components: &mut BTreeMap<String, FirmwareUpdateComponent>,
    raw_id: &str,
    raw_label: &str,
    raw_target: &str,
    required: bool,
    issues: &mut Vec<FirmwareUpdateIssue>,
    truncated: &mut bool,
) {
    let (id, id_truncated) = bounded_provider_text(raw_id, MAX_COMPONENT_ID_BYTES);
    let (label, label_truncated) = bounded_provider_text(raw_label, MAX_COMPONENT_LABEL_BYTES);
    let (target, version_truncated) = bounded_provider_text(raw_target, MAX_VERSION_BYTES);
    *truncated |= id_truncated || label_truncated || version_truncated;
    if target.is_empty() || !meaningful_version(&target) {
        return;
    }
    let key = id.to_ascii_lowercase();
    let component = components
        .entry(key)
        .or_insert_with(|| FirmwareUpdateComponent {
            kind: component_kind(&id),
            id,
            label,
            current_version: None,
            available_version: None,
            availability: FirmwareUpdateAvailability::Unknown,
            required: false,
            serial: None,
            evidence: Vec::new(),
        });
    let _ = required;
    component.evidence.push(FirmwareVersionEvidence {
        source: FirmwareEvidenceSource::BambuLanHistory,
        role: FirmwareEvidenceRole::DeviceCatalogue,
        version: Some(target.clone()),
        required,
    });
    let comparison = component.current_version.as_deref().map(|current| {
        let current = FirmwareVersion::parse(current);
        let target_version = FirmwareVersion::parse(&target);
        if current.numeric.is_empty() || target_version.numeric.is_empty() {
            None
        } else {
            Some(target_version.numeric_cmp(&current))
        }
    });
    match (component.current_version.is_none(), comparison.flatten()) {
        (true, _) | (false, Some(Ordering::Greater)) | (false, Some(Ordering::Equal)) => {}
        (false, Some(Ordering::Less)) => push_issue(
            issues,
            FirmwareUpdateIssue {
                code: "historyTargetNotNewer",
                message: "The device catalogue reported a version older than the installed version.",
            },
        ),
        (false, None) => push_issue(
            issues,
            FirmwareUpdateIssue {
                code: "uncomparableHistoryVersion",
                message: "A device catalogue version could not be compared safely.",
            },
        ),
    }
}

fn component_kind(id: &str) -> FirmwareUpdateComponentKind {
    if id.eq_ignore_ascii_case("ota") {
        FirmwareUpdateComponentKind::PrinterFirmware
    } else {
        FirmwareUpdateComponentKind::AccessoryFirmware
    }
}

fn meaningful_version(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed != "0"
        && trimmed
            .split('.')
            .any(|part| part.parse::<u64>().is_ok_and(|number| number != 0))
}

#[allow(clippy::too_many_arguments)]
fn merge_target(
    components: &mut BTreeMap<String, FirmwareUpdateComponent>,
    raw_id: &str,
    raw_label: &str,
    raw_target: Option<&str>,
    raw_installed: Option<&str>,
    required: bool,
    issues: &mut Vec<FirmwareUpdateIssue>,
    truncated: &mut bool,
) {
    let (id, id_truncated) = bounded_provider_text(raw_id, MAX_COMPONENT_ID_BYTES);
    let (label, label_truncated) = bounded_provider_text(raw_label, MAX_COMPONENT_LABEL_BYTES);
    let (target, version_truncated) = raw_target.map_or((None, false), |target| {
        let (target, truncated) = bounded_provider_text(target, MAX_VERSION_BYTES);
        (Some(target), truncated)
    });
    *truncated |= id_truncated || label_truncated || version_truncated;
    let key = id.to_ascii_lowercase();
    let component = components
        .entry(key)
        .or_insert_with(|| FirmwareUpdateComponent {
            kind: component_kind(&id),
            id,
            label,
            current_version: None,
            available_version: None,
            availability: FirmwareUpdateAvailability::Unknown,
            required: false,
            serial: None,
            evidence: Vec::new(),
        });
    component.required |= required;
    // A `new_ver_list` entry names the version its target replaces. The module
    // inventory stays authoritative; this only fills a version it lacks.
    if component.current_version.is_none()
        && let Some(installed) = raw_installed.filter(|value| meaningful_version(value))
    {
        let (installed, installed_truncated) = bounded_provider_text(installed, MAX_VERSION_BYTES);
        *truncated |= installed_truncated;
        component.evidence.push(FirmwareVersionEvidence {
            source: FirmwareEvidenceSource::BambuLanAdvertisement,
            role: FirmwareEvidenceRole::Installed,
            version: Some(installed.clone()),
            required: false,
        });
        component.current_version = Some(installed);
    }
    if let Some(target) = target {
        component.available_version = Some(target.clone());
        component.evidence.push(FirmwareVersionEvidence {
            source: FirmwareEvidenceSource::BambuLanAdvertisement,
            role: FirmwareEvidenceRole::PrinterAdvertised,
            version: Some(target.clone()),
            required,
        });
        component.availability = match component.current_version.as_deref() {
            None => FirmwareUpdateAvailability::Available,
            Some(current) => {
                let current = FirmwareVersion::parse(current);
                let target = FirmwareVersion::parse(target);
                if current.numeric.is_empty() || target.numeric.is_empty() {
                    push_issue(
                        issues,
                        FirmwareUpdateIssue {
                            code: "uncomparableVersion",
                            message: "An advertised update version could not be compared safely.",
                        },
                    );
                    FirmwareUpdateAvailability::Unknown
                } else {
                    match target.numeric_cmp(&current) {
                        Ordering::Greater => FirmwareUpdateAvailability::Available,
                        Ordering::Equal => FirmwareUpdateAvailability::Unknown,
                        Ordering::Less => {
                            push_issue(
                                issues,
                                FirmwareUpdateIssue {
                                    code: "targetNotNewer",
                                    message: "The advertised target is older than the installed version.",
                                },
                            );
                            FirmwareUpdateAvailability::Unknown
                        }
                    }
                }
            }
        };
    }
    if component.required {
        component.availability = FirmwareUpdateAvailability::Available;
    }
}

fn push_issue(issues: &mut Vec<FirmwareUpdateIssue>, issue: FirmwareUpdateIssue) {
    if !issues.iter().any(|candidate| candidate.code == issue.code) {
        issues.push(issue);
    }
}

fn finish_report(
    components: BTreeMap<String, FirmwareUpdateComponent>,
    mut issues: Vec<FirmwareUpdateIssue>,
    truncated: bool,
) -> FirmwareUpdateReport {
    if truncated {
        push_issue(&mut issues, provider_data_truncated());
    }
    FirmwareUpdateReport::from_components(
        FirmwareUpdateSource::BambuMqtt,
        components.into_values().collect(),
        issues,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware_updates::FirmwareUpdateAssessment;
    use serde_json::json;

    #[test]
    fn preserves_all_modules_and_unknown_fields() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"ota","sw_ver":"01.08.00.00-beta1","hw_ver":"AP05","future":7},
            {"name":"n3f/0","sw_ver":"00.00.06.40"}
        ]}));
        assert_eq!(inventory.modules.len(), 2);
        assert_eq!(inventory.software("ota").unwrap().numeric, [1, 8, 0, 0]);
        assert_eq!(
            inventory.software("ota").unwrap().suffix.as_deref(),
            Some("-beta1")
        );
        assert_eq!(inventory.modules[0].unknown["future"], 7);
    }

    #[test]
    fn promotes_product_name_out_of_unknown_fields() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"ota","product_name":"Bambu Lab P2S","sw_ver":"01.02.00.00"},
            {"name":"esp32","product_name":"","hw_ver":"AP04"}
        ]}));
        assert_eq!(
            inventory.modules[0].product.as_deref(),
            Some("Bambu Lab P2S")
        );
        assert_eq!(inventory.modules[1].product, None);
        for module in &inventory.modules {
            assert!(!module.unknown.contains_key("product_name"));
        }
    }

    /// Legacy firmware blanks `project_name` on modules it has no name for.
    /// An empty label used to shadow the module name in the update report.
    #[test]
    fn an_empty_project_name_is_absence_not_a_label() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"ams_f1/0","project_name":"","hw_ver":"AMS_F102"}
        ]}));
        assert_eq!(inventory.modules[0].project, None);
        let report = update_report(&json!({}), &inventory);
        assert_eq!(report.components[0].label, "ams_f1/0");
    }

    /// Modern firmware names accessories only through `product_name`
    /// (H2D: `pc` → "Air Pump"); it outranks the legacy `project_name`.
    #[test]
    fn update_report_labels_modules_with_their_product_name() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"pc","product_name":"Air Pump","project_name":"legacy"},
            {"name":"mc","product_name":"","project_name":"Motion"},
            {"name":"tm","product_name":""}
        ]}));
        let report = update_report(&json!({}), &inventory);
        let labels = report
            .components
            .iter()
            .map(|component| (component.id.as_str(), component.label.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(labels, [("mc", "Motion"), ("pc", "Air Pump"), ("tm", "tm")]);
    }

    /// Modules without their own board (`ota`, `xm`) report `"sn": ""`;
    /// that is absence, not a serial worth showing.
    #[test]
    fn update_report_carries_module_serials_and_drops_blank_ones() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"ota","sw_ver":"01.08.00.00","sn":""},
            {"name":"n3f/0","sw_ver":"00.00.06.40","sn":" 19C06A552504488 "}
        ]}));
        let report = update_report(&json!({}), &inventory);
        let serial = |id: &str| {
            report
                .components
                .iter()
                .find(|component| component.id == id)
                .unwrap()
                .serial
                .as_deref()
        };
        assert_eq!(serial("n3f/0"), Some("19C06A552504488"));
        assert_eq!(serial("ota"), None);
    }

    #[test]
    fn identifies_accessory_modules() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"ams/0"},{"name":"ams_f1/0"},{"name":"n3f/0"},{"name":"n3s/128"},
            {"name":"ahb"},{"name":"eef"},
            {"name":"ota"},{"name":"esp32"},{"name":"mc"},{"name":"mc-sub"},
            {"name":"th"},{"name":"ap"},{"name":"ap2"},{"name":"rv1126"},
            {"name":"xm"},{"name":"ext"},{"name":"smc"}
        ]}));
        let accessories = inventory
            .modules
            .iter()
            .filter(|module| module.is_accessory())
            .map(|module| module.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            accessories,
            ["ams/0", "ams_f1/0", "n3f/0", "n3s/128", "ahb", "eef"]
        );
    }

    /// The unit index can be a separate `id` instead of a `/N` suffix. `hc`
    /// is a name Melt does not classify.
    #[test]
    fn identifies_accessory_modules_named_without_an_index_suffix() {
        let version: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/version-module-names/version.json"
        ))
        .unwrap();
        let inventory = FirmwareInventory::from_version_info(&version["info"]);
        let accessories = inventory
            .modules
            .iter()
            .filter(|module| module.is_accessory())
            .map(|module| module.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            accessories,
            ["n3f", "n10a", "n11a", "he0", "ahbc", "aps", "ht"]
        );

        let report = update_report(&json!({}), &inventory);
        let ids = report
            .components
            .iter()
            .map(|component| component.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            [
                "ota", "ahbc", "aps", "hc", "he0", "ht", "n10a", "n11a", "n3f"
            ]
        );
    }

    #[test]
    fn update_report_combines_installed_and_advertised_modules() {
        let inventory = FirmwareInventory::from_version_info(&json!({"module": [
            {"name":"ota","sw_ver":"01.08.00.00","project_name":"X1 firmware"},
            {"name":"ams/0","sw_ver":"00.00.06.40"}
        ]}));
        let status: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/upgrade-new-ver-list/report.json"
        ))
        .unwrap();
        let report = update_report(&status, &inventory);

        assert_eq!(report.availability, FirmwareUpdateAvailability::Available);
        assert_eq!(report.components.len(), 2);
        assert_eq!(
            report.components[0].available_version.as_deref(),
            Some("01.09.00.00")
        );
        assert_eq!(
            report.components[1].current_version.as_deref(),
            Some("00.00.06.40")
        );
        assert_eq!(
            report.components[1].available_version.as_deref(),
            Some("00.00.06.49")
        );
    }

    /// Without an inventory version, the entry's own `cur_ver` is the
    /// baseline, so a target that changes nothing is not reported as an offer.
    #[test]
    fn new_ver_list_cur_ver_stands_in_for_a_missing_inventory_version() {
        let report = update_report(
            &json!({"print":{"upgrade_state":{"new_ver_list":[
                {"name":"ota","cur_ver":"01.08.00.00","new_ver":"01.09.00.00"},
                {"name":"ams/0","cur_ver":"00.00.06.49","new_ver":"00.00.06.49"}
            ]}}}),
            &FirmwareInventory::from_version_info(&json!({"module":[{"name":"ota"}]})),
        );
        let (ota, ams) = (&report.components[0], &report.components[1]);
        assert_eq!(ota.current_version.as_deref(), Some("01.08.00.00"));
        assert_eq!(ota.availability, FirmwareUpdateAvailability::Available);
        assert_eq!(ams.current_version.as_deref(), Some("00.00.06.49"));
        assert_eq!(ams.availability, FirmwareUpdateAvailability::Unknown);

        let inventory = FirmwareInventory::from_version_info(
            &json!({"module":[{"name":"ota","sw_ver":"01.09.00.00"}]}),
        );
        let stale = update_report(
            &json!({"print":{"upgrade_state":{"new_ver_list":[
                {"name":"ota","cur_ver":"01.08.00.00","new_ver":"01.09.00.00"}
            ]}}}),
            &inventory,
        );
        assert_eq!(
            stale.components[0].current_version.as_deref(),
            Some("01.09.00.00")
        );
        assert_eq!(stale.availability, FirmwareUpdateAvailability::Unknown);
    }

    /// `mc` carries a `new_ver` without `visible`, which Bambu Studio does not
    /// read as a target.
    #[test]
    fn update_report_reads_targets_listed_on_inventory_modules() {
        let version: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/bambu/mqtt/version-module-targets/version.json"
        ))
        .unwrap();
        let inventory = FirmwareInventory::from_version_info(&version["info"]);
        let report = update_report(&json!({}), &inventory);
        let targets = |report: &FirmwareUpdateReport| {
            report
                .components
                .iter()
                .map(|component| {
                    (
                        component.id.clone(),
                        component.available_version.clone(),
                        component.required,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(report.availability, FirmwareUpdateAvailability::Available);
        assert_eq!(
            targets(&report),
            [
                ("ota".into(), Some("01.01.00.00".into()), false),
                ("ams/0".into(), Some("00.00.06.49".into()), false),
                ("mc".into(), None, false),
            ]
        );

        let forced = update_report(&json!({"print":{"force_upgrade":true}}), &inventory);
        assert_eq!(
            targets(&forced),
            [
                ("ota".into(), Some("01.01.00.00".into()), true),
                ("ams/0".into(), Some("00.00.06.49".into()), true),
                ("mc".into(), None, false),
            ]
        );
    }

    #[test]
    fn missing_bambu_advertisement_is_unknown_not_current() {
        let inventory = FirmwareInventory::from_version_info(
            &json!({"module":[{"name":"ota","sw_ver":"01.08.00.00"}]}),
        );
        let report = update_report(
            &json!({"print":{"upgrade_state":{"new_version_state":2,"new_ver_list":[]}}}),
            &inventory,
        );

        assert_eq!(report.availability, FirmwareUpdateAvailability::Unknown);
        assert_eq!(
            report.components[0].availability,
            FirmwareUpdateAvailability::Unknown
        );
    }

    #[test]
    fn forced_update_is_available_without_a_target_version() {
        let report = update_report(
            &json!({"print":{"force_upgrade":true,"upgrade_state":{"force_upgrade":true}}}),
            &FirmwareInventory::default(),
        );

        assert_eq!(report.availability, FirmwareUpdateAvailability::Available);
        assert!(report.components[0].required);
        assert!(report.components[0].available_version.is_none());

        let without_state = update_report(
            &json!({"print":{"force_upgrade":true}}),
            &FirmwareInventory::default(),
        );
        assert!(without_state.components[0].required);
    }

    #[test]
    fn lower_or_uncomparable_targets_do_not_create_false_updates() {
        let inventory = FirmwareInventory::from_version_info(
            &json!({"module":[{"name":"ota","sw_ver":"02.00.00.00"}]}),
        );
        let lower = update_report(
            &json!({"print":{"upgrade_state":{"ota_new_version_number":"01.00.00.00"}}}),
            &inventory,
        );
        assert_eq!(lower.availability, FirmwareUpdateAvailability::Unknown);
        assert_eq!(lower.issues[0].code, "targetNotNewer");

        let malformed_inventory = FirmwareInventory::from_version_info(
            &json!({"module":[{"name":"ota","sw_ver":"development"}]}),
        );
        let malformed = update_report(
            &json!({"print":{"upgrade_state":{"ota_new_version_number":"future"}}}),
            &malformed_inventory,
        );
        assert_eq!(malformed.availability, FirmwareUpdateAvailability::Unknown);
    }

    #[test]
    fn history_adds_device_catalogue_evidence_without_update_mutations() {
        let inventory = FirmwareInventory::from_version_info(
            &json!({"module":[{"name":"ota","sw_ver":"01.08.00.00"}]}),
        );
        let report = update_report(&json!({"print":{}}), &inventory);
        let merged = merge_history_report(
            report,
            &json!({"upgrade":{"firmware_optional":[{
                "firmware":{"version":"01.09.00.00","force_update":false},
                "ams":[{"device_id":"ams-0","dev_model_name":"AMS","firmware":[{"version":"00.01.00.00"}]}]
            }]}}),
        );
        assert_eq!(merged.availability, FirmwareUpdateAvailability::Unknown);
        assert_eq!(
            merged.assessment,
            FirmwareUpdateAssessment::DeviceCatalogueNewer
        );
        let ota = merged
            .components
            .iter()
            .find(|component| component.id == "ota")
            .unwrap();
        assert_eq!(ota.available_version, None);
        assert!(
            ota.evidence
                .iter()
                .any(|evidence| evidence.version.as_deref() == Some("01.09.00.00"))
        );
        assert!(ota.evidence.iter().any(|evidence| {
            evidence.source == FirmwareEvidenceSource::BambuLanHistory
                && evidence.role == FirmwareEvidenceRole::DeviceCatalogue
        }));
        assert!(
            merged
                .components
                .iter()
                .any(|component| component.id == "ams-0")
        );
    }

    #[test]
    fn public_catalogue_adds_distinct_evidence() {
        let inventory = FirmwareInventory::from_version_info(
            &json!({"module":[{"name":"ota","sw_ver":"01.08.00.00"}]}),
        );
        let merged = merge_public_catalogue_report(
            update_report(&json!({"print":{}}), &inventory),
            "01.09.00.00",
        );
        let ota = merged
            .components
            .iter()
            .find(|component| component.id == "ota")
            .unwrap();
        assert_eq!(
            merged.assessment,
            FirmwareUpdateAssessment::PublicReleaseNewer
        );
        assert!(ota.evidence.iter().any(|evidence| {
            evidence.source == FirmwareEvidenceSource::BambuPublicCatalogue
                && evidence.role == FirmwareEvidenceRole::PublicStable
        }));
    }
}
