//! Installed-font index entries and the family lookups the weight and
//! manifest surfaces perform over them.
//!
//! [`LocatedFont`] mirrors `Fontist::SystemIndexFont` (one indexed face of
//! an installed font file; a collection has one entry per face sharing the
//! `path`, distinguished by `collection_index`). The lookup helpers mirror
//! `Fontist::SystemFont`:
//!
//! - [`find_styles`] — the family's own bucket: `family_name` matches
//!   (`SystemIndexFontCollection#find`, keyed by `family_name.downcase`)
//! - [`typographic_family_cuts`] — cuts whose `preferred_family_name`
//!   (name ID 16) is the requested family, so a named-instance family
//!   ("Source Sans 3 SemiBold") joins its base family
//!   (fontist/fontist#591)
//! - [`sibling_family_cuts`] — cuts whose RIBBI family extends the
//!   requested one by a pure weight suffix ("Noto Sans Condensed Light"
//!   for "Noto Sans Condensed"), never a suffix naming a width too
//!   (fontist/fontist#607)

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// A face's font format, as font menus show it (DesignCraft `kind.rs`
/// `FontFormat`; pure per-face fact owned by fontisan-rs and stored on the
/// index entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FaceKind {
    #[serde(rename = "truetype")]
    TrueType,
    #[serde(rename = "opentype")]
    OpenType,
    #[serde(rename = "variable")]
    Variable,
    #[serde(rename = "color")]
    Color,
}

impl FaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TrueType => "truetype",
            Self::OpenType => "opentype",
            Self::Variable => "variable",
            Self::Color => "color",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "truetype" | "ttf" => Some(Self::TrueType),
            "opentype" | "otf" => Some(Self::OpenType),
            "variable" | "vf" => Some(Self::Variable),
            "color" | "colour" => Some(Self::Color),
            _ => None,
        }
    }
}

/// A face's classification (DesignCraft `kind.rs` `FontClass`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontClass {
    #[serde(rename = "serif")]
    Serif,
    #[serde(rename = "slab-serif")]
    SlabSerif,
    #[serde(rename = "sans-serif")]
    SansSerif,
    #[serde(rename = "script")]
    Script,
    #[serde(rename = "monospaced")]
    Monospaced,
    #[serde(rename = "decorative")]
    Decorative,
    #[serde(rename = "symbol")]
    Symbol,
    #[serde(rename = "other")]
    Other,
}

impl FontClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Serif => "serif",
            Self::SlabSerif => "slab-serif",
            Self::SansSerif => "sans-serif",
            Self::Script => "script",
            Self::Monospaced => "monospaced",
            Self::Decorative => "decorative",
            Self::Symbol => "symbol",
            Self::Other => "other",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "serif" => Some(Self::Serif),
            "slab-serif" | "slab serif" | "slabserif" => Some(Self::SlabSerif),
            "sans-serif" | "sans serif" | "sansserif" => Some(Self::SansSerif),
            "script" => Some(Self::Script),
            "monospaced" | "monospace" => Some(Self::Monospaced),
            "decorative" => Some(Self::Decorative),
            "symbol" => Some(Self::Symbol),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// The font menu group a family belongs to (DesignCraft `group.rs`
/// `FontGroup`), in menu order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FontGroup {
    #[serde(rename = "western")]
    Western,
    #[serde(rename = "japanese")]
    Japanese,
    #[serde(rename = "chinese-simplified")]
    ChineseSimplified,
    #[serde(rename = "chinese-traditional")]
    ChineseTraditional,
    #[serde(rename = "korean")]
    Korean,
}

impl FontGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Western => "western",
            Self::Japanese => "japanese",
            Self::ChineseSimplified => "chinese-simplified",
            Self::ChineseTraditional => "chinese-traditional",
            Self::Korean => "korean",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "western" => Some(Self::Western),
            "japanese" => Some(Self::Japanese),
            "chinese-simplified" | "chinese_simplified" => Some(Self::ChineseSimplified),
            "chinese-traditional" | "chinese_traditional" => Some(Self::ChineseTraditional),
            "korean" => Some(Self::Korean),
            _ => None,
        }
    }
}

/// One variable-font axis: tag, its name, and the min/default/max values
/// (DesignCraft `axes`: `(tag, name, min, default, max)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AxisFact {
    pub tag: String,
    pub name: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

impl Default for AxisFact {
    fn default() -> Self {
        Self {
            tag: String::new(),
            name: String::new(),
            min: 0.0,
            default: 0.0,
            max: 0.0,
        }
    }
}

