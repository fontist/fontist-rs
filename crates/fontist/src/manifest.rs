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

/// One `[style label, cut weight]` group before the cut is named: the style
/// label, the cut weight, and the indices of the entries that belong to it
/// (first-seen group order, entry order inside the group).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub label: String,
    pub weight: Option<i32>,
    pub indices: Vec<usize>,
}

struct WeightCache<F>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    weights: HashMap<(String, Option<i64>), Option<i32>>,
    lookup: F,
}

impl<F> WeightCache<F>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    fn new(lookup: F) -> Self {
        Self {
            weights: HashMap::new(),
            lookup,
        }
    }

    fn cut_weight(&mut self, entry: &LocatedFont) -> Option<i32> {
        let lookup = &self.lookup;
        let file_weight = *self
            .weights
            .entry((entry.path.clone(), entry.collection_index))
            .or_insert_with(|| lookup(entry));
        file_weight.or_else(|| canonical_for(&style_label(entry)))
    }
}

/// The weight a located cut carries for a host-supplied file weight,
/// mirroring `ManifestFont#cut_weight`: the file's OS/2 weight, otherwise
/// the canonical CSS name mapping of the cut's style label.
pub fn cut_weight_with(entry: &LocatedFont, file_weight: Option<i32>) -> Option<i32> {
    file_weight.or_else(|| canonical_for(&style_label(entry)))
}

/// The weight a located cut carries, mirroring `ManifestFont#cut_weight`:
/// the file's OS/2 weight via fontisan-rs, otherwise the canonical CSS name
/// mapping of the cut's style label.
pub fn cut_weight(entry: &LocatedFont) -> Option<i32> {
    cut_weight_with(entry, weights::located_file_weight(entry))
}

/// The indices of `located` that survive Ruby's
/// `ManifestFont#select_static_default_cuts`: a variable file whose style
/// label also has a static file in `located` is dropped. A variable file's
/// own weight is one point on its axis range, not the weight of the cut it
/// sits beside, so the static/variable decision is made per label before
/// cuts are grouped (fontist/fontist#601).
pub fn select_static_default_cut_indices(located: &[LocatedFont]) -> Vec<usize> {
    let static_labels: Vec<String> = located
        .iter()
        .filter(|entry| !entry.variable_font)
        .map(style_label)
        .collect();
    located
        .iter()
        .enumerate()
        .filter(|(_, entry)| !(entry.variable_font && static_labels.contains(&style_label(entry))))
        .map(|(index, _)| index)
        .collect()
}

/// Ruby's `ManifestFont#select_static_default_cuts` over located entries.
pub fn select_static_default_cuts(located: &[LocatedFont]) -> Vec<LocatedFont> {
    select_static_default_cut_indices(located)
        .into_iter()
        .map(|index| located[index].clone())
        .collect()
}

/// Group entries by `[style label, cut weight]` in first-seen order, where
/// `weights` gives each entry's cut weight by its index in `located`.
pub fn group_indices(located: &[LocatedFont], weights: &[Option<i32>]) -> Vec<Group> {
    let mut order: Vec<(String, Option<i32>)> = Vec::new();
    let mut groups: HashMap<(String, Option<i32>), Vec<usize>> = HashMap::new();
    for (index, entry) in located.iter().enumerate() {
        let key = (style_label(entry), weights.get(index).copied().flatten());
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(index);
    }
    order
        .into_iter()
        .map(|(label, weight)| {
            let indices = groups.remove(&(label.clone(), weight)).unwrap_or_default();
            Group {
                label,
                weight,
                indices,
            }
        })
        .collect()
}

