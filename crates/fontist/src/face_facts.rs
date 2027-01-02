//! Pure per-face facts, bridged from fontisan-rs's canonical face-facts
//! document (fontist/fontisan-rs#81).
//!
//! The split: **fontisan-rs owns pure per-face facts** (names, kinds,
//! metrics, vertical metrics, features, shaping, character coverage);
//! **fontist owns discovery, the catalog/index, scoped views, resolution and
//! fallback policy**. This module is the read side of that boundary for the
//! index builder: it turns one face of a font file into [`FaceFacts`] from
//! the published `fontisan` crate's canonical per-face document
//! ([`fontisan::sfnt::Font::face_facts_json`] / [`fontisan::sfnt::face_facts_json`],
//! rendered to JSON) plus its typed [`Font::traits`] and
//! [`Font::codepoint_count`] facts. The policy in [`crate::scoped`] never
//! parses font bytes and consumes only [`LocatedFont`] rows.
//!
//! The canonical document (names incl. WWS and localized aliases, traits,
//! kind/PANOSE, menu group, line/vertical metrics, feature inventory,
//! variation axes with raw 16.16 values, named instance count, coverage
//! count and sorted inclusive coverage ranges) is read through its JSON
//! schema, so the mapping follows the same contract the C ABI's
//! `OP_FACE_FACTS` (17) serves. Axis display names come from the face's
//! `name` table by `name_id`. Coverage count and ranges come from the best
//! Unicode cmap subtable (fontisan 0.1.9 prefers format 12 over format 4), so
//! supplementary-plane mappings are counted.

use crate::located::{AxisFact, FaceKind, FontClass, FontGroup, LocatedFont};
use serde::{Deserialize, Serialize};

/// The per-face facts read from one face of a font file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceFacts {
    pub full_name: String,
    /// Legacy family name (name ID 1); the typographic family when no legacy
    /// family is declared.
    pub family_name: String,
    /// Legacy subfamily name (name ID 2); the typographic style when no
    /// legacy subfamily is declared.
    pub style_type: String,
    /// Typographic family name (name ID 16), when it differs from the legacy
    /// family name.
    pub preferred_family_name: Option<String>,
    /// Typographic subfamily name (name ID 17), when it differs from the
    /// legacy subfamily name.
    pub preferred_subfamily_name: Option<String>,
    pub wws_family_name: Option<String>,
    pub wws_subfamily_name: Option<String>,
    pub family_aliases: Vec<String>,
    pub style_aliases: Vec<String>,
    pub postscript_name: Option<String>,
    pub kind: Option<FaceKind>,
    pub font_class: Option<FontClass>,
    pub group: Option<FontGroup>,
    pub native_name: Option<String>,
    pub weight: Option<i32>,
    pub italic: Option<bool>,
    pub variable_font: bool,
    pub variable_axes: Vec<String>,
    pub axis_facts: Vec<AxisFact>,
    pub format: Option<String>,
    /// Number of mapped codepoints in the face's chosen (best Unicode) cmap
    /// subtable.
    pub codepoint_count: Option<u32>,
    /// Sorted inclusive codepoint ranges (`[start, end]`) of the face's
    /// chosen cmap subtable, from the canonical document's `coverage.ranges`.
    pub coverage_ranges: Vec<(u32, u32)>,
    /// True when the canonical document truncated `coverage_ranges` at its
    /// range cap; `codepoint_count` still counts every mapped codepoint.
    pub coverage_ranges_truncated: bool,
}

impl FaceFacts {
    /// Fill the face-trait fields of an index row from these facts, keeping
    /// the row's identity (`path`, `collection_index`) and existing names.
    pub fn apply_to(&self, entry: &mut LocatedFont) {
        if entry.full_name.is_empty() {
            entry.full_name = self.full_name.clone();
        }
        if entry.family_name.is_empty() {
            entry.family_name = self.family_name.clone();
        }
        if entry.style_type.is_empty() {
            entry.style_type = self.style_type.clone();
        }
        entry.preferred_family_name = self.preferred_family_name.clone();
        entry.preferred_subfamily_name = self.preferred_subfamily_name.clone();
        entry.wws_family_name = self.wws_family_name.clone();
        entry.wws_subfamily_name = self.wws_subfamily_name.clone();
        entry.family_aliases = self.family_aliases.clone();
        entry.style_aliases = self.style_aliases.clone();
        entry.postscript_name = self.postscript_name.clone();
        entry.kind = self.kind;
        entry.font_class = self.font_class;
        entry.group = self.group;
        entry.native_name = self.native_name.clone();
        entry.weight = self.weight;
        entry.italic = self.italic;
        entry.variable_font = self.variable_font;
        entry.variable_axes = self.variable_axes.clone();
        entry.axis_facts = self.axis_facts.clone();
        if entry.format.is_none() {
            entry.format = self.format.clone();
        }
    }
}

