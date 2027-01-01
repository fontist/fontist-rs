//! Numeric font-weight resolution, mirroring the Ruby gem's
//! `Fontist::Weights` (fontist/fontist#575): the canonical CSS name mapping,
//! the pure-weight suffix check, OS/2 weight reading through fontisan-rs,
//! and the two-layer resolution order.
//!
//! Two layers, no corpus backfill:
//! - Layer 2 — a formula style's `weight:` declaration. The override channel
//!   for file-metadata disagreements, nonstandard style names ("Book",
//!   "Text") and Regular-less families.
//! - Layer 1 — derivation from the installed file: OS/2.usWeightClass
//!   (Tier 1), cross-checked against the canonical CSS name mapping of the
//!   style name (Tier 2). The file's own value wins over a disagreeing name
//!   mapping; without either, the name mapping stands.
//!
//! Font-binary parsing stays in [`fontisan`]: [`file_weight`] consumes
//! fontisan-rs's parsed OS/2 document for the requested face, and a font
//! collection (`.ttc`/`.otc`) is read per face (`font_index`), because each
//! face carries its own `us_weight_class` (metanorma/metanorma-pdfa#134).

use crate::formulas::DeclaredWeights;
use crate::located::{self, style_label, weight_folded_into_family, LocatedFont};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// CSS font-weight keywords to numeric weights (CSS Fonts Level 3 absolute
/// keyword mappings). Tokens are matched case-insensitively against the
/// words of a style name; "italic"/"oblique" carry no weight and are
/// skipped. Names outside this table ("Book", "Text", vendor inventions)
/// have no canonical number by definition.
pub const CANONICAL: &[(&str, i32)] = &[
    ("thin", 100),
    ("hairline", 100),
    ("extra light", 200),
    ("extralight", 200),
    ("ultra light", 200),
    ("ultralight", 200),
    ("light", 300),
    ("regular", 400),
    ("normal", 400),
    ("medium", 500),
    ("semi bold", 600),
    ("semibold", 600),
    ("demi bold", 600),
    ("demibold", 600),
    ("bold", 700),
    ("extra bold", 800),
    ("extrabold", 800),
    ("ultra bold", 800),
    ("ultrabold", 800),
    ("black", 900),
    ("heavy", 900),
];

const NON_WEIGHT_TOKENS: [&str; 2] = ["italic", "oblique"];

fn lookup(name: &str) -> Option<i32> {
    CANONICAL
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
}

/// Canonical CSS number for a style name ("Bold Italic" -> 700), or `None`
/// when the name carries no canonical weight keyword.
pub fn canonical_for(style_name: &str) -> Option<i32> {
    let lowercased = style_name.to_lowercase();
    let words: Vec<&str> = lowercased
        .split_whitespace()
        .filter(|w| !NON_WEIGHT_TOKENS.contains(w))
        .collect();

    if words.is_empty() {
        return None;
    }

    let joined = words.join(" ");
    if let Some(number) = lookup(&joined) {
        return Some(number);
    }

    words.iter().find_map(|w| lookup(w))
}

/// Whether a family-name suffix names a weight and nothing else
/// ("Light", "SemiBold Italic" -> true; "Condensed Light" -> false). The
/// compound must be a canonical key outright, without the per-word
/// fallback [`canonical_for`] allows: a width token beside a weight token
/// names a different family's cut, and only a pure weight suffix lets a
/// sibling family join a requested one (fontist/fontist#607).
pub fn pure_weight_name(suffix: &str) -> bool {
    let lowercased = suffix.to_lowercase();
    let words: Vec<&str> = lowercased
        .split_whitespace()
        .filter(|w| !NON_WEIGHT_TOKENS.contains(w))
        .collect();
    lookup(&words.join(" ")).is_some()
}

