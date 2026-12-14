use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{CanonicalModel, ModelIdentity};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDefaults {
    pub model_id: String,
    pub profile_version: String,
    pub source_url: String,
    pub source_revision: String,
    pub values: BTreeMap<String, Value>,
}

impl ModelDefaults {
    pub(super) fn for_identity(identity: &ModelIdentity) -> Option<Self> {
        if identity.canonical != CanonicalModel::P2S {
            return Self::chamber_display(identity.canonical);
        }
        // N7 has one manufacturer baseline, applicable from 00.00.00.00.
        // Other models carry at most their own chamber keys rather than
        // inheriting a family guess.
        Some(Self {
            model_id: "N7".into(),
            profile_version: "00.00.00.00".into(),
            source_url: "https://github.com/bambulab/BambuStudio/blob/79df7ae309be398ed30c9f397c13c9911c2edc57/resources/printers/N7.json".into(),
            source_revision: "79df7ae309be398ed30c9f397c13c9911c2edc57".into(),
            values: json!({
                "nozzle_temp_range": [0, 300],
                "bed_temp_range": [0, 110],
                "support_aux_fan": true,
                "support_chamber_fan": true,
                "support_ams_humidity": true,
                "support_bed_leveling": 2,
                "support_send_to_sd": true,
                "support_flow_calibration": true,
                "support_timelapse": true
            })
            .as_object()
            .expect("fixed manufacturer defaults are an object")
            .clone()
            .into_iter()
            .collect(),
        })
    }

    /// Chamber keys only, for the models whose profile says there is no
    /// chamber temperature to display while their firmware still publishes a
    /// filler `chamber_temper`. No firmware-versioned section of these
    /// profiles overrides the keys.
    fn chamber_display(model: CanonicalModel) -> Option<Self> {
        const REVISION: &str = "2273faba1db5df289d62bb06884547c632bb9768";
        let (model_id, values) = match model {
            CanonicalModel::P1P => ("C11", json!({"support_chamber": false})),
            CanonicalModel::P1S => (
                "C12",
                json!({"support_chamber": true, "support_chamber_temp_display": false}),
            ),
            CanonicalModel::A1Mini => ("N1", json!({"support_chamber": false})),
            CanonicalModel::A1 => ("N2S", json!({"support_chamber": false})),
            CanonicalModel::A2L => ("N9", json!({"support_chamber": false})),
            _ => return None,
        };
        Some(Self {
            model_id: model_id.into(),
            profile_version: "00.00.00.00".into(),
            source_url: format!(
                "https://github.com/bambulab/BambuStudio/blob/{REVISION}/resources/printers/{model_id}.json"
            ),
            source_revision: REVISION.into(),
            values: values.as_object()?.clone().into_iter().collect(),
        })
    }
}
