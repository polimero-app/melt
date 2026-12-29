//! Deterministic reconciliation of sliced-project filaments with live AMS trays.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::moonraker::{AmsData, AmsTray};

use super::{PlateManifest, package::MAX_PROJECT_FILAMENTS};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MappingStatus {
    /// Resolved to one tray.
    Exact,
    Ambiguous,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilamentAssignment {
    pub requirement_index: u32,
    pub status: MappingStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_index: Option<i32>,
    /// The tray holds the sliced material in another color; it was taken
    /// because no other tray of that material was left.
    pub color_mismatch: bool,
    pub candidates: Vec<i32>,
}

/// One `ams_mapping2` entry: the unit and slot that feed a project filament.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmsSlot {
    pub ams_id: u8,
    pub slot_id: u8,
}

impl AmsSlot {
    /// What Bambu Studio sends for a filament the plate does not use.
    pub const UNUSED: Self = Self {
        ams_id: 255,
        slot_id: 255,
    };
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilamentMapping {
    pub status: MappingStatus,
    pub assignments: Vec<FilamentAssignment>,
    /// Whether any filament feeds from an AMS tray rather than a spool holder.
    pub use_ams: bool,
    pub ams_mapping: Vec<i32>,
    pub ams_mapping2: Vec<AmsSlot>,
    pub nozzle_mapping: Vec<i32>,
}

/// Produces an explainable mapping and refuses to allocate one tray twice.
pub fn reconcile_filaments(plate: &PlateManifest, inventory: &AmsData) -> FilamentMapping {
    let trays = inventory
        .units
        .iter()
        .flat_map(|unit| unit.trays.iter().map(move |tray| (unit, tray)))
        .filter_map(|(unit, tray)| {
            let slot = AmsSlot {
                ams_id: unit.id.try_into().ok()?,
                slot_id: tray.slot.try_into().ok()?,
            };
            Some((tray.tray_index?, tray, slot))
        })
        .collect::<Vec<_>>();
    let candidates_for =
        |requirement: &super::FilamentRequirement, claimed: &BTreeSet<i32>, by_color: bool| {
            trays
                .iter()
                .filter(|(index, tray, _)| {
                    requirement.index < MAX_PROJECT_FILAMENTS
                        && !claimed.contains(index)
                        && material_matches(requirement, tray)
                        && (!by_color || color_matches(requirement, tray))
                })
                .map(|(index, ..)| *index)
                .collect::<Vec<_>>()
        };
    let mut claimed = BTreeSet::new();
    let mut assignments = Vec::with_capacity(plate.filaments.len());

    for requirement in &plate.filaments {
        let candidates = candidates_for(requirement, &claimed, true);
        let (status, tray_index) = resolve(&candidates, &mut claimed);
        assignments.push(FilamentAssignment {
            requirement_index: requirement.index,
            status,
            tray_index,
            color_mismatch: false,
            candidates,
        });
    }
    // As in Bambu Studio, the color only picks among the trays that can feed
    // a filament. A filament no tray matches by color takes the one tray of
    // its material that is left; this runs after the color matches so it
    // cannot take a tray another filament matches exactly. Unlike Studio,
    // several such trays stay ambiguous instead of the nearest color winning.
    for (assignment, requirement) in assignments.iter_mut().zip(&plate.filaments) {
        if !assignment.candidates.is_empty() {
            continue;
        }
        assignment.candidates = candidates_for(requirement, &claimed, false);
        (assignment.status, assignment.tray_index) = resolve(&assignment.candidates, &mut claimed);
        assignment.color_mismatch = assignment.tray_index.is_some();
    }
    let status = if assignments
        .iter()
        .any(|assignment| assignment.status == MappingStatus::Unavailable)
    {
        MappingStatus::Unavailable
    } else if assignments
        .iter()
        .any(|assignment| assignment.status == MappingStatus::Ambiguous)
    {
        MappingStatus::Ambiguous
    } else {
        MappingStatus::Exact
    };
    // Bambu Studio sends one entry per project filament and leaves the ones
    // the plate does not use unmapped.
    let length = plate
        .filaments
        .iter()
        .map(|requirement| requirement.index.saturating_add(1))
        .max()
        .map_or(0, |used| {
            used.max(plate.project_filament_count.unwrap_or(0))
                .min(MAX_PROJECT_FILAMENTS)
        });
    let mut ams_mapping = vec![-1; length as usize];
    let mut ams_mapping2 = vec![AmsSlot::UNUSED; length as usize];
    for assignment in &assignments {
        if let Some(tray) = assignment.tray_index
            && let Some((.., slot)) = trays.iter().find(|(index, ..)| *index == tray)
        {
            // Bambu Studio names a spool holder (trays 254 and 255) only in
            // `ams_mapping2` and leaves it unmapped in the legacy array.
            if tray < 254 {
                ams_mapping[assignment.requirement_index as usize] = tray;
            }
            ams_mapping2[assignment.requirement_index as usize] = *slot;
        }
    }
    let use_ams = ams_mapping.iter().any(|tray| *tray >= 0);
    let nozzle_mapping = plate
        .filaments
        .iter()
        .filter_map(|requirement| requirement.nozzle_index)
        .map(|index| i32::try_from(index).unwrap_or(i32::MAX))
        .collect::<Vec<_>>();
    let nozzle_mapping = if nozzle_mapping.len() == plate.filaments.len() {
        nozzle_mapping
    } else {
        Vec::new()
    };
    FilamentMapping {
        status,
        assignments,
        use_ams,
        ams_mapping,
        ams_mapping2,
        nozzle_mapping,
    }
}

/// Takes a tray only when it is the single candidate.
fn resolve(candidates: &[i32], claimed: &mut BTreeSet<i32>) -> (MappingStatus, Option<i32>) {
    match candidates {
        [index] => {
            claimed.insert(*index);
            (MappingStatus::Exact, Some(*index))
        }
        [] => (MappingStatus::Unavailable, None),
        _ => (MappingStatus::Ambiguous, None),
    }
}

/// A tray can feed a filament when it holds the sliced material: the filament
/// preset the file names, or its type when the file names none.
fn material_matches(requirement: &super::FilamentRequirement, tray: &AmsTray) -> bool {
    if tray.present == Some(false) || tray.virtual_slot_id.is_some() {
        return false;
    }
    if let Some(required) = normalized(requirement.tray_info_id.as_deref()) {
        [tray.tray_info_id.as_deref(), tray.setting_id.as_deref()]
            .into_iter()
            .filter_map(normalized)
            .any(|candidate| candidate == required)
    } else if let Some(required) = normalized(requirement.filament_type.as_deref()) {
        normalized(tray.filament_type.as_deref()).as_deref() == Some(required.as_str())
    } else {
        true
    }
}

fn color_matches(requirement: &super::FilamentRequirement, tray: &AmsTray) -> bool {
    match normalized_color(requirement.color.as_deref()) {
        Some(required) => normalized_color(tray.color.as_deref()).as_deref() == Some(&required),
        None => true,
    }
}

fn normalized(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_uppercase)
}

