//! Manifest locate selection, mirroring `Fontist::ManifestFont`'s
//! `style_paths` / `group_paths` / `select_located` over located fonts:
//!
//! - **Per-label static preference** (fontist/fontist#601): with no
//!   explicit variable request a label's static cut is preferred; a
//!   variable file stands in only when the label has no static
//!   (`select_static_default_cuts`).
//! - **`variable:` preference**: `variable: true` selects the variable file
//!   of each cut (`prefer_variable` / `variable_axes` request one too);
//!   `all_variants: true` keeps every file.
//! - **Per-`[style label, weight]` cut grouping**: each cut is keyed by
//!   its style label — the typographic subfamily where the RIBBI scheme
//!   folded the weight into the family name — and the weight its file
//!   carries (OS/2 via fontisan-rs, then the canonical name mapping), so
//!   every face of a font collection reports its own weight
//!   (metanorma/metanorma-pdfa#134).

use crate::format_spec::FormatSpec;
use crate::located::{self, style_label, LocatedFont};
use crate::weights::{self, canonical_for};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One located cut group, mirroring `ManifestResponseFontStyle`: the style
/// label (`type`), the first entry's full name, the cut's weight, and every
/// path in the group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    #[serde(rename = "type")]
    pub style_type: String,
    pub full_name: String,
    pub weight: Option<i32>,
    pub paths: Vec<String>,
}

#[derive(Default)]
struct WeightCache {
    weights: HashMap<(String, Option<i64>), Option<i32>>,
}

impl WeightCache {
    fn cut_weight(&mut self, entry: &LocatedFont) -> Option<i32> {
        let file_weight = *self
            .weights
            .entry((entry.path.clone(), entry.collection_index))
            .or_insert_with(|| weights::located_file_weight(entry));
        file_weight.or_else(|| canonical_for(&style_label(entry)))
    }
}

/// The weight a located cut carries, mirroring `ManifestFont#cut_weight`:
/// the file's OS/2 weight via fontisan-rs, otherwise the canonical CSS name
/// mapping of the cut's style label.
pub fn cut_weight(entry: &LocatedFont) -> Option<i32> {
    let mut cache = WeightCache::default();
    cache.cut_weight(entry)
}

/// Ruby's `ManifestFont#select_static_default_cuts`: drop a variable file
/// whose style label also has a static file in `located`. A variable
/// file's own weight is one point on its axis range, not the weight of the
/// cut it sits beside, so the static/variable decision is made per label
/// before cuts are grouped (fontist/fontist#601).
pub fn select_static_default_cuts(located: &[LocatedFont]) -> Vec<LocatedFont> {
    let static_labels: Vec<String> = located
        .iter()
        .filter(|entry| !entry.variable_font)
        .map(style_label)
        .collect();
    located
        .iter()
        .filter(|entry| {
            !(entry.variable_font && static_labels.contains(&style_label(entry)))
        })
        .cloned()
        .collect()
}

/// Group entries by `[style label, cut weight]` in first-seen order.
fn per_cut(located: &[LocatedFont], cache: &mut WeightCache) -> Vec<Vec<LocatedFont>> {
    let mut order: Vec<(String, Option<i32>)> = Vec::new();
    let mut groups: HashMap<(String, Option<i32>), Vec<LocatedFont>> = HashMap::new();
    for entry in located {
        let key = (style_label(entry), cache.cut_weight(entry));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(entry.clone());
    }
    order
        .into_iter()
        .map(|key| groups.remove(&key).unwrap_or_default())
        .collect()
}

/// Ruby's `ManifestFont#select_located`: one entry per cut. `all_variants`
/// keeps every file; a variable request picks the variable file of each
/// cut (falling back to the cut's first entry); otherwise the static
/// default applies and each cut's first entry is chosen.
pub fn select_located(spec: &FormatSpec, located: &[LocatedFont]) -> Vec<LocatedFont> {
    let mut cache = WeightCache::default();
    select_located_with(spec, located, &mut cache)
}

fn select_located_with(
    spec: &FormatSpec,
    located: &[LocatedFont],
    cache: &mut WeightCache,
) -> Vec<LocatedFont> {
    if spec.all_variants {
        return located.to_vec();
    }
    if spec.variable_requested() {
        return per_cut(located, cache)
            .into_iter()
            .filter_map(|entries| {
                entries
                    .iter()
                    .find(|entry| entry.variable_font)
                    .or_else(|| entries.first())
                    .cloned()
            })
            .collect();
    }
    let statics = select_static_default_cuts(located);
    per_cut(&statics, cache)
        .into_iter()
        .filter_map(|entries| entries.into_iter().next())
        .collect()
}

