//! Pure per-face facts, bridging fontisan-rs's sfnt tables to Fontist's index
//! entry traits until fontisan-rs exposes a first-class face-fact API
//! (fontist/fontisan-rs#81).
//!
//! The split: **fontisan-rs owns pure per-face facts** (names, kinds,
//! metrics, vertical metrics, features, shaping, cmap coverage);
//! **fontist owns discovery, the catalog/index, scoped views, resolution and
//! fallback policy**. This module is the read side of that boundary for the
//! index builder: it turns one face of a font file into [`FaceFacts`] using
//! the published `fontisan` crate's public sfnt model
//! ([`fontisan::sfnt::Font`]: `name`, `OS/2`, `head`, `post`, `fvar` and the
//! table directory). The policy in [`crate::scoped`] never parses font bytes
//! and consumes only [`LocatedFont`] rows.
//!
//! What is not yet available from the published crate and is therefore
//! recorded as the API need for fontist/fontisan-rs#81 (see `docs/
//! face-facts.md`): a typed `FaceFacts` document (names incl. WWS and
//! localized aliases, kind/class/panose, group/native name, weight/italic,
//! axis facts), cmap coverage ranges per face, vertical metrics and OpenType
//! feature tags. This module reads names, weight/italic, axes, file format
//! and group/class from the tables the crate does expose; `meta` table
//! (`dlng`/`slng`) group detection and cmap coverage are the two facts it
//! cannot read yet.
//!
//! Classification rules are adapted from DesignCraft's `kind.rs` and
//! `group.rs` (storytold/designcraft main f141dd47; MIT OR Apache-2.0,
//! Copyright (c) 2026 ArtCraft Team and the DesignCraft contributors).

use crate::located::{AxisFact, FaceKind, FontClass, FontGroup, LocatedFont};
use serde::{Deserialize, Serialize};

/// The per-face facts read from one face of a font file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceFacts {
    pub full_name: String,
    /// Legacy family name (name ID 1).
    pub family_name: String,
    /// Legacy subfamily name (name ID 2), `"Regular"` when absent.
    pub style_type: String,
    /// Typographic family name (name ID 16), when present.
    pub preferred_family_name: Option<String>,
    /// Typographic subfamily name (name ID 17), when present.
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

/// The class from PANOSE (family kind, serif style, proportion), else the IBM
/// family class in OS/2, else the family name (DesignCraft `kind.rs`
/// `classify`).
pub fn classify_font_class(
    panose: &[u8; 10],
    ibm_class: u8,
    fixed_pitch: bool,
    family: &str,
) -> FontClass {
    let name = family.to_lowercase();
    let named = |words: &[&str]| words.iter().any(|w| name.contains(w));
    // PANOSE proportion 9 is monospaced (Latin text).
    if fixed_pitch || (panose[0] == 2 && panose[3] == 9) || named(&["mono", "courier", " code"]) {
        return FontClass::Monospaced;
    }
    match panose[0] {
        3 => return FontClass::Script,
        4 => return FontClass::Decorative,
        5 => return FontClass::Symbol,
        2 => match panose[1] {
            // Square serifs are slabs; cove, bone, triangle… serifs are serifs.
            6 => return FontClass::SlabSerif,
            2..=10 => return FontClass::Serif,
            11..=15 => return FontClass::SansSerif,
            _ => {}
        },
        _ => {}
    }
    match ibm_class {
        1 | 2 | 3 | 7 => FontClass::Serif,
        4 | 5 => FontClass::SlabSerif,
        8 => FontClass::SansSerif,
        9 => FontClass::Decorative,
        10 => FontClass::Script,
        12 => FontClass::Symbol,
        _ if named(&["slab"]) => FontClass::SlabSerif,
        _ if named(&[
            "sans",
            "grotesk",
            "grotesque",
            "gothic",
            "helvetica",
            "arial",
        ]) =>
        {
            FontClass::SansSerif
        }
        _ if named(&["script", "hand", "brush"]) => FontClass::Script,
        _ if named(&["serif"]) => FontClass::Serif,
        _ => FontClass::Other,
    }
}