/// The fontisan `kind.class` spelling as fontist's [`FontClass`]
/// (`slab_serif` / `sans_serif` are the canonical document's snake_case
/// names; the hyphenated forms are also accepted).
pub fn font_class_from_name(name: &str) -> Option<FontClass> {
    match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "serif" => Some(FontClass::Serif),
        "slab_serif" | "slab serif" | "slabserif" => Some(FontClass::SlabSerif),
        "sans_serif" | "sans serif" | "sansserif" => Some(FontClass::SansSerif),
        "script" => Some(FontClass::Script),
        "monospaced" | "monospace" => Some(FontClass::Monospaced),
        "decorative" => Some(FontClass::Decorative),
        "symbol" => Some(FontClass::Symbol),
        "other" => Some(FontClass::Other),
        _ => None,
    }
}

/// The fontisan `group.group` spelling as fontist's [`FontGroup`]
/// (`chinese_simplified` / `chinese_traditional` are the canonical
/// document's snake_case names; the hyphenated forms are also accepted).
pub fn font_group_from_name(name: &str) -> Option<FontGroup> {
    match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "western" => Some(FontGroup::Western),
        "japanese" => Some(FontGroup::Japanese),
        "chinese_simplified" | "chinese simplified" => Some(FontGroup::ChineseSimplified),
        "chinese_traditional" | "chinese traditional" => Some(FontGroup::ChineseTraditional),
        "korean" => Some(FontGroup::Korean),
        _ => None,
    }
}

#[cfg(feature = "fontisan-engine")]
mod bridge {
    use super::*;
    use fontisan::sfnt::{Font, LoadingMode, Options};
    use serde_json::Value;

