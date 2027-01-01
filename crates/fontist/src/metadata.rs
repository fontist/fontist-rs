//! Formula v6 metadata: per-style Unicode coverage, OpenType features,
//! color-font capabilities, variation axes, named instances and OS/2
//! embedding metadata (`fontist/formulas#364`, `schema/formula-v6.schema.json`).
//!
//! Every field is optional: v4 and v5 formulas parse unchanged, and a v6
//! formula that omits a field omits it from [`StyleMetadata`] serialization.
//! The catalog projection ([`Formula::metadata`]) mirrors the public
//! `formula-metadata.json` contract of the formulas documentation generator:
//! field names stay verbatim snake_case, only styles carrying metadata
//! appear, and empty arrays/false flags are omitted.
//!
//! [`Formula::metadata`]: crate::formulas::Formula::metadata

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Color-font capability tag (`color_formats`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorFormat {
    #[serde(rename = "colr_v0")]
    ColrV0,
    #[serde(rename = "colr_v1")]
    ColrV1,
    #[serde(rename = "cpal")]
    Cpal,
    #[serde(rename = "svg")]
    Svg,
    #[serde(rename = "cbdt")]
    Cbdt,
    #[serde(rename = "sbix")]
    Sbix,
}

impl ColorFormat {
    /// The schema spelling (`colr_v0`, `colr_v1`, `cpal`, `svg`, `cbdt`,
    /// `sbix`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ColrV0 => "colr_v0",
            Self::ColrV1 => "colr_v1",
            Self::Cpal => "cpal",
            Self::Svg => "svg",
            Self::Cbdt => "cbdt",
            Self::Sbix => "sbix",
        }
    }
}

impl fmt::Display for ColorFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Decoded OS/2 `fsType` embedding restriction label (`embedding`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EmbeddingRestriction {
    #[serde(rename = "restricted-license")]
    RestrictedLicense,
    #[serde(rename = "preview-print")]
    PreviewPrint,
    #[serde(rename = "editable")]
    Editable,
    #[serde(rename = "no-subsetting")]
    NoSubsetting,
    #[serde(rename = "bitmap-only")]
    BitmapOnly,
}

impl EmbeddingRestriction {
    /// The schema spelling (`restricted-license`, `preview-print`,
    /// `editable`, `no-subsetting`, `bitmap-only`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RestrictedLicense => "restricted-license",
            Self::PreviewPrint => "preview-print",
            Self::Editable => "editable",
            Self::NoSubsetting => "no-subsetting",
            Self::BitmapOnly => "bitmap-only",
        }
    }
}

impl fmt::Display for EmbeddingRestriction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Per-style Unicode coverage from the font's `cmap`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnicodeCoverage {
    pub total_codepoints: u32,
    /// Coalesced contiguous ranges in CSS `unicode-range` syntax, uppercase
    /// hex and sorted ascending (e.g. `U+0020-007E`).
    #[serde(default)]
    pub ranges: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<String>,
}

/// One variable-font axis from `fvar`: `min <= default <= max`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariationAxis {
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub min: f64,
    /// The schema's `default` key (`default` is a Rust keyword).
    #[serde(rename = "default")]
    pub default_value: f64,
    pub max: f64,
}

/// One named instance from `fvar`: axis coordinates keyed by axis tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedInstance {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postscript_name: Option<String>,
    pub coordinates: BTreeMap<String, f64>,
}

/// The v6 metadata fields of one style, with absent fields omitted on
/// serialization (the schema key names stay verbatim snake_case).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unicode: Option<UnicodeCoverage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opentype_features: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub color_formats: Vec<ColorFormat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<VariationAxis>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named_instances: Vec<NamedInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs_type: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedding: Vec<EmbeddingRestriction>,
}

impl StyleMetadata {
    /// True when the style declares no metadata at all — the catalog omits
    /// such styles.
    pub fn is_empty(&self) -> bool {
        self.unicode.is_none()
            && self.fs_type.is_none()
            && self.opentype_features.is_empty()
            && self.color_formats.is_empty()
            && self.axes.is_empty()
            && self.named_instances.is_empty()
            && self.embedding.is_empty()
    }
}

/// One style entry of the catalog metadata projection: style identity plus
/// the v6 metadata fields at the same level, mirroring the public
/// `formula-metadata.json` style entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleMetadataEntry {
    pub family_name: String,
    #[serde(rename = "type")]
    pub style_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub variable_font: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variable_axes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<i32>,
    #[serde(flatten)]
    pub metadata: StyleMetadata,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// The catalog metadata of one formula: its declared schema version, whether
/// v5 selection applies (v5 and v6), whether any style carries metadata, and
/// the metadata-bearing styles in `all_fonts` order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FormulaMetadata {
    /// Declared `schema_version:`; absent for legacy v4 formulas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<u32>,
    /// True for schema versions 5 and 6 (v6 extends v5 compatibly).
    pub v5_compatible: bool,
    /// True when at least one style carries any v6 metadata field.
    pub has_metadata: bool,
    pub styles: Vec<StyleMetadataEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_and_embedding_tokens_use_the_schema_spelling() {
        assert_eq!(
            serde_json::to_string(&ColorFormat::ColrV1).unwrap(),
            "\"colr_v1\""
        );
        assert_eq!(
            serde_json::to_string(&ColorFormat::Cbdt).unwrap(),
            "\"cbdt\""
        );
        assert_eq!(
            serde_json::to_string(&EmbeddingRestriction::RestrictedLicense).unwrap(),
            "\"restricted-license\""
        );
        assert_eq!(
            serde_json::from_str::<EmbeddingRestriction>("\"bitmap-only\"").unwrap(),
            EmbeddingRestriction::BitmapOnly
        );
        assert_eq!(
            serde_json::from_str::<ColorFormat>("\"colr_v0\"").unwrap(),
            ColorFormat::ColrV0
        );
    }

    #[test]
    fn empty_metadata_omits_every_field() {
        let metadata = StyleMetadata::default();
        assert!(metadata.is_empty());
        assert_eq!(serde_json::to_string(&metadata).unwrap(), "{}");
    }

    #[test]
    fn variation_axis_serializes_the_default_key() {
        let axis = VariationAxis {
            tag: "wght".into(),
            name: Some("Weight".into()),
            min: 100.0,
            default_value: 400.0,
            max: 900.0,
        };
        let json = serde_json::to_value(&axis).unwrap();
        assert_eq!(json["default"], 400.0);
        assert_eq!(json["name"], "Weight");
        let round_trip: VariationAxis = serde_json::from_value(json).unwrap();
        assert_eq!(round_trip, axis);
    }
}