/// The CJK group a language ID names (Windows platform 3, Macintosh platform
/// 1), as DesignCraft's `group_of_language`.
pub fn group_of_language(platform: u16, language: u16) -> Option<FontGroup> {
    match (platform, language) {
        (3, 0x0411) | (1, 11) => Some(FontGroup::Japanese),
        (3, 0x0804 | 0x1004) | (1, 33) => Some(FontGroup::ChineseSimplified),
        (3, 0x0404 | 0x0C04 | 0x1404) | (1, 19) => Some(FontGroup::ChineseTraditional),
        (3, 0x0412) | (1, 23) => Some(FontGroup::Korean),
        _ => None,
    }
}

/// The CJK group a family name's region tag names (`Noto Sans CJK SC`,
/// `Source Han Serif TC`, `PingFang HK`, `Hiragino Sans GB`), as DesignCraft's
/// `family_tag_group`.
pub fn family_tag_group(family: &str) -> Option<FontGroup> {
    family
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .find_map(|word| match word {
            "JP" => Some(FontGroup::Japanese),
            "SC" | "CN" | "GB" => Some(FontGroup::ChineseSimplified),
            "TC" | "HK" | "TW" | "MO" | "HC" => Some(FontGroup::ChineseTraditional),
            "KR" => Some(FontGroup::Korean),
            _ => None,
        })
}

/// The CJK groups of the OS/2 code page ranges the font lists (JIS, Chinese
/// Simplified, Korean Wansung, Chinese Traditional, Korean Johab), in menu
/// order; `None` when it lists none.
pub fn code_page_groups(code_page_range: Option<[u32; 2]>) -> Option<Vec<FontGroup>> {
    let [r1, r2] = code_page_range?;
    if r1 == 0 && r2 == 0 {
        return None;
    }
    let bits = [
        (17, FontGroup::Japanese),
        (18, FontGroup::ChineseSimplified),
        (19, FontGroup::Korean),
        (20, FontGroup::ChineseTraditional),
        (21, FontGroup::Korean),
    ];
    let mut groups: Vec<FontGroup> = bits
        .into_iter()
        .filter(|(b, _)| r1 & (1 << b) != 0)
        .map(|(_, g)| g)
        .collect();
    groups.sort();
    groups.dedup();
    Some(groups)
}

#[cfg(feature = "fontisan-engine")]
mod bridge {
    use super::*;
    use crate::scoped::{style_italic, style_weight};
    use fontisan::sfnt::{Font, LoadingMode, Name, Options};
    use std::collections::BTreeSet;

    /// A name record's decoded text: the Windows/en-US or Macintosh/English
    /// record when present, else the first record for `id` that decodes.
    pub fn name_value(name: &Name, id: u16) -> Option<String> {
        name.english_name(id).filter(|s| !s.is_empty()).or_else(|| {
            name.records
                .iter()
                .filter(|r| r.name_id == id)
                .find_map(|r| name.decode(r).filter(|s| !s.is_empty()))
        })
    }

    /// Every distinct decoded value of `ids` (localized names included).
    pub fn all_names(name: &Name, ids: &[u16]) -> Vec<String> {
        let mut values = BTreeSet::new();
        for id in ids {
            for record in name.records.iter().filter(|r| r.name_id == *id) {
                if let Some(text) = name.decode(record) {
                    let text = text.trim().to_string();
                    if !text.is_empty() {
                        values.insert(text);
                    }
                }
            }
        }
        values.into_iter().collect()
    }

    fn name_group(name: &Name) -> Option<FontGroup> {
        const FAMILY_IDS: [u16; 2] = [16, 1];
        name.records
            .iter()
            .filter(|r| FAMILY_IDS.contains(&r.name_id))
            .filter_map(|r| group_of_language(r.platform_id, r.language_id))
            .min()
    }

    fn native_name(name: &Name, group: FontGroup) -> Option<String> {
        if group == FontGroup::Western {
            return None;
        }
        for id in [16u16, 1] {
            for record in name.records.iter().filter(|r| r.name_id == id) {
                let unicode = matches!(record.platform_id, 0 | 3);
                if unicode
                    && group_of_language(record.platform_id, record.language_id) == Some(group)
                {
                    if let Some(text) = name.decode(record) {
                        let text = text.trim().to_string();
                        if !text.is_empty() {
                            return Some(text);
                        }
                    }
                }
            }
        }
        None
    }