/// One installed face, mirroring `Fontist::SystemIndexFont`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocatedFont {
    pub path: String,
    pub full_name: String,
    pub family_name: String,
    /// `SystemIndexFont#type` (its `subfamily` alias): "Regular",
    /// "Bold Italic", ...
    #[serde(rename = "type", alias = "subfamily")]
    pub style_type: String,
    pub preferred_family_name: Option<String>,
    pub preferred_subfamily_name: Option<String>,
    /// Face position inside a `.ttc`/`.otc`: each face has its own OS/2
    /// weight (metanorma/metanorma-pdfa#134).
    pub collection_index: Option<i64>,
    pub variable_font: bool,
    pub variable_axes: Vec<String>,
    pub format: Option<String>,
    // --- optional face traits (index format v5; added for fontist/fontist#706)
    // Every field is optional and skipped when unset so the index-v1 wire
    // shapes the older kernel operations exchanged stay byte-identical.
    /// WWS family name (name ID 21).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wws_family_name: Option<String>,
    /// WWS subfamily name (name ID 22).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wws_subfamily_name: Option<String>,
    /// Other family names the face is known by (localized / legacy names).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub family_aliases: Vec<String>,
    /// Other style names the face is known by (localized subfamily names).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub style_aliases: Vec<String>,
    /// PostScript name (name ID 6).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postscript_name: Option<String>,
    /// Font format as the font menus show it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<FaceKind>,
    /// Font classification.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_class: Option<FontClass>,
    /// Font menu group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<FontGroup>,
    /// The family's own name in its group's language, when it differs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_name: Option<String>,
    /// Style trait: CSS/OS/2 weight.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<i32>,
    /// Style trait: italic/oblique slant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// Variable-font axis facts (min/default/max and name), when known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub axis_facts: Vec<AxisFact>,
}

impl LocatedFont {
    /// The face's typographic family: `preferred_family_name` (name ID 16)
    /// when present, otherwise `family_name` (name ID 1).
    pub fn typographic_family(&self) -> &str {
        self.preferred_family_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.family_name)
    }

    /// The face's typographic style: `preferred_subfamily_name` (name ID 17)
    /// when present, otherwise the `type` subfamily.
    pub fn typographic_style(&self) -> &str {
        self.preferred_subfamily_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.style_type)
    }

    /// The face's WWS names (`(family, style)`), when it has a WWS family.
    pub fn wws(&self) -> Option<(&str, &str)> {
        let family = self.wws_family_name.as_deref().filter(|s| !s.is_empty())?;
        let style = self
            .wws_subfamily_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("Regular");
        Some((family, style))
    }

    /// Identity of the face: its file path and collection position.
    pub fn face_id(&self) -> (String, Option<i64>) {
        (self.path.clone(), self.collection_index)
    }
}

/// Ruby `String#casecmp?` for the names the lookups compare: equality
/// ignoring case (Unicode lowercasing, so non-ASCII family names match).
pub fn casecmp_eq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A weight the RIBBI scheme cannot name as a subfamily is folded into the
/// family name ("Work Sans SemiBold" / "Regular"); the file's
/// `preferred_family_name` then differs from its `family_name`.
pub fn weight_folded_into_family(entry: &LocatedFont) -> bool {
    match entry.preferred_family_name.as_deref() {
        Some(preferred) => !casecmp_eq(preferred, &entry.family_name),
        None => false,
    }
}

/// Ruby's `style_label`: a folded cut's typographic subfamily
/// (`preferred_subfamily_name`), otherwise the style's `type`.
pub fn style_label(entry: &LocatedFont) -> String {
    if weight_folded_into_family(entry) {
        if let Some(label) = &entry.preferred_subfamily_name {
            return label.clone();
        }
    }
    entry.style_type.clone()
}

/// `SystemIndexFontCollection#find`'s family bucket: `family_name` equals
/// `font` ignoring case, optionally narrowed to one style type.
pub fn find_styles<'a>(
    located: &'a [LocatedFont],
    font: &str,
    style: Option<&str>,
) -> Vec<&'a LocatedFont> {
    let key = font.to_lowercase();
    located
        .iter()
        .filter(|entry| {
            entry.family_name.to_lowercase() == key
                && style.is_none_or(|style| casecmp_eq(&entry.style_type, style))
        })
        .collect()
}

/// Cuts whose typographic family (`preferred_family_name`) is the
/// requested family, optionally narrowed to one style type
/// (`SystemFont.typographic_family_cuts`).
pub fn typographic_family_cuts<'a>(
    located: &'a [LocatedFont],
    font: &str,
    style: Option<&str>,
) -> Vec<&'a LocatedFont> {
    located
        .iter()
        .filter(|entry| {
            entry
                .preferred_family_name
                .as_deref()
                .is_some_and(|preferred| casecmp_eq(preferred, font))
                && style.is_none_or(|style| casecmp_eq(&entry.style_type, style))
        })
        .collect()
}