    fn string_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
        value.get(key).and_then(Value::as_str)
    }

    fn string_list(value: &Value, key: &str) -> Vec<String> {
        value
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn filter_aliases(aliases: Vec<String>, excluded: &[&str]) -> Vec<String> {
        aliases
            .into_iter()
            .filter(|alias| {
                !alias.is_empty()
                    && !excluded
                        .iter()
                        .any(|name| !name.is_empty() && alias.eq_ignore_ascii_case(name))
            })
            .collect()
    }

    /// The canonical document's `coverage.ranges` as sorted inclusive
    /// `(start, end)` pairs, and whether the document truncated them
    /// (`coverage.ranges_truncated`). Older documents without ranges yield
    /// an empty list.
    fn coverage_from_document(doc: &Value) -> (Vec<(u32, u32)>, bool) {
        let Some(coverage) = doc.get("coverage") else {
            return (Vec::new(), false);
        };
        let ranges = coverage
            .get("ranges")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let pair = item.as_array()?;
                        let start = u32::try_from(pair.first()?.as_u64()?).ok()?;
                        let end = u32::try_from(pair.get(1)?.as_u64()?).ok()?;
                        Some((start, end))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let truncated = coverage
            .get("ranges_truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        (ranges, truncated)
    }

    /// Map the canonical face-facts document (as served by
    /// `Font::face_facts_json` / the C ABI's `OP_FACE_FACTS`) to Fontist's
    /// [`FaceFacts`]. `axis_name` resolves a `name_id` to its display name
    /// (usually the face's `name` table lookup); `traits` and
    /// `codepoint_count` come from the typed `Font::traits()` /
    /// `Font::codepoint_count()` accessors, while `coverage_ranges` and
    /// `coverage_ranges_truncated` are read from the document's `coverage`
    /// object.
    pub(crate) fn face_facts_from_document(
        doc: &Value,
        axis_name: &dyn Fn(u16) -> Option<String>,
        weight: i32,
        italic: bool,
        codepoint_count: u32,
    ) -> Option<FaceFacts> {
        let names = doc.get("names").filter(|names| names.is_object())?;
        let family = string_at(names, "family")?;
        if family.is_empty() {
            return None;
        }
        let style = string_at(names, "style").unwrap_or("Regular").to_string();
        let legacy_family = string_at(names, "legacy_family").map(str::to_owned);
        let legacy_style = string_at(names, "legacy_style").map(str::to_owned);

        let family_name = legacy_family.clone().unwrap_or_else(|| family.to_string());
        let preferred_family_name = legacy_family
            .as_deref()
            .filter(|legacy| !legacy.eq_ignore_ascii_case(family))
            .map(|_| family.to_string());
        let style_type = legacy_style.clone().unwrap_or_else(|| style.clone());
        let preferred_subfamily_name = legacy_style
            .as_deref()
            .filter(|legacy| !legacy.eq_ignore_ascii_case(&style))
            .map(|_| style.clone());

        let wws = names.get("wws").and_then(Value::as_array).and_then(|pair| {
            let family = pair.first().and_then(Value::as_str)?;
            let style = pair.get(1).and_then(Value::as_str).unwrap_or("Regular");
            Some((family.to_string(), style.to_string()))
        });
        let (wws_family_name, wws_subfamily_name) = match wws {
            Some((family, style)) => (Some(family), Some(style)),
            None => (None, None),
        };

        let family_aliases = filter_aliases(
            string_list(names, "family_aliases"),
            &[family, family_name.as_str()],
        );
        let style_aliases = filter_aliases(
            string_list(names, "style_aliases"),
            &[style.as_str(), style_type.as_str()],
        );

        let full_name = string_at(names, "full_name")
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{family_name} {style_type}"));
        let postscript_name = string_at(names, "postscript_name").map(str::to_owned);

        let kind_doc = doc.get("kind");
        let kind = kind_doc
            .and_then(|kind| string_at(kind, "format"))
            .and_then(FaceKind::from_name);
        let font_class = kind_doc
            .and_then(|kind| string_at(kind, "class"))
            .and_then(font_class_from_name);

        let group_doc = doc.get("group");
        let group = group_doc
            .and_then(|group| string_at(group, "group"))
            .and_then(font_group_from_name);
        let native_name = group_doc
            .and_then(|group| group.get("native"))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);

        let variable_font = doc
            .get("variable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut variable_axes = Vec::new();
        let mut axis_facts = Vec::new();
        if let Some(axes) = doc.get("axes").and_then(Value::as_array) {
            for axis in axes {
                let Some(tag) = string_at(axis, "tag") else {
                    continue;
                };
                let raw = |key: &str| axis.get(key).and_then(Value::as_f64);
                let (min, default, max) = (
                    raw("min_raw").unwrap_or(0.0) as f32 / 65536.0,
                    raw("default_raw").unwrap_or(0.0) as f32 / 65536.0,
                    raw("max_raw").unwrap_or(0.0) as f32 / 65536.0,
                );
                let name_id = axis
                    .get("name_id")
                    .and_then(Value::as_u64)
                    .and_then(|id| u16::try_from(id).ok());
                let name = name_id
                    .and_then(axis_name)
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| tag.to_string());
                variable_axes.push(tag.to_string());
                axis_facts.push(AxisFact {
                    tag: tag.to_string(),
                    name,
                    min,
                    default,
                    max,
                });
            }
        }

        let format = string_at(doc, "format").map(str::to_owned);
        let (coverage_ranges, coverage_ranges_truncated) = coverage_from_document(doc);

        Some(FaceFacts {
            full_name,
            family_name,
            style_type,
            preferred_family_name,
            preferred_subfamily_name,
            wws_family_name,
            wws_subfamily_name,
            family_aliases,
            style_aliases,
            postscript_name,
            kind,
            font_class,
            group,
            native_name,
            weight: Some(weight),
            italic: Some(italic),
            variable_font,
            variable_axes,
            axis_facts,
            format,
            codepoint_count: Some(codepoint_count),
            coverage_ranges,
            coverage_ranges_truncated,
        })
    }

    /// The canonical per-face facts document of one face, as a JSON value
    /// (the schema the C ABI's `OP_FACE_FACTS` serves).
    pub fn canonical_face_facts(bytes: &[u8], font_index: usize) -> Option<Value> {
        let font = Font::load(
            bytes,
            font_index,
            Options {
                mode: LoadingMode::Full,
                lazy: false,
            },
        )
        .ok()?;
        let rendered = font.face_facts_json().render();
        serde_json::from_str(&rendered).ok()
    }

    /// Read one face's facts from in-memory font bytes. `font_index` selects
    /// the face of a collection (`0` for a single-face font).
    pub fn read_face_facts(bytes: &[u8], font_index: usize) -> Option<FaceFacts> {
        let font = Font::load(
            bytes,
            font_index,
            Options {
                mode: LoadingMode::Full,
                lazy: false,
            },
        )
        .ok()?;
        let rendered = font.face_facts_json().render();
        let doc: Value = serde_json::from_str(&rendered).ok()?;
        let name = font.name().ok().flatten();
        let axis_name = |id: u16| name.as_ref().and_then(|name| name.english_or_first(id));
        let traits = font.traits();
        let codepoint_count = u32::try_from(font.codepoint_count()).unwrap_or(u32::MAX);
        face_facts_from_document(
            &doc,
            &axis_name,
            i32::from(traits.weight),
            traits.italic,
            codepoint_count,
        )
    }

    /// Read one face's facts from a file on disk. `collection_index` selects
    /// the face of a collection (`None` or `0` for the first / a single font).
    pub fn read_face_facts_path(
        path: &std::path::Path,
        collection_index: Option<i64>,
    ) -> Option<FaceFacts> {
        let bytes = std::fs::read(path).ok()?;
        let index = collection_index.unwrap_or(0).max(0) as usize;
        read_face_facts(&bytes, index)
    }

    /// A located index entry for one face of a font file, with the face
    /// traits read through fontisan-rs.
    pub fn read_located(
        path: &std::path::Path,
        collection_index: Option<i64>,
    ) -> Option<LocatedFont> {
        let facts = read_face_facts_path(path, collection_index)?;
        let mut entry = LocatedFont {
            path: path.to_string_lossy().into_owned(),
            collection_index,
            ..LocatedFont::default()
        };
        facts.apply_to(&mut entry);
        Some(entry)
    }

    /// One face's authoritative coverage ranges from in-memory font bytes:
    /// sorted inclusive `(start, end)` pairs from fontisan-rs's best Unicode
    /// cmap subtable (format 12 preferred over format 4), untruncated.
    /// `None` when the face cannot be loaded.
    pub fn read_coverage_ranges(bytes: &[u8], font_index: usize) -> Option<Vec<(u32, u32)>> {
        let font = Font::load(
            bytes,
            font_index,
            Options {
                mode: LoadingMode::Full,
                lazy: false,
            },
        )
        .ok()?;
        Some(font.coverage_ranges())
    }

    /// [`read_coverage_ranges`] for one face of a file on disk: `None` when
    /// the file or face cannot be read, or `collection_index` is negative.
    pub fn read_coverage_ranges_path(
        path: &std::path::Path,
        collection_index: Option<i64>,
    ) -> Option<Vec<(u32, u32)>> {
        let index = match collection_index {
            None => 0usize,
            Some(index) => usize::try_from(index).ok()?,
        };
        let bytes = std::fs::read(path).ok()?;
        read_coverage_ranges(&bytes, index)
    }

    /// Every face of a font file as located rows: one row per face, in
    /// collection order. A collection's faces carry
    /// `collection_index: Some(0)`, `Some(1)`, ...; a single-face file's row
    /// carries `None`. Files that cannot be read, or faces with no readable
    /// facts, yield no row; malformed files never panic.
    pub fn read_located_file(path: &std::path::Path) -> Vec<LocatedFont> {
        let Ok(bytes) = std::fs::read(path) else {
            return Vec::new();
        };
        let Some(count) = fontisan::sfnt::face_count(&bytes).filter(|&count| count > 0) else {
            return Vec::new();
        };
        let is_collection = count > 1;
        let mut rows = Vec::with_capacity(count);
        for index in 0..count {
            let Some(facts) = read_face_facts(&bytes, index) else {
                continue;
            };
            let mut entry = LocatedFont {
                path: path.to_string_lossy().into_owned(),
                collection_index: if is_collection {
                    i64::try_from(index).ok()
                } else {
                    None
                },
                ..LocatedFont::default()
            };
            facts.apply_to(&mut entry);
            rows.push(entry);
        }
        rows
    }
}

