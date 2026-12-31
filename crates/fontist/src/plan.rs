//! Install planning for a weights request, mirroring
//! `Fontist::FontInstaller`'s `satisfy_requested_weights` /
//! `install_named_instance_weights` / `instance_missing_weights`
//! (fontist/fontist#591, #607).
//!
//! A weights request names cuts the formula may not ship as statics. For
//! each requested weight the formula does not already hold in its install
//! directory:
//!
//! 1. **Named-instance styles** — a sibling family whose name extends the
//!    requested family by a base prefix ("Source Sans 3 SemiBold") and
//!    declares the requested weight is installed from its own static file;
//!    no instance is made (fontist/fontist#591).
//! 2. **Sibling weight families** — a family that extends the requested one
//!    by a pure weight suffix and declares no weight of its own (the
//!    width-combined families' weight instances, "Noto Sans Condensed
//!    Light") satisfies the weight its suffix names
//!    (fontist/fontist#607).
//! 3. **Variable instancing requests** — a weight no static carries is
//!    instanced from each variable style of the formula at the weight
//!    (`{"wght": weight}`). The instancer itself stays in fontisan-rs;
//!    this planner only emits the requests.

use crate::formulas::{Formula, Style};
use crate::weights::{canonical_for, pure_weight_name};
use serde::{Deserialize, Serialize};

/// A formula style selected for installation under a weights request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStyle {
    pub family_name: String,
    #[serde(rename = "type")]
    pub style_type: String,
    pub font: Option<String>,
    pub source_font: Option<String>,
    /// The weight the style satisfies: its declared `weight:` for a named
    /// instance, the canonical number its suffix names for a sibling.
    pub weight: Option<i32>,
}

/// One variable-instancing request: `style` instanced at `weight` on the
/// `wght` axis (Ruby's `FontOperations::Instance.call(source, cut,
/// coordinates: { "wght" => weight })`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstancingRequest {
    pub family_name: String,
    #[serde(rename = "type")]
    pub style_type: String,
    pub font: Option<String>,
    pub source_font: Option<String>,
    pub weight: i32,
}

/// The plan for one weights request: the static styles to install, the
/// variable instancing requests for the weights no static satisfies, and
/// the requested weights the formula cannot reach at all (no static and no
/// variable style to instance).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallPlan {
    pub styles: Vec<PlanStyle>,
    pub instances: Vec<InstancingRequest>,
    pub unreachable: Vec<i32>,
}

fn base_family(formula: &Formula, family: &str) -> String {
    if family.is_empty() {
        formula.name.as_deref().unwrap_or("").to_lowercase()
    } else {
        family.to_lowercase()
    }
}

/// The part of `family_name` after the requested family's prefix, lowercased
/// — Ruby's `instance_suffix`: `"Noto Sans Condensed Light"` over
/// `"Noto Sans Condensed"` gives `"light"`. A family outside the prefix
/// keeps its whole lowercased name, as `String#delete_prefix` does.
pub fn instance_suffix(family_name: &str, base: &str) -> String {
    let base = base.to_lowercase();
    let prefix = if base.ends_with(' ') {
        base
    } else {
        format!("{base} ")
    };
    let lowered = family_name.to_lowercase();
    lowered
        .strip_prefix(&prefix)
        .unwrap_or(&lowered)
        .to_string()
}

fn plan_style(style: &Style, weight: Option<i32>) -> PlanStyle {
    PlanStyle {
        family_name: style.family_name.clone(),
        style_type: style.style_type.clone(),
        font: style.font.clone(),
        source_font: style.source_font.clone(),
        weight,
    }
}

/// Styles that are named-instance cuts of the requested family for one of
/// `weights`: a static style whose family name is the base family or
/// extends it by a space-bounded prefix and whose declared `weight:` is
/// requested (`FontInstaller#named_instance_styles`).
pub fn named_instance_styles(formula: &Formula, family: &str, weights: &[i32]) -> Vec<PlanStyle> {
    let base = base_family(formula, family);
    let prefix = format!("{base} ");
    formula
        .all_styles()
        .into_iter()
        .filter_map(|style| {
            let weight = style.weight?;
            if !weights.contains(&weight) || style.variable_font() {
                return None;
            }
            let lowered = style.family_name.to_lowercase();
            let matches = lowered == base || lowered.starts_with(&prefix);
            matches.then(|| plan_style(&style, Some(weight)))
        })
        .collect()
}

