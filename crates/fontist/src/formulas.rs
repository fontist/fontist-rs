//! The v5 formula model, mirroring `Fontist::Formula`'s declarations that
//! the weights machinery reads: families, styles, and the per-style
//! `weight:` layer.
//!
//! Declarations belong to the style that made them: families of one formula
//! share style types ("Regular", "Italic"), so a type alone would let a
//! named-instance family's weight answer for the base family
//! (fontist/formulas#327) — [`Formula::declared_weights`] keys by
//! `[family_name, type]`.

use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub struct Formula {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub fonts: Vec<FontFamily>,
}

#[derive(Debug, Deserialize)]
pub struct FontFamily {
    pub name: String,
    #[serde(default)]
    pub styles: Vec<Style>,
}

#[derive(Debug, Deserialize)]
pub struct Style {
    pub family_name: String,
    #[serde(rename = "type")]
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
    pub formats: Vec<String>,
}

impl Formula {
    pub fn from_yaml_str(yaml: &str) -> Result<Self, serde_yaml::Error> {
        serde_yaml::from_str(yaml)
    }

    /// Declared weight per `[family_name, type]`, lowercase both sides —
    /// the join `weights_for` uses for non-folded cuts.
    pub fn declared_weights(&self) -> HashMap<(String, String), i32> {
        self.fonts
            .iter()
            .flat_map(|family| family.styles.iter())
            .filter_map(|style| {
                style
                    .weight
                    .map(|weight| (declaration_key(style), weight))
            })
            .collect()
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
        assert_eq!(declared[&("nacelle semibold".into(), "regular".into())], 600);
    }
}