/// Cuts whose RIBBI family extends the requested one by a pure weight
/// suffix — the shape a width-combined family's weight instances carry
/// (fontist/fontist#607). A suffix naming more than a weight
/// ("Condensed Light") belongs to another family's tree and never joins.
pub fn sibling_family_cuts<'a>(
    located: &'a [LocatedFont],
    font: &str,
    style: Option<&str>,
) -> Vec<&'a LocatedFont> {
    let prefix = format!("{} ", font.to_lowercase());
    located
        .iter()
        .filter(|entry| {
            let family = entry.family_name.to_lowercase();
            let Some(suffix) = family.strip_prefix(&prefix) else {
                return false;
            };
            crate::weights::pure_weight_name(suffix)
                && style.is_none_or(|style| casecmp_eq(&entry.style_type, style))
        })
        .collect()
}

/// The three lookups combined and deduplicated by `(path, collection_index)`
/// in first-seen order — the entries `SystemFont.find_styles`,
/// `typographic_family_cuts` and `sibling_family_cuts` return to the weight
/// and manifest surfaces.
///
/// `located` is the candidate pool in index order (fontist, user, system):
/// the order the Ruby lookups walk the three indexes in.
pub fn entries_for_family(
    located: &[LocatedFont],
    font: &str,
    style: Option<&str>,
) -> Vec<LocatedFont> {
    let mut out = Vec::new();
    let mut seen: HashSet<(String, Option<i64>)> = HashSet::new();
    for entry in find_styles(located, font, style)
        .into_iter()
        .chain(typographic_family_cuts(located, font, style))
        .chain(sibling_family_cuts(located, font, style))
    {
        if seen.insert((entry.path.clone(), entry.collection_index)) {
            out.push(entry.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        family: &str,
        style: &str,
        preferred_family: Option<&str>,
        preferred_subfamily: Option<&str>,
    ) -> LocatedFont {
        LocatedFont {
            path: format!("/fonts/{family}-{style}.ttf"),
            full_name: format!("{family} {style}"),
            family_name: family.to_string(),
            style_type: style.to_string(),
            preferred_family_name: preferred_family.map(str::to_string),
            preferred_subfamily_name: preferred_subfamily.map(str::to_string),
            ..LocatedFont::default()
        }
    }

    #[test]
    fn style_label_uses_the_typographic_subfamily_only_when_folded() {
        let plain = entry("Work Sans", "Bold", Some("Work Sans"), Some("Bold"));
        assert_eq!(style_label(&plain), "Bold");

        let folded = entry(
            "Work Sans SemiBold",
            "Regular",
            Some("Work Sans"),
            Some("SemiBold"),
        );
        assert_eq!(style_label(&folded), "SemiBold");
    }

    #[test]
    fn the_three_lookups_join_named_instances_and_sibling_families() {
        let located = vec![
            entry("Source Sans 3", "Regular", None, None),
            entry(
                "Source Sans 3 SemiBold",
                "Regular",
                Some("Source Sans 3"),
                Some("SemiBold"),
            ),
            entry("Noto Sans Condensed Light", "Regular", None, None),
            entry("Other Family", "Regular", None, None),
        ];

        // Own family + typographic family cuts for the base family.
        let base = entries_for_family(&located, "Source Sans 3", None);
        assert_eq!(base.len(), 2);
        assert_eq!(base[1].family_name, "Source Sans 3 SemiBold");

        // The width-combined weight instance joins through its pure weight suffix.
        let condensed = entries_for_family(&located, "Noto Sans Condensed", None);
        assert_eq!(condensed.len(), 1);
        assert_eq!(condensed[0].family_name, "Noto Sans Condensed Light");

        // A width token beside the weight token never joins a plain family.
        let plain = entries_for_family(&located, "Noto Sans", None);
        assert!(plain.is_empty());
    }

    #[test]
    fn entries_are_deduplicated_by_path_and_collection_face() {
        let mut first = entry("Family", "Regular", None, None);
        first.path = "/fonts/Pack.ttc".to_string();
        first.collection_index = Some(0);
        let mut second = first.clone();
        second.collection_index = Some(1);
        second.family_name = "Family Light".to_string();
        second.full_name = "Family Light".to_string();

        let located = vec![first.clone(), first.clone(), second];
        let found = entries_for_family(&located, "Family", Some("Regular"));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].collection_index, Some(0));
        assert_eq!(found[1].collection_index, Some(1));
    }
}
