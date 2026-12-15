use std::{collections::BTreeMap, sync::LazyLock};

use serde::Deserialize;

use super::{CanonicalModel, ModelIdentity};

type Variants = BTreeMap<String, Vec<String>>;

#[derive(Deserialize)]
struct Texts {
    device_hms: BTreeMap<String, Variants>,
    device_error: BTreeMap<String, Variants>,
}

#[derive(Deserialize)]
struct Catalogue {
    en: Texts,
    #[serde(rename = "pt-BR")]
    portuguese: Texts,
    wiki: BTreeMap<String, Variants>,
}

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../data/bambu-errors.json"))
        .expect("checked-in Bambu error catalogue must be valid")
});

pub(super) enum Kind {
    Hms,
    Print,
}

pub(super) struct Description {
    pub message: Option<&'static str>,
    pub translations: BTreeMap<String, String>,
    pub guide_url: Option<String>,
    /// The catalogue lists the code for this model with empty text. Bambu
    /// publishes such entries for vendor-internal events and Bambu Studio
    /// never shows them. A code missing from the catalogue is not internal.
    pub internal: bool,
}

pub(super) fn describe(kind: Kind, code: &str, model: CanonicalModel) -> Description {
    let catalogue = &*CATALOGUE;
    let (english, portuguese) = match kind {
        Kind::Hms => (&catalogue.en.device_hms, &catalogue.portuguese.device_hms),
        Kind::Print => (
            &catalogue.en.device_error,
            &catalogue.portuguese.device_error,
        ),
    };
    let message = select(english.get(code), model);
    Description {
        internal: message.is_some_and(is_blank),
        message: message.filter(|text| !is_blank(text)),
        translations: select(portuguese.get(code), model)
            .filter(|text| !is_blank(text))
            .map(|message| ("pt-BR".into(), message.to_owned()))
            .into_iter()
            .collect(),
        guide_url: select(catalogue.wiki.get(code), model)
            .map(|path| format!("https://wiki.bambulab.com{path}")),
    }
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// The variant listed for this model, else the generic one. Its text may be
/// blank: that is the catalogue's answer for the model, not a gap to fill from
/// another variant.
fn select(variants: Option<&Variants>, model: CanonicalModel) -> Option<&str> {
    let variants = variants?;
    variants
        .iter()
        .find(|(_, models)| {
            model != CanonicalModel::Unknown
                && models
                    .iter()
                    .any(|name| ModelIdentity::parse(name).canonical == model)
        })
        .or_else(|| variants.iter().find(|(_, models)| models.is_empty()))
        .map(|(text, _)| text.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tag the identity table cannot resolve silently selects the generic
    /// text for that model, so a refresh that brings a new tag needs its row.
    #[test]
    fn every_model_tag_resolves_through_the_identity_table() {
        let catalogue = &*CATALOGUE;
        let tags: std::collections::BTreeSet<&str> = [
            &catalogue.en.device_hms,
            &catalogue.en.device_error,
            &catalogue.portuguese.device_hms,
            &catalogue.portuguese.device_error,
            &catalogue.wiki,
        ]
        .into_iter()
        .flat_map(BTreeMap::values)
        .flat_map(BTreeMap::values)
        .flatten()
        .map(String::as_str)
        .collect();
        for tag in tags {
            assert_ne!(
                ModelIdentity::parse(tag).canonical,
                CanonicalModel::Unknown,
                "{tag}"
            );
        }
        for (model, unit) in [
            (CanonicalModel::H3C, "AMS 3H"),
            (CanonicalModel::P3C, "AMS 3P"),
        ] {
            let description = describe(Kind::Hms, "0300A10000010001", model);
            assert!(description.message.unwrap().contains(unit), "{unit}");
            assert!(description.translations["pt-BR"].contains(unit), "{unit}");
        }
    }

    #[test]
    fn model_specific_messages_outrank_generic_entries_in_both_languages() {
        let right = describe(Kind::Hms, "0300020000010001", CanonicalModel::H2D);
        assert!(right.message.unwrap().contains("right nozzle"));
        assert!(right.translations["pt-BR"].contains("correta"));
        for model in [CanonicalModel::P2S, CanonicalModel::Unknown] {
            let generic = describe(Kind::Hms, "0300020000010001", model);
            assert!(!generic.message.unwrap().contains("right nozzle"));
            assert!(!generic.translations["pt-BR"].contains("correta"));
        }
    }

    #[test]
    fn missing_translations_and_unknown_codes_remain_explicit() {
        let english_only = describe(Kind::Hms, "0C0003000001001E", CanonicalModel::Unknown);
        assert!(english_only.message.unwrap().starts_with("Smoke detected."));
        assert!(english_only.translations.is_empty());
        assert!(!english_only.internal);
        let unknown = describe(Kind::Hms, "FFFFFFFFFFFFFFFF", CanonicalModel::Unknown);
        assert!(unknown.message.is_none());
        assert!(unknown.translations.is_empty());
        assert!(!unknown.internal);
    }

    #[test]
    fn codes_listed_with_blank_text_are_internal_for_the_models_they_cover() {
        for (kind, code) in [(Kind::Hms, "0300180000000000"), (Kind::Print, "05008030")] {
            let placeholder = describe(kind, code, CanonicalModel::Unknown);
            assert!(placeholder.internal);
            assert!(placeholder.message.is_none());
            assert!(placeholder.translations.is_empty());
        }

        // Described for the P1 series, blank for every other model.
        let described = describe(Kind::Print, "0500C011", CanonicalModel::P1S);
        assert!(
            described
                .message
                .unwrap()
                .starts_with("SD card performance")
        );
        assert!(!described.internal);
        assert!(describe(Kind::Print, "0500C011", CanonicalModel::X1Carbon).internal);
    }

    #[test]
    fn wiki_paths_are_model_specific_before_generic_fallback() {
        let code = "0300010000010007";
        for (model, path) in [
            (CanonicalModel::P2S, "/en/p2s/"),
            (CanonicalModel::H2DPro, "/en/h2/"),
            (CanonicalModel::X2D, "/en/x2d/"),
            (CanonicalModel::Unknown, "/en/x1/"),
        ] {
            assert!(
                describe(Kind::Hms, code, model)
                    .guide_url
                    .unwrap()
                    .contains(path)
            );
        }
    }
}