/// Sibling families that satisfy one of `weights` without declaring a
/// weight: a static style whose family name extends the requested family by
/// a pure weight suffix and names a requested weight canonically
/// (`FontInstaller#sibling_instance_styles`, fontist/fontist#607).
pub fn sibling_instance_styles(formula: &Formula, family: &str, weights: &[i32]) -> Vec<PlanStyle> {
    let base = base_family(formula, family);
    formula
        .all_styles()
        .into_iter()
        .filter_map(|style| {
            if style.weight.is_some() || style.variable_font() {
                return None;
            }
            let suffix = instance_suffix(&style.family_name, &base);
            if !pure_weight_name(&suffix) {
                return None;
            }
            let weight = canonical_for(&suffix)?;
            weights
                .contains(&weight)
                .then(|| plan_style(&style, Some(weight)))
        })
        .collect()
}

/// Plan the install for a weights request
/// (`FontInstaller#satisfy_requested_weights`):
///
/// `requested_weights` minus `present_weights` (the OS/2 weights the
/// formula's directory already holds) is the missing set. Named-instance
/// styles and sibling weight families satisfy their weights from the
/// formula's own static files; what remains is instanced from every
/// variable style of the formula (ordered weight-major, then formula
/// order), or reported as `unreachable` when the formula has no variable
/// style. `family` is the font name the request targets (Ruby's
/// `@font_name || @formula.name`; an empty string falls back to the
/// formula's `name`).
pub fn plan_install(
    formula: &Formula,
    family: &str,
    requested_weights: &[i32],
    present_weights: &[i32],
) -> InstallPlan {
    if requested_weights.is_empty() {
        return InstallPlan::default();
    }

    let missing: Vec<i32> = requested_weights
        .iter()
        .copied()
        .filter(|weight| !present_weights.contains(weight))
        .collect();

    let named = named_instance_styles(formula, family, &missing);
    let siblings = sibling_instance_styles(formula, family, &missing);
    let satisfied: Vec<i32> = named
        .iter()
        .filter_map(|style| style.weight)
        .chain(siblings.iter().filter_map(|style| style.weight))
        .collect();
    let remaining: Vec<i32> = missing
        .iter()
        .copied()
        .filter(|weight| !satisfied.contains(weight))
        .collect();

    let variable_styles: Vec<PlanStyle> = formula
        .all_styles()
        .into_iter()
        .filter(Style::variable_font)
        .map(|style| plan_style(&style, None))
        .collect();

    let mut instances = Vec::new();
    let mut unreachable = Vec::new();
    if variable_styles.is_empty() {
        unreachable = remaining.clone();
    } else {
        for weight in &remaining {
            for style in &variable_styles {
                instances.push(InstancingRequest {
                    family_name: style.family_name.clone(),
                    style_type: style.style_type.clone(),
                    font: style.font.clone(),
                    source_font: style.source_font.clone(),
                    weight: *weight,
                });
            }
        }
    }

    InstallPlan {
        styles: named.into_iter().chain(siblings).collect(),
        instances,
        unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMED_FORMULA: &str = r#"---
name: source_sans_3
schema_version: 5
fonts:
- name: Source Sans 3
  styles:
  - family_name: Source Sans 3
    type: Regular
    font: SourceSans3-Regular.ttf
    source_font: regular.ttf
    weight: 400
    variable_font: false
- name: Source Sans 3 SemiBold
  styles:
  - family_name: Source Sans 3 SemiBold
    type: Regular
    font: SourceSans3-SemiBold.ttf
    source_font: semibold.ttf
    weight: 600
    variable_font: false
"#;

    const WIDTH_FORMULA: &str = r#"---
name: noto_sans_ext
schema_version: 5
fonts:
- name: Noto Sans Condensed
  styles:
  - family_name: Noto Sans Condensed
    type: Regular
    font: NotoSans-Condensed.ttf
    source_font: condensed.ttf
- name: Noto Sans Condensed Light
  styles:
  - family_name: Noto Sans Condensed Light
    type: Regular
    font: NotoSans-CondensedLight.ttf
    source_font: condensed-light.ttf
"#;

    const VARIABLE_FORMULA: &str = r#"---
name: work_sans
schema_version: 5
fonts:
- name: Work Sans
  styles:
  - family_name: Work Sans
    type: Regular
    font: WorkSans-Regular.ttf
    source_font: regular.ttf
    variable_font: false
  - family_name: Work Sans
    type: Regular
    font: WorkSans[wght].ttf
    variable_font: true
    variable_axes: [wght]
  - family_name: Work Sans
    type: Italic
    font: WorkSans-Italic[wght].ttf
    variable_font: true
    variable_axes: [wght]
"#;

    #[test]
    fn named_instance_families_satisfy_requested_weights() {
        let formula = Formula::from_yaml_str(NAMED_FORMULA).unwrap();
        let plan = plan_install(&formula, "Source Sans 3", &[400, 600], &[]);

        assert_eq!(
            plan.styles
                .iter()
                .map(|style| (style.family_name.as_str(), style.weight))
                .collect::<Vec<_>>(),
            vec![
                ("Source Sans 3", Some(400)),
                ("Source Sans 3 SemiBold", Some(600))
            ]
        );
        assert!(plan.instances.is_empty());
        assert!(plan.unreachable.is_empty());
    }

    #[test]
    fn named_instance_selection_respects_present_weights_and_unknown_weights() {
        let formula = Formula::from_yaml_str(NAMED_FORMULA).unwrap();

        let partial = plan_install(&formula, "Source Sans 3", &[400, 600], &[400]);
        assert_eq!(partial.styles.len(), 1);
        assert_eq!(partial.styles[0].family_name, "Source Sans 3 SemiBold");

        let unreachable = plan_install(&formula, "Source Sans 3", &[650], &[]);
        assert!(unreachable.styles.is_empty());
        assert!(unreachable.instances.is_empty());
        assert_eq!(unreachable.unreachable, vec![650]);
    }

    #[test]
    fn width_combined_sibling_families_satisfy_by_pure_weight_suffix() {
        let formula = Formula::from_yaml_str(WIDTH_FORMULA).unwrap();
        let plan = plan_install(&formula, "Noto Sans Condensed", &[300], &[]);

        assert_eq!(plan.styles.len(), 1);
        assert_eq!(plan.styles[0].family_name, "Noto Sans Condensed Light");
        assert_eq!(plan.styles[0].font.as_deref(), Some("NotoSans-CondensedLight.ttf"));
        assert_eq!(plan.styles[0].weight, Some(300));
        assert!(plan.instances.is_empty());
        assert!(plan.unreachable.is_empty());

        // A suffix naming a width token beside the weight never joins a
        // plain family's request (fontist/fontist#607).
        let plain = plan_install(&formula, "Noto Sans", &[300], &[]);
        assert!(plain.styles.is_empty());
        assert_eq!(plain.unreachable, vec![300]);
    }

    #[test]
    fn missing_weights_become_variable_instancing_requests() {
        let formula = Formula::from_yaml_str(VARIABLE_FORMULA).unwrap();
        let plan = plan_install(&formula, "Work Sans", &[400, 600], &[]);

        // 400 comes from the formula's own declared/static cut only when
        // declared; this formula declares no weights, so both requested
        // weights are instanced from each variable style.
        assert_eq!(
            plan.instances
                .iter()
                .map(|request| (request.family_name.as_str(), request.style_type.as_str(), request.weight))
                .collect::<Vec<_>>(),
            vec![
                ("Work Sans", "Regular", 400),
                ("Work Sans", "Italic", 400),
                ("Work Sans", "Regular", 600),
                ("Work Sans", "Italic", 600),
            ]
        );
        assert!(plan.unreachable.is_empty());
    }

    #[test]
    fn collection_styles_carry_the_collection_file_when_planned() {
        let formula = Formula::from_yaml_str(
            r#"---
name: pack
schema_version: 5
fonts: []
font_collections:
- filename: Pack.ttc
  source_filename: pack.zip
  fonts:
  - name: Pack Light
    styles:
    - family_name: Pack Light
      type: Regular
      weight: 300
      font: ignored.ttf
"#,
        )
        .unwrap();
        let plan = plan_install(&formula, "Pack", &[300], &[]);

        assert_eq!(plan.styles.len(), 1);
        assert_eq!(plan.styles[0].font.as_deref(), Some("Pack.ttc"));
        assert_eq!(plan.styles[0].source_font.as_deref(), Some("pack.zip"));
    }

    #[test]
    fn empty_requests_produce_an_empty_plan() {
        let formula = Formula::from_yaml_str(NAMED_FORMULA).unwrap();
        assert_eq!(plan_install(&formula, "Source Sans 3", &[], &[]), InstallPlan::default());
    }
}