#[cfg(feature = "fontisan-engine")]
pub use bridge::{
    canonical_face_facts, read_coverage_ranges, read_coverage_ranges_path, read_face_facts,
    read_face_facts_path, read_located, read_located_file,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_accept_the_canonical_snake_case_spelling() {
        assert_eq!(
            font_class_from_name("slab_serif"),
            Some(FontClass::SlabSerif)
        );
        assert_eq!(
            font_class_from_name("sans_serif"),
            Some(FontClass::SansSerif)
        );
        assert_eq!(
            font_class_from_name("sans-serif"),
            Some(FontClass::SansSerif)
        );
        assert_eq!(font_class_from_name("serif"), Some(FontClass::Serif));
        assert_eq!(font_class_from_name("nonsense"), None);
    }

    #[test]
    fn group_names_accept_the_canonical_snake_case_spelling() {
        assert_eq!(
            font_group_from_name("chinese_simplified"),
            Some(FontGroup::ChineseSimplified)
        );
        assert_eq!(
            font_group_from_name("chinese-traditional"),
            Some(FontGroup::ChineseTraditional)
        );
        assert_eq!(font_group_from_name("japanese"), Some(FontGroup::Japanese));
        assert_eq!(font_group_from_name("korean"), Some(FontGroup::Korean));
        assert_eq!(font_group_from_name("western"), Some(FontGroup::Western));
        assert_eq!(font_group_from_name("nonsense"), None);
    }
}