fn group_selected(selected: &[LocatedFont], cache: &mut WeightCache) -> Vec<Cut> {
    let mut order: Vec<(String, Option<i32>)> = Vec::new();
    let mut groups: HashMap<(String, Option<i32>), Vec<LocatedFont>> = HashMap::new();
    for entry in selected {
        let key = (style_label(entry), cache.cut_weight(entry));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(entry.clone());
    }
    order
        .into_iter()
        .map(|(label, weight)| {
            let entries = groups
                .remove(&(label.clone(), weight))
                .unwrap_or_default();
            let full_name = entries
                .first()
                .map(|entry| entry.full_name.clone())
                .unwrap_or_default();
            Cut {
                style_type: label,
                full_name,
                weight,
                paths: entries.into_iter().map(|entry| entry.path).collect(),
            }
        })
        .collect()
}

/// Ruby's `ManifestFont#group_paths` over a selected entry list: one
/// [`Cut`] per `[style label, weight]`, in first-seen order.
pub fn group_paths(selected: &[LocatedFont]) -> Vec<Cut> {
    let mut cache = WeightCache::default();
    group_selected(selected, &mut cache)
}

/// Ruby's `ManifestFont#style_paths` + `group_paths` for one manifest
/// entry: locate `family` (optionally narrowed to `styles`; an empty list
/// means every style, like Ruby's `[nil]`), apply the static/variable
/// selection contract of `spec`, and group the selected entries by
/// `[style label, weight]`.
///
/// `located` is the candidate pool in index order (fontist, user, system);
/// the three lookups (family bucket, typographic family cuts, sibling
/// family cuts) are combined and deduplicated by `(path, collection_index)`.
pub fn locate(
    family: &str,
    styles: &[String],
    located: &[LocatedFont],
    spec: &FormatSpec,
) -> Vec<Cut> {
    let mut cache = WeightCache::default();
    let requested: Vec<Option<&str>> = if styles.is_empty() {
        vec![None]
    } else {
        styles.iter().map(|style| Some(style.as_str())).collect()
    };
    let mut selected: Vec<LocatedFont> = Vec::new();
    for style in requested {
        let found = located::entries_for_family(located, family, style);
        if found.is_empty() {
            continue;
        }
        selected.extend(select_located_with(spec, &found, &mut cache));
    }
    group_selected(&selected, &mut cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ttc_with_weights, write_temp_font};

    fn entry(path: &str, style_type: &str, family: &str) -> LocatedFont {
        LocatedFont {
            path: path.to_string(),
            full_name: format!("{family} {style_type}"),
            family_name: family.to_string(),
            style_type: style_type.to_string(),
            ..LocatedFont::default()
        }
    }

    #[test]
    fn static_default_prefers_the_static_cut_per_label() {
        let located = vec![
            entry("/missing/fontist/Inter-Regular.ttf", "Regular", "Inter"),
            LocatedFont {
                path: "/missing/user/Inter-VF.ttf".into(),
                full_name: "Inter Regular".into(),
                family_name: "Inter".into(),
                style_type: "Regular".into(),
                variable_font: true,
                ..LocatedFont::default()
            },
            entry("/missing/user/Inter-Regular.otf", "Regular", "Inter"),
        ];

        let cuts = locate("Inter", &[], &located, &FormatSpec::default());
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].style_type, "Regular");
        assert_eq!(cuts[0].weight, Some(400));
        assert_eq!(
            cuts[0].paths,
            vec!["/missing/fontist/Inter-Regular.ttf".to_string()]
        );
    }

    #[test]
    fn a_variable_file_serves_only_a_label_without_a_static() {
        let located = vec![
            entry("/missing/fontist/Inter-Regular.ttf", "Regular", "Inter"),
            LocatedFont {
                path: "/missing/user/Inter-Italic-VF.ttf".into(),
                full_name: "Inter Italic".into(),
                family_name: "Inter".into(),
                style_type: "Italic".into(),
                variable_font: true,
                ..LocatedFont::default()
            },
        ];

        let cuts = locate("Inter", &[], &located, &FormatSpec::default());
        let labels: Vec<&str> = cuts.iter().map(|c| c.style_type.as_str()).collect();
        assert_eq!(labels, vec!["Regular", "Italic"]);
        assert_eq!(cuts[1].paths, vec!["/missing/user/Inter-Italic-VF.ttf"]);
    }

    #[test]
    fn a_variable_request_selects_the_variable_file_of_each_cut() {
        let located = vec![
            entry("/missing/fontist/Inter-Regular.ttf", "Regular", "Inter"),
            LocatedFont {
                path: "/missing/user/Inter-VF.ttf".into(),
                full_name: "Inter Regular".into(),
                family_name: "Inter".into(),
                style_type: "Regular".into(),
                variable_font: true,
                ..LocatedFont::default()
            },
        ];
        let spec = FormatSpec {
            variable: Some(true),
            ..FormatSpec::default()
        };
        let cuts = locate("Inter", &[], &located, &spec);
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].paths, vec!["/missing/user/Inter-VF.ttf"]);
    }

    #[test]
    fn all_variants_keeps_every_file() {
        let located = vec![
            entry("/missing/fontist/Inter-Regular.ttf", "Regular", "Inter"),
            LocatedFont {
                path: "/missing/user/Inter-VF.ttf".into(),
                full_name: "Inter Regular".into(),
                family_name: "Inter".into(),
                style_type: "Regular".into(),
                variable_font: true,
                ..LocatedFont::default()
            },
        ];
        let spec = FormatSpec {
            all_variants: true,
            ..FormatSpec::default()
        };
        let cuts = locate("Inter", &[], &located, &spec);
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].paths.len(), 2);
    }

    #[test]
    fn a_folded_named_instance_reports_its_own_label_and_weight() {
        let heavy_font = write_temp_font("lato-heavy", &crate::test_support::sfnt_with_weight(800));
        let heavy = LocatedFont {
            path: heavy_font.path().to_string_lossy().into_owned(),
            full_name: "Inter Heavy".into(),
            family_name: "Inter Heavy".into(),
            style_type: "Regular".into(),
            preferred_family_name: Some("Inter".into()),
            preferred_subfamily_name: Some("Heavy".into()),
            ..LocatedFont::default()
        };
        let located = vec![entry("/missing/inter/Inter-Regular.ttf", "Regular", "Inter"), heavy];

        let cuts = locate("Inter", &[], &located, &FormatSpec::default());
        let heavy_cut = cuts.iter().find(|cut| cut.style_type == "Heavy").unwrap();
        assert_eq!(heavy_cut.weight, Some(800));
    }

    #[test]
    fn a_variable_file_with_another_os2_weight_does_not_shadow_the_static() {
        // A user-installed variable font whose OS/2 says 100 must not
        // answer for the static Regular 400 (fontist/fontist#601).
        let static_font = write_temp_font("static", &crate::test_support::sfnt_with_weight(400));
        let variable_font = write_temp_font("variable", &crate::test_support::sfnt_with_weight(100));

        let located = vec![
            LocatedFont {
                path: static_font.path().to_string_lossy().into_owned(),
                full_name: "Inter Regular".into(),
                family_name: "Inter".into(),
                style_type: "Regular".into(),
                ..LocatedFont::default()
            },
            LocatedFont {
                path: variable_font.path().to_string_lossy().into_owned(),
                full_name: "Inter Regular".into(),
                family_name: "Inter".into(),
                style_type: "Regular".into(),
                variable_font: true,
                ..LocatedFont::default()
            },
        ];

        let cuts = locate("Inter", &[], &located, &FormatSpec::default());
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].weight, Some(400));
        assert_eq!(
            cuts[0].paths,
            vec![static_font.path().to_string_lossy().into_owned()]
        );
    }

    #[test]
    fn collection_faces_report_their_own_weight() {
        let ttc = write_temp_font("collection", &ttc_with_weights(&[400, 700]));
        let path = ttc.path().to_string_lossy().into_owned();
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
        ];

        let cuts = locate("Noto Sans Oriya", &[], &located, &FormatSpec::default());
        assert_eq!(cuts.len(), 2);
        assert_eq!(cuts[0].style_type, "Regular");
        assert_eq!(cuts[0].weight, Some(400));
        assert_eq!(cuts[1].style_type, "Bold");
        assert_eq!(cuts[1].weight, Some(700));

        let bold = locate("Noto Sans Oriya", &["Bold".into()], &located, &FormatSpec::default());
        assert_eq!(bold.len(), 1);
        assert_eq!(bold[0].style_type, "Bold");
        assert_eq!(bold[0].weight, Some(700));
    }
}