    fn face_group(name: &Name, os2: Option<&fontisan::sfnt::Os2>, family: &str) -> FontGroup {
        if let Some(group) = name_group(name) {
            return group;
        }
        let pages = code_page_groups(os2.and_then(|t| t.code_page_range));
        if let Some(pages) = pages {
            return pages
                .iter()
                .copied()
                .find(|g| family_tag_group(family) == Some(*g))
                .or_else(|| pages.first().copied())
                .unwrap_or(FontGroup::Western);
        }
        family_tag_group(family).unwrap_or(FontGroup::Western)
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
        let name = font.name().ok().flatten();
        let os2 = font.os2().ok().flatten();
        let head = font.head().ok().flatten();
        let post = font.post().ok().flatten();
        let fvar = font.fvar().ok().flatten();

        let name = name?;
        let family_name = name_value(&name, 1)?;
        let preferred_family_name = name_value(&name, 16).filter(|n| !n.is_empty());
        let style_type = name_value(&name, 2).unwrap_or_else(|| "Regular".to_string());
        let preferred_subfamily_name = name_value(&name, 17).filter(|n| !n.is_empty());
        let full_name =
            name_value(&name, 4).unwrap_or_else(|| format!("{family_name} {style_type}"));

        let typographic_family = preferred_family_name
            .clone()
            .unwrap_or_else(|| family_name.clone());
        let typographic_style = preferred_subfamily_name
            .clone()
            .unwrap_or_else(|| style_type.clone());

        let wws_family = name_value(&name, 21).filter(|n| !n.is_empty());
        let wws_style = name_value(&name, 22).filter(|n| !n.is_empty());
        let wws_family_name = wws_family
            .filter(|wf| !wf.eq_ignore_ascii_case(&typographic_family))
            .or_else(|| {
                wws_style.as_ref().and_then(|ws| {
                    (!ws.eq_ignore_ascii_case(&typographic_style))
                        .then(|| typographic_family.clone())
                })
            });
        let wws_subfamily_name = wws_family_name
            .as_ref()
            .map(|_| wws_style.unwrap_or_else(|| "Regular".to_string()));

        let legacy_family_differs = preferred_family_name
            .as_ref()
            .is_some_and(|pref| !pref.eq_ignore_ascii_case(&family_name));
        let mut family_aliases = all_names(&name, &[16, 1]);
        family_aliases.retain(|n| !n.eq_ignore_ascii_case(&typographic_family));
        let style_ids: &[u16] = if legacy_family_differs && preferred_subfamily_name.is_some() {
            &[17]
        } else {
            &[17, 2]
        };
        let mut style_aliases = all_names(&name, style_ids);
        style_aliases.retain(|n| !n.eq_ignore_ascii_case(&typographic_style));

        let postscript_name = name_value(&name, 6);

        let panose = os2.as_ref().map(|t| t.panose).unwrap_or([0u8; 10]);
        let ibm_class = os2.as_ref().map_or(0, |t| (t.s_family_class >> 8) as u8);
        let fixed_pitch = post.as_ref().is_some_and(|p| p.is_fixed_pitch != 0);
        let font_class = Some(classify_font_class(
            &panose,
            ibm_class,
            fixed_pitch,
            &typographic_family,
        ));

        let has = |tag: &str| font.has_table(tag);
        let kind = if ["COLR", "SVG ", "CBDT", "sbix"].iter().any(|t| has(t)) {
            Some(FaceKind::Color)
        } else if has("fvar") {
            Some(FaceKind::Variable)
        } else if has("CFF ") || has("CFF2") {
            Some(FaceKind::OpenType)
        } else {
            Some(FaceKind::TrueType)
        };

        let group = face_group(&name, os2.as_ref(), &typographic_family);
        let native = program_native_name(&name, &typographic_family, group);

        // Style traits: OS/2 weight/selection, else the style name.
        let weight = match os2.as_ref().map(|t| t.us_weight_class).filter(|w| *w != 0) {
            Some(w) => w as i32,
            None => style_weight(&typographic_style) as i32,
        };
        let os2_italic = os2.as_ref().is_some_and(|t| t.fs_selection & 0x0001 != 0);
        let mac_italic = head.as_ref().is_some_and(|t| t.mac_style & 0x0002 != 0);
        let italic = Some(
            os2_italic
                || mac_italic
                || fvar
                    .as_ref()
                    .map(|f| {
                        f.axes.iter().any(|a| {
                            let value = (a.default_value_raw as f32) / 65536.0;
                            (a.tag == "ital" && value >= 0.5)
                                || (a.tag == "slnt" && value.abs() > 0.1)
                        })
                    })
                    .unwrap_or(false)
                || style_italic(&typographic_style),
        );

        let mut axis_facts = Vec::new();
        let mut variable_axes = Vec::new();
        if let Some(fvar) = &fvar {
            for axis in &fvar.axes {
                variable_axes.push(axis.tag.clone());
                let name = name_value(&name, axis.name_id).unwrap_or_else(|| axis.tag.clone());
                axis_facts.push(AxisFact {
                    tag: axis.tag.clone(),
                    name,
                    min: (axis.min_value_raw as f32) / 65536.0,
                    default: (axis.default_value_raw as f32) / 65536.0,
                    max: (axis.max_value_raw as f32) / 65536.0,
                });
            }
        }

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
            group: Some(group),
            native_name: native.filter(|n| !n.eq_ignore_ascii_case(&typographic_family)),
            weight: Some(weight),
            italic,
            variable_font: fvar.is_some(),
            variable_axes,
            axis_facts,
            format: Some(font.format().as_str().to_string()),
        })
    }

    fn program_native_name(name: &Name, family: &str, group: FontGroup) -> Option<String> {
        native_name(name, group).filter(|n| n != family)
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
}

