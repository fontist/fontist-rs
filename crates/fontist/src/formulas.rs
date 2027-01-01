//! The formula model, mirroring `Fontist::Formula`'s declarations that the
//! weights, manifest and install-planning machinery reads: families,
//! collections, styles, the per-style `weight:` layer, and the optional
//! schema v6 metadata (`fontist/formulas#364`) exposed through
//! [`Formula::metadata`].
//!
//! Declarations belong to the style that made them: families of one formula
//! share style types ("Regular", "Italic"), so a type alone would let a
//! named-instance family's weight answer for the base family
//! (fontist/formulas#327) — [`Formula::declared_weights`] keys by
//! `[family_name, type]`, and [`DeclaredWeights`] is the typed form the
//! lookup surfaces pass around.
//!
//! Collection fonts are part of [`Formula::all_fonts`], exactly as Ruby's
//! `Formula#all_fonts` returns `fonts + collection_fonts`: each collection
//! style's `font` and `source_font` come from its collection's `filename`
//! and `source_filename`, and its declarations count the same as a
//! top-level family's.
//!
//! Schema version handling: v4 formulas omit `schema_version` (effective
//! version 4), v5 declares 5, and v6 declares 6. v6 is a backward-compatible
//! extension of v5, so [`Formula::v5_compatible`] is true for 5 and 6 while
//! [`Formula::effective_schema_version`] reports the declared version.