/// OS/2.usWeightClass read from the installed file at `path` through
/// fontisan-rs's sfnt model, or `None` when the file is unreadable or lacks
/// OS/2. `font_index` selects the face inside a font collection
/// (`.ttc`/`.otc`); without it the first face is read, as Ruby's
/// `font_index || 0` does (metanorma/metanorma-pdfa#134).
///
/// Built without the `fontisan-engine` feature (the wasm target) the host
/// reads the files and supplies the per-face weights to [`weights_for_with`].
#[cfg(feature = "fontisan-engine")]
pub fn file_weight(path: &str, font_index: Option<usize>) -> Option<i32> {
    if path.is_empty() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let font = fontisan::sfnt::Font::load(
        &bytes,
        font_index.unwrap_or(0),
        fontisan::sfnt::Options {
            mode: fontisan::sfnt::LoadingMode::Metadata,
            lazy: false,
        },
    )
    .ok()?;
    let os2 = font.os2().ok()??;
    Some(i32::from(os2.us_weight_class))
}

/// Without the font engine no file is readable: the host supplies the OS/2
/// weights through [`weights_for_with`] / the wasm surface.
#[cfg(not(feature = "fontisan-engine"))]
pub fn file_weight(_path: &str, _font_index: Option<usize>) -> Option<i32> {
    None
}

/// [`file_weight`] for a [`LocatedFont`]: a collection face reads its own
/// `collection_index`, a single-face entry reads the first face. A
/// negative or out-of-range index establishes no weight.
pub(crate) fn located_file_weight(entry: &LocatedFont) -> Option<i32> {
    match entry.collection_index {
        Some(index) => usize::try_from(index)
            .ok()
            .and_then(|index| file_weight(&entry.path, Some(index))),
        None => file_weight(&entry.path, None),
    }
}

/// Resolution order: the formula declaration (Layer 2) wins; otherwise the
/// file's own OS/2 value (Tier 1); otherwise the canonical name mapping
/// (Tier 2); otherwise `None`.
pub fn resolve(
    style_name: &str,
    declared_weight: Option<i32>,
    file_weight: Option<i32>,
) -> Option<i32> {
    declared_weight
        .or(file_weight)
        .or_else(|| canonical_for(style_name))
}

/// One weight cut of an installed family, mirroring `Font#weights_for`'s
/// entry: the entry's family name, its style label (the typographic
/// subfamily where the RIBBI scheme folded the weight into the family
/// name), its path and resolved weight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeightCut {
    pub family: String,
    pub style: String,
    pub path: String,
    pub weight: i32,
}

/// `Font#weights_for` over the installed-font candidate pool: the family's
/// own entries plus its typographic-family cuts and pure-weight sibling
/// families (`weights_entries`), deduplicated by `(path, collection_index)`,
/// variable files rejected, each cut's weight resolved by
/// [`entry_weight`].
///
/// `located` is the candidate pool in index order (fontist, user, system).
/// `declared` is the formula's declared weights (`DeclaredWeights`), the
/// Layer-2 override; pass `None` when no formula declares weights.
pub fn weights_for(
    family: &str,
    located: &[LocatedFont],
    declared: Option<&DeclaredWeights>,
) -> Vec<WeightCut> {
    weights_for_with(family, located, declared, located_file_weight)
}

/// [`weights_for`] with the per-face OS/2 weights supplied by the caller
/// instead of read from disk — the wasm32 and other host-driven surfaces
/// pass the weights their own font reader established. `file_weight` is
/// consulted once per `(path, collection_index)`.
pub fn weights_for_with<F>(
    family: &str,
    located: &[LocatedFont],
    declared: Option<&DeclaredWeights>,
    file_weight: F,
) -> Vec<WeightCut>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let entries = located::entries_for_family(located, family, None);
    let mut cache: HashMap<(String, Option<i64>), Option<i32>> = HashMap::new();
    let mut cuts = Vec::new();
    for entry in entries.iter().filter(|entry| !entry.variable_font) {
        let Some(weight) = entry_weight(entry, declared, &file_weight, &mut cache) else {
            continue;
        };
        cuts.push(WeightCut {
            family: entry.family_name.clone(),
            style: style_label(entry),
            path: entry.path.clone(),
            weight,
        });
    }
    cuts
}