#[cfg(all(test, feature = "fontisan-engine"))]
mod document_tests {
    use super::*;
    use serde_json::json;

    fn canonical_document() -> serde_json::Value {
        json!({
            "index": 0,
            "format": "otf",
            "names": {
                "family": "Kepler Std",
                "style": "Bold Display",
                "legacy_family": "Kepler Std Bold Display",
                "legacy_style": "Regular",
                "legacy_family_split": true,
                "wws": ["Kepler Std Display", "Bold"],
                "family_aliases": ["Kepler Std", "Kepler Std Bold Display", "Kepler Legacy"],
                "style_aliases": ["Bold Display", "Regular", "BoldText"],
                "full_name": "Kepler Std Bold Display",
                "postscript_name": "KeplerStd-BoldDisplay"
            },
            "traits": {"weight": 700, "italic": false},
            "kind": {"format": "variable", "class": "serif", "panose": [2,2,5,3,5,0,0,0,0,0]},
            "group": {"group": "japanese", "native": "ケプラー"},
            "line_metrics": null,
            "vertical": {},
            "features": {"tags": [], "stylistic_sets": {}},
            "variable": true,
            "axes": [
                {"tag": "wght", "min_raw": 6553600, "default_raw": 26214400,
                 "max_raw": 58982400, "name_id": 256},
                {"tag": "opsz", "min_raw": 393216, "default_raw": 786432,
                 "max_raw": 4718592, "name_id": 257}
            ],
            "named_instance_count": 4,
            "coverage": {
                "codepoints": 1234,
                "ranges": [[32, 126], [160, 255], [0x4E00, 0x4E2F]]
            }
        })
    }