#[cfg(feature = "fontisan-engine")]
pub use bridge::{all_names, name_value, read_face_facts, read_face_facts_path, read_located};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_class_comes_from_panose_then_ibm_class_then_name() {
        let latin = |serif: u8, proportion: u8| [2, serif, 5, proportion, 5, 0, 0, 0, 0, 0];
        assert_eq!(
            classify_font_class(&latin(2, 3), 0, false, "Garamond"),
            FontClass::Serif
        );
        assert_eq!(
            classify_font_class(&latin(6, 3), 0, false, "Rockwell"),
            FontClass::SlabSerif
        );
        assert_eq!(
            classify_font_class(&latin(11, 3), 0, false, "Inter"),
            FontClass::SansSerif
        );
        assert_eq!(
            classify_font_class(&latin(11, 9), 0, false, "Inter"),
            FontClass::Monospaced
        );
        assert_eq!(
            classify_font_class(&[0; 10], 8, false, "Untitled"),
            FontClass::SansSerif
        );
        assert_eq!(
            classify_font_class(&[0; 10], 0, true, "Untitled"),
            FontClass::Monospaced
        );
        assert_eq!(
            classify_font_class(&[0; 10], 0, false, "JetBrains Mono"),
            FontClass::Monospaced
        );
        assert_eq!(
            classify_font_class(&[0; 10], 0, false, "Plain"),
            FontClass::Other
        );
    }

    #[test]
    fn groups_come_from_language_ids_and_code_pages() {
        assert_eq!(group_of_language(3, 0x0411), Some(FontGroup::Japanese));
        assert_eq!(
            group_of_language(3, 0x0804),
            Some(FontGroup::ChineseSimplified)
        );
        assert_eq!(
            group_of_language(3, 0x0C04),
            Some(FontGroup::ChineseTraditional)
        );
        assert_eq!(group_of_language(3, 0x0412), Some(FontGroup::Korean));
        assert_eq!(group_of_language(3, 0x0409), None);
        assert_eq!(
            family_tag_group("Noto Sans CJK SC"),
            Some(FontGroup::ChineseSimplified)
        );
        assert_eq!(
            family_tag_group("Source Han Serif TC"),
            Some(FontGroup::ChineseTraditional)
        );
        assert_eq!(family_tag_group("DC Sans CJK KR"), Some(FontGroup::Korean));
        assert_eq!(family_tag_group("DC Sans Sc"), None);
        assert_eq!(
            code_page_groups(Some([1 | 1 << 17 | 1 << 19, 0])),
            Some(vec![FontGroup::Japanese, FontGroup::Korean])
        );
        assert_eq!(code_page_groups(Some([0, 0])), None);
        assert_eq!(code_page_groups(None), None);
    }
}