fn entry_weight<F>(
    entry: &LocatedFont,
    declared: Option<&DeclaredWeights>,
    file_weight: &F,
    cache: &mut HashMap<(String, Option<i64>), Option<i32>>,
) -> Option<i32>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let file_weight = *cache
        .entry((entry.path.clone(), entry.collection_index))
        .or_insert_with(|| file_weight(entry));
    if weight_folded_into_family(entry) {
        file_weight.or_else(|| canonical_for(&style_label(entry)))
    } else {
        let declared_weight = declared
            .and_then(|declared| declared.for_style(&entry.family_name, Some(&entry.style_type)));
        resolve(&entry.style_type, declared_weight, file_weight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "fontisan-engine")]
    use crate::test_support::{sfnt_with_weight, ttc_with_weights, write_temp_font};

    #[test]
    fn resolves_canonical_names() {
        assert_eq!(canonical_for("Regular"), Some(400));
        assert_eq!(canonical_for("Bold Italic"), Some(700));
        assert_eq!(canonical_for("SemiBold"), Some(600));
        assert_eq!(canonical_for("ExtraBold"), Some(800));
        assert_eq!(canonical_for("Ultra Light"), Some(200));
        assert_eq!(canonical_for("Heavy"), Some(900));
    }

    #[test]
    fn skips_italic_and_oblique_tokens() {
        assert_eq!(canonical_for("SemiBold Italic"), Some(600));
        assert_eq!(canonical_for("Oblique"), None);
    }

    #[test]
    fn vendor_names_have_no_canonical_number() {
        assert_eq!(canonical_for("Book"), None);
        assert_eq!(canonical_for("Text"), None);
        assert_eq!(canonical_for("Retina"), None);
    }

    #[test]
    fn pure_weight_names_have_no_width_token() {
        assert!(pure_weight_name("Light"));
        assert!(pure_weight_name("SemiBold"));
        assert!(pure_weight_name("Extra Light"));
        assert!(pure_weight_name("SemiBold Italic"));
        assert!(!pure_weight_name("Condensed Light"));
        assert!(!pure_weight_name("SemiCondensed ExtraLight"));
        assert!(!pure_weight_name("Display"));
        assert!(!pure_weight_name(""));
    }

    #[test]
    fn resolve_prefers_declared_then_file_then_name() {
        assert_eq!(resolve("Bold", Some(400), Some(800)), Some(400));
        assert_eq!(resolve("Bold", None, Some(800)), Some(800));
        assert_eq!(resolve("SemiBold", None, None), Some(600));
        assert_eq!(resolve("Book", None, None), None);
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn reads_os2_weight_from_a_real_font_and_collection_faces() {
        let regular = write_temp_font("regular", &sfnt_with_weight(400));
        let heavy = write_temp_font("heavy", &sfnt_with_weight(800));
        let collection = write_temp_font("collection", &ttc_with_weights(&[400, 700]));

        let regular_path = regular.path().to_string_lossy().into_owned();
        let heavy_path = heavy.path().to_string_lossy().into_owned();
        let collection_path = collection.path().to_string_lossy().into_owned();

        assert_eq!(file_weight(&regular_path, None), Some(400));
        assert_eq!(file_weight(&heavy_path, None), Some(800));
        assert_eq!(file_weight(&collection_path, None), Some(400));
        assert_eq!(file_weight(&collection_path, Some(1)), Some(700));
        assert_eq!(file_weight("/nonexistent.ttf", None), None);
        assert_eq!(file_weight("", None), None);
        assert_eq!(file_weight(&collection_path, Some(2)), None);
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn weights_for_reports_declared_overrides_and_skips_variable_files() {
        let regular = write_temp_font("regular", &sfnt_with_weight(400));
        let regular_path = regular.path().to_string_lossy().into_owned();
        let located = vec![
            LocatedFont {
                path: regular_path.clone(),
                full_name: "Work Sans Regular".into(),
                family_name: "Work Sans".into(),
                style_type: "Regular".into(),
                ..LocatedFont::default()
            },
            LocatedFont {
                path: "/nonexistent/WorkSans-VF.ttf".into(),
                full_name: "Work Sans Regular".into(),
                family_name: "Work Sans".into(),
                style_type: "Regular".into(),
                variable_font: true,
                ..LocatedFont::default()
            },
        ];
        let declared =
            DeclaredWeights::new(vec![("Work Sans".to_string(), "Regular".to_string(), 450)]);

        let cuts = weights_for("Work Sans", &located, Some(&declared));
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].weight, 450);
        assert_eq!(cuts[0].style, "Regular");
        assert_eq!(cuts[0].path, regular_path);

        let cuts = weights_for("Work Sans", &located, None);
        assert_eq!(cuts[0].weight, 400);
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn weights_for_reads_collection_faces_and_folded_labels() {
        let collection = write_temp_font("collection", &ttc_with_weights(&[400, 700]));
        let path = collection.path().to_string_lossy().into_owned();
        let located = vec![
            LocatedFont {
                path: path.clone(),
                full_name: "Noto Sans Oriya Regular".into(),
                family_name: "Noto Sans Oriya".into(),
                style_type: "Regular".into(),
                collection_index: Some(0),
                ..LocatedFont::default()
            },
            LocatedFont {
                path: path.clone(),
                full_name: "Noto Sans Oriya Bold".into(),
                family_name: "Noto Sans Oriya".into(),
                style_type: "Bold".into(),
                collection_index: Some(1),
                ..LocatedFont::default()
            },
            LocatedFont {
                path: "/nonexistent/WorkSans-SemiBold.ttf".into(),
                full_name: "Work Sans SemiBold".into(),
                family_name: "Work Sans SemiBold".into(),
                style_type: "Regular".into(),
                preferred_family_name: Some("Work Sans".into()),
                preferred_subfamily_name: Some("SemiBold".into()),
                ..LocatedFont::default()
            },
        ];

        let oriya = weights_for("Noto Sans Oriya", &located, None);
        assert_eq!(
            oriya
                .iter()
                .map(|c| (c.style.as_str(), c.weight))
                .collect::<Vec<_>>(),
            vec![("Regular", 400), ("Bold", 700)]
        );

        let work = weights_for("Work Sans", &located, None);
        assert_eq!(work.len(), 1);
        assert_eq!(work[0].family, "Work Sans SemiBold");
        assert_eq!(work[0].style, "SemiBold");
        assert_eq!(work[0].weight, 600);
    }

    #[test]
    fn weights_for_joins_typographic_and_sibling_cuts() {
        let located = vec![
            LocatedFont {
                path: "/nonexistent/SourceSans3-Regular.ttf".into(),
                full_name: "Source Sans 3 Regular".into(),
                family_name: "Source Sans 3".into(),
                style_type: "Regular".into(),
                ..LocatedFont::default()
            },
            LocatedFont {
                path: "/nonexistent/SourceSans3-SemiBold.ttf".into(),
                full_name: "Source Sans 3 SemiBold".into(),
                family_name: "Source Sans 3 SemiBold".into(),
                style_type: "Regular".into(),
                preferred_family_name: Some("Source Sans 3".into()),
                preferred_subfamily_name: Some("SemiBold".into()),
                ..LocatedFont::default()
            },
            LocatedFont {
                path: "/nonexistent/NotoSans-CondensedLight.ttf".into(),
                full_name: "Noto Sans Condensed Light".into(),
                family_name: "Noto Sans Condensed Light".into(),
                style_type: "Regular".into(),
                preferred_family_name: Some("Noto Sans".into()),
                preferred_subfamily_name: Some("Condensed Light".into()),
                ..LocatedFont::default()
            },
        ];

        let source = weights_for("Source Sans 3", &located, None);
        assert_eq!(
            source
                .iter()
                .map(|c| (c.style.as_str(), c.weight))
                .collect::<Vec<_>>(),
            vec![("Regular", 400), ("SemiBold", 600)]
        );

        let condensed = weights_for("Noto Sans Condensed", &located, None);
        assert_eq!(condensed.len(), 1);
        assert_eq!(condensed[0].style, "Condensed Light");
        assert_eq!(condensed[0].weight, 300);
    }
}