/// Sliced files write `#RRGGBB` and trays report `RRGGBBAA`; a color without
/// alpha is opaque, as Bambu Studio decodes it.
fn normalized_color(value: Option<&str>) -> Option<String> {
    normalized(value).map(|value| {
        let value = value.trim_start_matches('#');
        if value.len() == 6 {
            format!("{value}FF")
        } else {
            value.to_owned()
        }
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        bambu::{FilamentRequirement, PlateManifest},
        moonraker::{AmsData, AmsTray, AmsUnit},
    };

    use super::*;

    fn tray(index: i32, identity: &str, color: &str) -> AmsTray {
        AmsTray {
            tray_index: Some(index),
            tray_info_id: Some(identity.into()),
            color: Some(color.into()),
            ..Default::default()
        }
    }

    fn plate(requirements: &[(&str, &str)]) -> PlateManifest {
        PlateManifest {
            filaments: requirements
                .iter()
                .enumerate()
                .map(|(index, (identity, color))| FilamentRequirement {
                    index: index as u32,
                    tray_info_id: Some((*identity).into()),
                    color: Some((*color).into()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn matches_same_material_by_color_without_reusing_trays() {
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![tray(0, "GFA00", "FF0000FF"), tray(1, "GFA00", "00FF00FF")],
                ..Default::default()
            }],
        };
        let mapping = reconcile_filaments(
            &plate(&[("GFA00", "#00FF00FF"), ("GFA00", "FF0000FF")]),
            &inventory,
        );
        assert_eq!(mapping.status, MappingStatus::Exact);
        assert_eq!(mapping.ams_mapping, vec![1, 0]);
    }

    #[test]
    fn takes_the_only_tray_of_the_material_when_its_color_differs() {
        let inventory = |trays: Vec<AmsTray>| AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays,
                ..Default::default()
            }],
        };
        let white = || tray(0, "GFL99", "FFFFFFFF");
        let black = || tray(1, "GFL99", "000000FF");

        let only = reconcile_filaments(&plate(&[("GFL99", "#F6DA5A")]), &inventory(vec![white()]));
        assert_eq!(only.status, MappingStatus::Exact);
        assert_eq!(only.ams_mapping, [0]);
        assert!(only.assignments[0].color_mismatch);

        // Nothing says which of two other colors was meant.
        let several = reconcile_filaments(
            &plate(&[("GFL99", "#F6DA5A")]),
            &inventory(vec![white(), black()]),
        );
        assert_eq!(several.status, MappingStatus::Ambiguous);
        assert_eq!(several.assignments[0].candidates, [0, 1]);
        assert!(!several.assignments[0].color_mismatch);

        // The filament that names white keeps the white tray although the
        // yellow one is listed first; yellow gets what is left.
        let ordered = reconcile_filaments(
            &plate(&[("GFL99", "#F6DA5A"), ("GFL99", "#FFFFFF")]),
            &inventory(vec![white(), black()]),
        );
        assert_eq!(ordered.ams_mapping, [1, 0]);
        assert!(ordered.assignments[0].color_mismatch);
        assert!(!ordered.assignments[1].color_mismatch);

        let other_material =
            reconcile_filaments(&plate(&[("GFG99", "#FFFFFF")]), &inventory(vec![white()]));
        assert_eq!(other_material.status, MappingStatus::Unavailable);
    }

    #[test]
    fn matches_sliced_rgb_colors_against_opaque_tray_colors() {
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![tray(0, "GFA00", "00AE4280"), tray(1, "GFA00", "00AE42FF")],
                ..Default::default()
            }],
        };
        let mapping = reconcile_filaments(&plate(&[("GFA00", "#00ae42")]), &inventory);
        assert_eq!(mapping.status, MappingStatus::Exact);
        assert_eq!(mapping.ams_mapping, vec![1]);
    }

    #[test]
    fn indexes_the_mapping_by_project_filament() {
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![tray(0, "GFA00", "FFFFFFFF"), tray(1, "GFB00", "000000FF")],
                ..Default::default()
            }],
        };
        let mut selected = plate(&[("GFA00", "FFFFFFFF"), ("GFB00", "000000FF")]);
        selected.filaments[1].index = 2;
        selected.project_filament_count = Some(4);
        assert_eq!(
            reconcile_filaments(&selected, &inventory).ams_mapping,
            [0, -1, 1, -1]
        );

        selected.project_filament_count = None;
        assert_eq!(
            reconcile_filaments(&selected, &inventory).ams_mapping,
            [0, -1, 1]
        );

        selected.filaments[1].index = MAX_PROJECT_FILAMENTS;
        let beyond = reconcile_filaments(&selected, &inventory);
        assert_eq!(beyond.status, MappingStatus::Unavailable);
        assert_eq!(beyond.ams_mapping.len(), MAX_PROJECT_FILAMENTS as usize);
    }

    #[test]
    fn pairs_each_mapped_filament_with_its_unit_and_slot() {
        let unit = |id, slot, index, identity| AmsUnit {
            id,
            trays: vec![AmsTray {
                slot,
                ..tray(index, identity, "FFFFFFFF")
            }],
            ..Default::default()
        };
        let inventory = AmsData {
            active_filament: None,
            units: vec![unit(1, 2, 6, "GFA00"), unit(128, 0, 128, "GFB00")],
        };
        let mut selected = plate(&[("GFB00", "FFFFFFFF"), ("GFA00", "FFFFFFFF")]);
        selected.filaments[1].index = 2;
        let mapping = reconcile_filaments(&selected, &inventory);
        assert_eq!(mapping.ams_mapping, [128, -1, 6]);
        assert_eq!(
            mapping.ams_mapping2,
            [
                AmsSlot {
                    ams_id: 128,
                    slot_id: 0
                },
                AmsSlot::UNUSED,
                AmsSlot {
                    ams_id: 1,
                    slot_id: 2
                },
            ]
        );
    }

    #[test]
    fn leaves_spool_holders_unmapped_without_enabling_the_ams() {
        let holder = AmsUnit {
            id: 254,
            trays: vec![tray(254, "GFB00", "000000FF")],
            ..Default::default()
        };
        let mut inventory = AmsData {
            active_filament: None,
            units: vec![holder],
        };
        let selected = plate(&[("GFB00", "000000FF"), ("GFA00", "FFFFFFFF")]);
        let holder_only = reconcile_filaments(
            &PlateManifest {
                filaments: selected.filaments[..1].to_vec(),
                ..Default::default()
            },
            &inventory,
        );
        assert_eq!(holder_only.status, MappingStatus::Exact);
        assert!(!holder_only.use_ams);
        assert_eq!(holder_only.ams_mapping, [-1]);
        assert_eq!(
            holder_only.ams_mapping2,
            [AmsSlot {
                ams_id: 254,
                slot_id: 0
            }]
        );

        inventory.units.push(AmsUnit {
            trays: vec![tray(0, "GFA00", "FFFFFFFF")],
            ..Default::default()
        });
        let mixed = reconcile_filaments(&selected, &inventory);
        assert!(mixed.use_ams);
        assert_eq!(mixed.ams_mapping, [-1, 0]);
    }

    #[test]
    fn reports_ambiguous_and_missing_requirements() {
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![tray(0, "GFA00", "FFFFFFFF"), tray(1, "GFA00", "FFFFFFFF")],
                ..Default::default()
            }],
        };
        let ambiguous = reconcile_filaments(&plate(&[("GFA00", "FFFFFFFF")]), &inventory);
        assert_eq!(ambiguous.status, MappingStatus::Ambiguous);
        assert_eq!(ambiguous.assignments[0].candidates, vec![0, 1]);

        let missing = reconcile_filaments(&plate(&[("GFB00", "000000FF")]), &inventory);
        assert_eq!(missing.status, MappingStatus::Unavailable);
        assert_eq!(missing.ams_mapping, vec![-1]);
    }

    #[test]
    fn excludes_physically_absent_trays_despite_matching_cached_metadata() {
        let mut matching = tray(0, "GFA00", "FFFFFFFF");
        matching.present = Some(false);
        let mut inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![matching],
                ..Default::default()
            }],
        };
        let selected = plate(&[("GFA00", "FFFFFFFF")]);
        let mapping = reconcile_filaments(&selected, &inventory);
        assert_eq!(mapping.status, MappingStatus::Unavailable);
        assert!(mapping.assignments[0].candidates.is_empty());

        for present in [None, Some(true)] {
            inventory.units[0].trays[0].present = present;
            assert_eq!(reconcile_filaments(&selected, &inventory).ams_mapping, [0]);
        }
    }

    #[test]
    fn preserves_complete_nozzle_assignments_only() {
        let mut selected = plate(&[("GFA00", "FFFFFFFF"), ("GFB00", "000000FF")]);
        selected.filaments[0].nozzle_index = Some(1);
        selected.filaments[1].nozzle_index = Some(0);
        let inventory = AmsData {
            active_filament: None,
            units: vec![AmsUnit {
                trays: vec![tray(0, "GFA00", "FFFFFFFF"), tray(1, "GFB00", "000000FF")],
                ..Default::default()
            }],
        };
        assert_eq!(
            reconcile_filaments(&selected, &inventory).nozzle_mapping,
            vec![1, 0]
        );
        selected.filaments[1].nozzle_index = None;
        assert!(
            reconcile_filaments(&selected, &inventory)
                .nozzle_mapping
                .is_empty()
        );
    }
}