/// Ruby's `ManifestFont#select_located` over entry indices: one entry per
/// cut. `all_variants` keeps every entry; a variable request picks the
/// variable entry of each cut (falling back to the cut's first entry);
/// otherwise the static default applies and each cut's first entry is
/// chosen. `weight_of` gives each entry's cut weight.
fn select_indices<F>(spec: &FormatSpec, located: &[LocatedFont], weight_of: &mut F) -> Vec<usize>
where
    F: FnMut(usize, &LocatedFont) -> Option<i32>,
{
    if spec.all_variants {
        return (0..located.len()).collect();
    }
    if spec.variable_requested() {
        let mut order: Vec<(String, Option<i32>)> = Vec::new();
        let mut groups: HashMap<(String, Option<i32>), Vec<usize>> = HashMap::new();
        for (index, entry) in located.iter().enumerate() {
            let key = (style_label(entry), weight_of(index, entry));
            if !groups.contains_key(&key) {
                order.push(key.clone());
            }
            groups.entry(key).or_default().push(index);
        }
        return order
            .into_iter()
            .filter_map(|key| {
                let entries = groups.remove(&key).unwrap_or_default();
                entries
                    .iter()
                    .copied()
                    .find(|index| located[*index].variable_font)
                    .or_else(|| entries.first().copied())
            })
            .collect();
    }
    let mut order: Vec<(String, Option<i32>)> = Vec::new();
    let mut first: HashMap<(String, Option<i32>), usize> = HashMap::new();
    for index in select_static_default_cut_indices(located) {
        let entry = &located[index];
        let key = (style_label(entry), weight_of(index, entry));
        if let std::collections::hash_map::Entry::Vacant(slot) = first.entry(key.clone()) {
            order.push(key);
            slot.insert(index);
        }
    }
    order
        .into_iter()
        .filter_map(|key| first.get(&key).copied())
        .collect()
}

/// [`select_indices`] with the cut weights supplied by the caller, aligned
/// with `located` (a missing weight is `None`).
pub fn select_located_indices(
    spec: &FormatSpec,
    located: &[LocatedFont],
    weights: &[Option<i32>],
) -> Vec<usize> {
    select_indices(spec, located, &mut |index, _| {
        weights.get(index).copied().flatten()
    })
}

fn select_located_cached<F>(
    spec: &FormatSpec,
    located: &[LocatedFont],
    cache: &mut WeightCache<F>,
) -> Vec<LocatedFont>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let indices = select_indices(spec, located, &mut |_, entry| cache.cut_weight(entry));
    indices
        .into_iter()
        .map(|index| located[index].clone())
        .collect()
}

/// Ruby's `ManifestFont#select_located`: one entry per cut. `all_variants`
/// keeps every file; a variable request picks the variable file of each
/// cut (falling back to the cut's first entry); otherwise the static
/// default applies and each cut's first entry is chosen.
pub fn select_located(spec: &FormatSpec, located: &[LocatedFont]) -> Vec<LocatedFont> {
    let mut cache = WeightCache::new(weights::located_file_weight);
    select_located_cached(spec, located, &mut cache)
}

/// [`select_located`] with the per-face OS/2 weights supplied by the caller.
pub fn select_located_with<F>(
    spec: &FormatSpec,
    located: &[LocatedFont],
    lookup: F,
) -> Vec<LocatedFont>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let mut cache = WeightCache::new(lookup);
    select_located_cached(spec, located, &mut cache)
}

fn group_selected_cached<F>(selected: &[LocatedFont], cache: &mut WeightCache<F>) -> Vec<Cut>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let weights: Vec<Option<i32>> = selected
        .iter()
        .map(|entry| cache.cut_weight(entry))
        .collect();
    group_indices(selected, &weights)
        .into_iter()
        .map(|group| {
            let full_name = group
                .indices
                .first()
                .map(|index| selected[*index].full_name.clone())
                .unwrap_or_default();
            Cut {
                style_type: group.label,
                full_name,
                weight: group.weight,
                paths: group
                    .indices
                    .iter()
                    .map(|index| selected[*index].path.clone())
                    .collect(),
            }
        })
        .collect()
}

/// Ruby's `ManifestFont#group_paths` over a selected entry list: one
/// [`Cut`] per `[style label, weight]`, in first-seen order.
pub fn group_paths(selected: &[LocatedFont]) -> Vec<Cut> {
    group_paths_with(selected, weights::located_file_weight)
}