use crate::metadata::{
    ColorFormat, EmbeddingRestriction, FormulaMetadata, NamedInstance, StyleMetadata,
    StyleMetadataEntry, UnicodeCoverage, VariationAxis,
};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
pub struct Formula {
    #[serde(default)]
    pub schema_version: Option<u32>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub fonts: Vec<FontFamily>,
    #[serde(default)]
    pub font_collections: Vec<FontCollection>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FontFamily {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub styles: Vec<Style>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FontCollection {
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub source_filename: Option<String>,
    #[serde(default)]
    pub fonts: Vec<FontFamily>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Style {
    #[serde(default)]
    pub family_name: String,
    #[serde(rename = "type", default)]
    pub style_type: String,
    #[serde(default)]
    pub preferred_family_name: Option<String>,
    #[serde(default)]
    pub preferred_type: Option<String>,
    #[serde(default)]
    pub weight: Option<i32>,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub source_font: Option<String>,
    #[serde(default)]
    pub formats: Vec<String>,
    #[serde(default)]
    pub variable_font: Option<bool>,
    #[serde(default)]
    pub variable_axes: Vec<String>,
    #[serde(default)]
    pub source_resource: Option<String>,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub post_script_name: Option<String>,
    /// OS/2 fsType embedding restriction labels (present since v4/v5).
    #[serde(default)]
    pub embedding: Vec<EmbeddingRestriction>,
    /// Schema v6 metadata: Unicode coverage from the font's cmap.
    #[serde(default)]
    pub unicode: Option<UnicodeCoverage>,
    /// Schema v6 metadata: GSUB/GPOS feature tags, sorted and unique.
    #[serde(default)]
    pub opentype_features: Vec<String>,
    /// Schema v6 metadata: color-font capabilities.
    #[serde(default)]
    pub color_formats: Vec<ColorFormat>,
    /// Schema v6 metadata: variable-font axes from fvar.
    #[serde(default)]
    pub axes: Vec<VariationAxis>,
    /// Schema v6 metadata: named instances from fvar.
    #[serde(default)]
    pub named_instances: Vec<NamedInstance>,
    /// Schema v6 metadata: raw OS/2 fsType bitfield.
    #[serde(default)]
    pub fs_type: Option<u32>,
}

impl Style {
    /// Ruby's `FontStyle#variable_font?`: true only when explicitly set to
    /// true; absent or false is a static cut.
    pub fn variable_font(&self) -> bool {
        self.variable_font == Some(true)
    }

    /// The style's v6 metadata with absent fields omitted on serialization.
    pub fn metadata(&self) -> StyleMetadata {
        StyleMetadata {
            unicode: self.unicode.clone(),
            opentype_features: self.opentype_features.clone(),
            color_formats: self.color_formats.clone(),
            axes: self.axes.clone(),
            named_instances: self.named_instances.clone(),
            fs_type: self.fs_type,
            embedding: self.embedding.clone(),
        }
    }

    /// Whether the style carries at least one v6 metadata field — the rule
    /// the public catalog uses to include a style.
    pub fn has_v6_metadata(&self) -> bool {
        !self.metadata().is_empty()
    }
}

impl Formula {
    /// Parses one v5 formula document. The YAML is read into a generic JSON
    /// value first so duplicate mapping keys follow the Ruby tier's YAML
    /// parser (last value wins, e.g. a duplicated `weight:` in a collection
    /// style) instead of failing a derived-deserializer duplicate-field
    /// check.
    pub fn from_yaml_str(yaml: &str) -> Result<Self, serde_yaml::Error> {
        let value: serde_json::Value = serde_yaml::from_str(yaml)?;
        serde_json::from_value(value)
            .map_err(|error| <serde_yaml::Error as serde::de::Error>::custom(error.to_string()))
    }

    /// The effective schema version: the declared `schema_version:`, or 4
    /// for legacy formulas that omit it.
    pub fn effective_schema_version(&self) -> u32 {
        self.schema_version.unwrap_or(4)
    }

    /// Whether the formula uses the v5-compatible selection model. Schema
    /// version 6 is a backward-compatible extension of v5, so both 5 and 6
    /// report true.
    pub fn v5_compatible(&self) -> bool {
        matches!(self.schema_version, Some(5) | Some(6))
    }

    /// Whether the formula declares schema version 6.
    pub fn v6(&self) -> bool {
        self.schema_version == Some(6)
    }

    /// The catalog metadata projection of the formula: schema flags and the
    /// metadata-bearing styles in [`Formula::all_fonts`] order (collection
    /// styles carry the collection's filename substitution). Mirrors the
    /// public `formula-metadata.json` style contract: absent v6 fields are
    /// omitted and empty arrays/false flags are not serialized.
    pub fn metadata(&self) -> FormulaMetadata {
        let styles: Vec<StyleMetadataEntry> = self
            .all_fonts()
            .into_iter()
            .flat_map(|family| family.styles)
            .filter(Style::has_v6_metadata)
            .map(|style| {
                let metadata = style.metadata();
                let variable_font = style.variable_font();
                StyleMetadataEntry {
                    family_name: style.family_name,
                    style_type: style.style_type,
                    font: style.font,
                    formats: style.formats,
                    variable_font,
                    variable_axes: style.variable_axes,
                    weight: style.weight,
                    metadata,
                }
            })
            .collect();
        FormulaMetadata {
            schema_version: self.schema_version,
            v5_compatible: self.v5_compatible(),
            has_metadata: !styles.is_empty(),
            styles,
        }
    }

    /// Declared weight per `[family_name, type]`, lowercase both sides —
    /// the join `weights_for` uses for non-folded cuts. Includes the
    /// collection fonts of [`Formula::all_fonts`].
    pub fn declared_weights(&self) -> HashMap<(String, String), i32> {
        self.all_style_refs()
            .filter_map(|style| style.weight.map(|weight| (declaration_key(style), weight)))
            .collect()
    }

    /// The same declarations as a [`DeclaredWeights`], preserving formula
    /// order and duplicates the way Ruby's `Fontist::DeclaredWeights` does.
    pub fn declared(&self) -> DeclaredWeights {
        DeclaredWeights::from_formula(self)
    }

    /// Ruby's `Formula#all_fonts`: the top-level `fonts` followed by the
    /// fonts inside `font_collections`. A collection style's `font` and
    /// `source_font` are the collection's `filename` and `source_filename`
    /// (`Formula#collection_fonts` assigns them before indexing).
    pub fn all_fonts(&self) -> Vec<FontFamily> {
        let mut out = self.fonts.clone();
        for collection in &self.font_collections {
            for family in &collection.fonts {
                let mut family = family.clone();
                for style in &mut family.styles {
                    style.font = collection.filename.clone();
                    style.source_font = collection.source_filename.clone();
                }
                out.push(family);
            }
        }
        out
    }

    /// Every style in [`Formula::all_fonts`] order, with the collection
    /// font/source_font substitutions applied.
    pub fn all_styles(&self) -> Vec<Style> {
        self.all_fonts()
            .into_iter()
            .flat_map(|family| family.styles)
            .collect()
    }

    fn all_style_refs(&self) -> impl Iterator<Item = &Style> {
        let collection_styles = self
            .font_collections
            .iter()
            .flat_map(|collection| collection.fonts.iter())
            .flat_map(|family| family.styles.iter());
        self.fonts
            .iter()
            .flat_map(|family| family.styles.iter())
            .chain(collection_styles)
    }
}

/// Normalize `[family_name, style_type, weight]` rows for the
/// declared-weight lookup where the style type may be absent: both names
/// are lowercased and an absent type stays absent (the wasm/JS faces key a
/// missing type separately from an empty one).
pub fn normalize_declared_rows(
    rows: &[(String, Option<String>, i32)],
) -> Vec<(String, Option<String>, i32)> {
    rows.iter()
        .map(|(family_name, style_type, weight)| {
            (
                family_name.to_lowercase(),
                style_type
                    .as_ref()
                    .map(|style_type| style_type.to_lowercase()),
                *weight,
            )
        })
        .collect()
}

/// The declared weights of one formula, mirroring
/// `Fontist::DeclaredWeights`: one entry per style that declares a
/// `weight:`, keyed by `[family_name, type]` both lowercased.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredWeights {
    entries: Vec<(String, String, i32)>,
}

impl DeclaredWeights {
    /// `rows` are `[family_name, style_type, weight]` triples; both names
    /// are lowercased as `Fontist::DeclaredWeights.new` does.
    pub fn new(rows: impl IntoIterator<Item = (String, String, i32)>) -> Self {
        Self {
            entries: rows
                .into_iter()
                .map(|(family_name, style_type, weight)| {
                    (
                        family_name.to_lowercase(),
                        style_type.to_lowercase(),
                        weight,
                    )
                })
                .collect(),
        }
    }

    pub fn from_formula(formula: &Formula) -> Self {
        Self::new(formula.all_style_refs().filter_map(|style| {
            style
                .weight
                .map(|weight| (style.family_name.clone(), style.style_type.clone(), weight))
        }))
    }

    /// The `[family_name, style_type, weight]` entries, formula order.
    pub fn entries(&self) -> &[(String, String, i32)] {
        &self.entries
    }

    /// The declared weight for the family and style type, or `None`.
    /// Both sides compare lowercased; `style_type: None` matches only a
    /// declaration that itself carried no type (Ruby's nil key).
    pub fn for_style(&self, family_name: &str, style_type: Option<&str>) -> Option<i32> {
        let family = family_name.to_lowercase();
        let style = style_type.map(str::to_lowercase);
        self.entries
            .iter()
            .rev()
            .find(|(stored_family, stored_style, _)| {
                *stored_family == family && Some(stored_style.as_str()) == style.as_deref()
            })
            .map(|(_, _, weight)| *weight)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn declaration_key(style: &Style) -> (String, String) {
    (
        style.family_name.to_lowercase(),
        style.style_type.to_lowercase(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMULA: &str = r#"---
schema_version: 5
fonts:
- name: Nacelle
  styles:
  - family_name: Nacelle
    type: Regular
    weight: 400
    font: Nacelle-Regular.otf
    formats:
    - otf
- name: Nacelle SemiBold
  styles:
  - family_name: Nacelle SemiBold
    type: Regular
    weight: 600
    font: Nacelle-SemiBold.otf
    formats:
    - otf
font_collections:
- filename: Nacelle.ttc
  source_filename: Nacelle.zip
  fonts:
  - name: Nacelle Display
    styles:
    - family_name: Nacelle Display
      type: Regular
      weight: 300
      font: ignored.otf
"#;

    #[test]
    fn parses_a_v5_formula() {
        let formula = Formula::from_yaml_str(FORMULA).expect("parse");

        assert_eq!(formula.fonts.len(), 2);
        assert_eq!(formula.fonts[1].styles[0].weight, Some(600));
    }

    #[test]
    fn declarations_are_keyed_by_family_and_type() {
        let formula = Formula::from_yaml_str(FORMULA).expect("parse");
        let declared = formula.declared_weights();

        // fontist/formulas#327: the base family keeps its own declaration
        // instead of the last family's.
        assert_eq!(declared[&("nacelle".into(), "regular".into())], 400);
        assert_eq!(
            declared[&("nacelle semibold".into(), "regular".into())],
            600
        );
        assert_eq!(declared[&("nacelle display".into(), "regular".into())], 300);
    }

    #[test]
    fn declared_weights_include_collection_fonts_and_keep_formula_order() {
        let formula = Formula::from_yaml_str(FORMULA).expect("parse");
        let declared = formula.declared();

        assert_eq!(
            declared.entries(),
            &[
                ("nacelle".to_string(), "regular".to_string(), 400),
                ("nacelle semibold".to_string(), "regular".to_string(), 600),
                ("nacelle display".to_string(), "regular".to_string(), 300),
            ]
        );
        assert_eq!(declared.for_style("Nacelle", Some("Regular")), Some(400));
        assert_eq!(declared.for_style("Nacelle", Some("Italic")), None);
    }

    #[test]
    fn collection_styles_take_the_collection_file_and_source() {
        let formula = Formula::from_yaml_str(FORMULA).expect("parse");
        let fonts = formula.all_fonts();

        assert_eq!(fonts.len(), 3);
        let display = &fonts[2].styles[0];
        assert_eq!(display.font.as_deref(), Some("Nacelle.ttc"));
        assert_eq!(display.source_font.as_deref(), Some("Nacelle.zip"));
    }

    #[test]
    fn duplicate_yaml_keys_keep_the_last_value_like_ruby() {
        // Some corpus formulas repeat a collection style's `weight:` line;
        // Ruby's YAML parser keeps the last mapping value.
        let yaml = r#"---
schema_version: 5
font_collections:
- filename: Pack.ttc
  fonts:
  - name: Pack
    styles:
    - family_name: Pack
      type: Bold
      weight: 400
      weight: 600
"#;
        let formula = Formula::from_yaml_str(yaml).expect("parse duplicate keys");
        let style = &formula.all_fonts()[0].styles[0];
        assert_eq!(style.weight, Some(600));
    }

    const V6_EXAMPLE: &str = include_str!("../tests/fixtures/v6_example.yml");
    const V5_LEGACY: &str = include_str!("../tests/fixtures/v5_legacy.yml");
    const V4_LEGACY: &str = include_str!("../tests/fixtures/v4_legacy.yml");

    #[test]
    fn parses_v6_style_metadata() {
        let formula = Formula::from_yaml_str(V6_EXAMPLE).expect("parse v6");
        assert_eq!(formula.schema_version, Some(6));
        assert!(formula.v6());
        assert!(formula.v5_compatible());
        assert_eq!(formula.effective_schema_version(), 6);

        let style = &formula.all_fonts()[0].styles[0];
        let unicode = style.unicode.as_ref().expect("unicode");
        assert_eq!(unicode.total_codepoints, 191);
        assert_eq!(unicode.ranges, ["U+0020-007E", "U+00A0-00FF"]);
        assert_eq!(unicode.blocks, ["Basic Latin", "Latin-1 Supplement"]);
        assert_eq!(unicode.scripts, ["Latin"]);
        assert_eq!(style.opentype_features, ["calt", "kern", "liga"]);
        assert_eq!(
            style.color_formats,
            [ColorFormat::ColrV1, ColorFormat::Cpal]
        );
        assert_eq!(style.axes.len(), 2);
        assert_eq!(style.axes[0].tag, "wght");
        assert_eq!(style.axes[0].name.as_deref(), Some("Weight"));
        assert_eq!(style.axes[0].min, 100.0);
        assert_eq!(style.axes[0].default_value, 400.0);
        assert_eq!(style.axes[0].max, 900.0);
        assert_eq!(style.named_instances.len(), 2);
        assert_eq!(style.named_instances[0].name, "Regular");
        assert_eq!(
            style.named_instances[0].coordinates.get("wght"),
            Some(&400.0)
        );
        assert_eq!(style.fs_type, Some(8));
        assert_eq!(style.embedding, [EmbeddingRestriction::Editable]);
    }

    #[test]
    fn metadata_projection_matches_the_catalog_contract() {
        let formula = Formula::from_yaml_str(V6_EXAMPLE).expect("parse v6");
        let metadata = formula.metadata();
        assert_eq!(metadata.schema_version, Some(6));
        assert!(metadata.v5_compatible);
        assert!(metadata.has_metadata);
        assert_eq!(metadata.styles.len(), 2);

        let expected_first = serde_json::json!({
            "family_name": "V6 Example",
            "type": "Regular",
            "font": "V6Example-Regular.ttf",
            "formats": ["ttf"],
            "variable_font": true,
            "variable_axes": ["wght", "opsz"],
            "weight": 400,
            "unicode": {
                "total_codepoints": 191,
                "ranges": ["U+0020-007E", "U+00A0-00FF"],
                "blocks": ["Basic Latin", "Latin-1 Supplement"],
                "scripts": ["Latin"]
            },
            "opentype_features": ["calt", "kern", "liga"],
            "color_formats": ["colr_v1", "cpal"],
            "axes": [
                {"tag": "wght", "name": "Weight", "min": 100.0, "default": 400.0, "max": 900.0},
                {"tag": "opsz", "name": "Optical Size", "min": 8.0, "default": 14.0, "max": 144.0}
            ],
            "named_instances": [
                {"name": "Regular", "postscript_name": "V6Example-Regular", "coordinates": {"opsz": 14.0, "wght": 400.0}},
                {"name": "Bold", "postscript_name": "V6Example-Bold", "coordinates": {"opsz": 14.0, "wght": 700.0}}
            ],
            "fs_type": 8,
            "embedding": ["editable"]
        });
        assert_eq!(
            serde_json::to_value(&metadata.styles[0]).expect("encode style"),
            expected_first
        );

        // Collection styles carry the collection's filename substitution.
        let expected_collection = serde_json::json!({
            "family_name": "V6 Example Collection",
            "type": "Regular",
            "font": "V6Example.ttc",
            "unicode": {"total_codepoints": 2, "ranges": ["U+0041-0042"]},
            "color_formats": ["svg"],
            "fs_type": 0
        });
        assert_eq!(
            serde_json::to_value(&metadata.styles[1]).expect("encode collection style"),
            expected_collection
        );
    }

    #[test]
    fn v5_and_v4_formulas_stay_backward_compatible() {
        let v5 = Formula::from_yaml_str(V5_LEGACY).expect("parse v5");
        assert_eq!(v5.schema_version, Some(5));
        assert!(v5.v5_compatible());
        assert!(!v5.v6());
        assert_eq!(v5.effective_schema_version(), 5);
        assert_eq!(v5.metadata().schema_version, Some(5));
        assert!(v5.metadata().v5_compatible);
        // embedding is already a v4/v5 field; the catalog rule counts it.
        assert_eq!(v5.metadata().styles.len(), 1);
        assert_eq!(
            v5.metadata().styles[0].metadata.embedding,
            [EmbeddingRestriction::RestrictedLicense]
        );

        let v4 = Formula::from_yaml_str(V4_LEGACY).expect("parse v4");
        assert_eq!(v4.schema_version, None);
        assert!(!v4.v5_compatible());
        assert!(!v4.v6());
        assert_eq!(v4.effective_schema_version(), 4);
        assert!(!v4.metadata().has_metadata);
        assert!(v4.metadata().styles.is_empty());

        let plain_v5 = Formula::from_yaml_str(FORMULA).expect("parse v5");
        assert!(!plain_v5.metadata().has_metadata);
        assert!(plain_v5.metadata().styles.is_empty());
    }
}