    #[test]
    fn maps_the_canonical_document_to_face_facts() {
        let doc = canonical_document();
        let axis_name = |id: u16| match id {
            256 => Some("Weight".to_string()),
            257 => Some("Optical Size".to_string()),
            _ => None,
        };
        let facts = bridge::face_facts_from_document(&doc, &axis_name, 700, false, 1234)
            .expect("facts map");
        assert_eq!(facts.family_name, "Kepler Std Bold Display");
        assert_eq!(facts.preferred_family_name.as_deref(), Some("Kepler Std"));
        assert_eq!(facts.style_type, "Regular");
        assert_eq!(
            facts.preferred_subfamily_name.as_deref(),
            Some("Bold Display")
        );
        assert_eq!(facts.wws_family_name.as_deref(), Some("Kepler Std Display"));
        assert_eq!(facts.wws_subfamily_name.as_deref(), Some("Bold"));
        assert_eq!(facts.family_aliases, vec!["Kepler Legacy"]);
        assert_eq!(facts.style_aliases, vec!["BoldText"]);
        assert_eq!(facts.full_name, "Kepler Std Bold Display");
        assert_eq!(
            facts.postscript_name.as_deref(),
            Some("KeplerStd-BoldDisplay")
        );
        assert_eq!(facts.kind, Some(FaceKind::Variable));
        assert_eq!(facts.font_class, Some(FontClass::Serif));
        assert_eq!(facts.group, Some(FontGroup::Japanese));
        assert_eq!(facts.native_name.as_deref(), Some("ケプラー"));
        assert_eq!(facts.weight, Some(700));
        assert_eq!(facts.italic, Some(false));
        assert!(facts.variable_font);
        assert_eq!(facts.variable_axes, vec!["wght", "opsz"]);
        assert_eq!(facts.axis_facts[0].name, "Weight");
        assert_eq!(facts.axis_facts[0].min, 100.0);
        assert_eq!(facts.axis_facts[0].default, 400.0);
        assert_eq!(facts.axis_facts[0].max, 900.0);
        assert_eq!(facts.axis_facts[1].name, "Optical Size");
        assert_eq!(facts.axis_facts[1].default, 12.0);
        assert_eq!(facts.format.as_deref(), Some("otf"));
        assert_eq!(facts.codepoint_count, Some(1234));
        assert_eq!(
            facts.coverage_ranges,
            vec![(32, 126), (160, 255), (0x4E00, 0x4E2F)]
        );
        assert!(!facts.coverage_ranges_truncated);
    }

    #[test]
    fn coverage_ranges_are_optional_and_flag_truncation() {
        let mut doc = canonical_document();
        doc["coverage"] = json!({
            "codepoints": 20000,
            "ranges": [[65, 90], ["bad"], [128, 300]],
            "ranges_truncated": true
        });
        let facts = bridge::face_facts_from_document(&doc, &|_| None, 400, false, 20000)
            .expect("facts map");
        assert_eq!(facts.coverage_ranges, vec![(65, 90), (128, 300)]);
        assert!(facts.coverage_ranges_truncated);

        let mut older = canonical_document();
        older["coverage"] = json!({"codepoints": 1234});
        let facts = bridge::face_facts_from_document(&older, &|_| None, 400, false, 1234)
            .expect("facts map");
        assert!(facts.coverage_ranges.is_empty());
        assert!(!facts.coverage_ranges_truncated);
    }

    #[test]
    fn falls_back_to_the_axis_tag_when_no_name_resolves() {
        let doc = canonical_document();
        let facts =
            bridge::face_facts_from_document(&doc, &|_| None, 700, false, 0).expect("facts map");
        assert_eq!(facts.axis_facts[0].name, "wght");
        assert_eq!(facts.codepoint_count, Some(0));
    }

    #[test]
    fn a_face_without_names_maps_to_none() {
        let doc = json!({"names": null, "traits": {"weight": 400, "italic": false}});
        assert!(bridge::face_facts_from_document(&doc, &|_| None, 400, false, 0).is_none());
    }

    #[test]
    fn same_family_and_style_names_are_not_duplicated_as_preferred() {
        let doc = json!({
            "names": {
                "family": "Overpass",
                "style": "Regular",
                "legacy_family": "Overpass",
                "legacy_style": "Regular",
                "wws": null,
                "family_aliases": ["Overpass"],
                "style_aliases": ["Regular"],
                "full_name": "Overpass Regular",
                "postscript_name": "Overpass-Regular"
            },
            "traits": {"weight": 400, "italic": false},
            "kind": {"format": "opentype", "class": "sans_serif", "panose": [0,0,0,0,0,0,0,0,0,0]},
            "group": {"group": "western", "native": null},
            "variable": false,
            "axes": [],
            "format": "otf"
        });
        let facts =
            bridge::face_facts_from_document(&doc, &|_| None, 400, false, 42).expect("facts map");
        assert_eq!(facts.family_name, "Overpass");
        assert_eq!(facts.preferred_family_name, None);
        assert_eq!(facts.style_type, "Regular");
        assert_eq!(facts.preferred_subfamily_name, None);
        assert!(facts.family_aliases.is_empty());
        assert!(facts.style_aliases.is_empty());
        assert_eq!(facts.font_class, Some(FontClass::SansSerif));
        assert_eq!(facts.group, Some(FontGroup::Western));
        assert_eq!(facts.native_name, None);
    }
}