/// [`group_paths`] with the per-face OS/2 weights supplied by the caller.
pub fn group_paths_with<F>(selected: &[LocatedFont], lookup: F) -> Vec<Cut>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let mut cache = WeightCache::new(lookup);
    group_selected_cached(selected, &mut cache)
}

fn requested_styles(styles: &[String]) -> Vec<Option<&str>> {
    if styles.is_empty() {
        vec![None]
    } else {
        styles.iter().map(|style| Some(style.as_str())).collect()
    }
}

fn select_styles_cached<F>(
    family: &str,
    styles: &[String],
    located: &[LocatedFont],
    spec: &FormatSpec,
    cache: &mut WeightCache<F>,
) -> Vec<LocatedFont>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let mut selected: Vec<LocatedFont> = Vec::new();
    for style in requested_styles(styles) {
        let found = located::entries_for_family(located, family, style);
        if found.is_empty() {
            continue;
        }
        let indices = select_indices(spec, &found, &mut |_, entry| cache.cut_weight(entry));
        selected.extend(indices.into_iter().map(|index| found[index].clone()));
    }
    selected
}

/// Ruby's `ManifestFont#style_paths` selection: locate `family` (optionally
/// narrowed to `styles`; an empty list means every style, like Ruby's
/// `[nil]`) and select per `spec`, returning the selected entries.
///
/// `located` is the candidate pool in index order (fontist, user, system);
/// the three lookups (family bucket, typographic family cuts, sibling
/// family cuts) are combined and deduplicated by `(path, collection_index)`.
pub fn select_styles(
    family: &str,
    styles: &[String],
    located: &[LocatedFont],
    spec: &FormatSpec,
) -> Vec<LocatedFont> {
    select_styles_with(family, styles, located, spec, weights::located_file_weight)
}

/// [`select_styles`] with the per-face OS/2 weights supplied by the caller.
pub fn select_styles_with<F>(
    family: &str,
    styles: &[String],
    located: &[LocatedFont],
    spec: &FormatSpec,
    lookup: F,
) -> Vec<LocatedFont>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let mut cache = WeightCache::new(lookup);
    select_styles_cached(family, styles, located, spec, &mut cache)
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
    locate_with(family, styles, located, spec, weights::located_file_weight)
}

/// [`locate`] with the per-face OS/2 weights supplied by the caller.
pub fn locate_with<F>(
    family: &str,
    styles: &[String],
    located: &[LocatedFont],
    spec: &FormatSpec,
    lookup: F,
) -> Vec<Cut>
where
    F: Fn(&LocatedFont) -> Option<i32>,
{
    let mut cache = WeightCache::new(lookup);
    let selected = select_styles_cached(family, styles, located, spec, &mut cache);
    group_selected_cached(&selected, &mut cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "fontisan-engine")]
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

    #[cfg(feature = "fontisan-engine")]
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
        let located = vec![
            entry("/missing/inter/Inter-Regular.ttf", "Regular", "Inter"),
            heavy,
        ];

        let cuts = locate("Inter", &[], &located, &FormatSpec::default());
        let heavy_cut = cuts.iter().find(|cut| cut.style_type == "Heavy").unwrap();
        assert_eq!(heavy_cut.weight, Some(800));
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn a_variable_file_with_another_os2_weight_does_not_shadow_the_static() {
        // A user-installed variable font whose OS/2 says 100 must not
        // answer for the static Regular 400 (fontist/fontist#601).
        let static_font = write_temp_font("static", &crate::test_support::sfnt_with_weight(400));
        let variable_font =
            write_temp_font("variable", &crate::test_support::sfnt_with_weight(100));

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

    #[cfg(feature = "fontisan-engine")]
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

        let bold = locate(
            "Noto Sans Oriya",
            &["Bold".into()],
            &located,
            &FormatSpec::default(),
        );
        assert_eq!(bold.len(), 1);
        assert_eq!(bold[0].style_type, "Bold");
        assert_eq!(bold[0].weight, Some(700));
    }
}
