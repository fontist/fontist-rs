//! Style matching: `Fontist::Css::Styles`'s face resolution over a formula's
//! fonts — the fixed style-name table mapped to CSS weight/italic tuples,
//! and the deduplicated upright-first, weight-sorted face list.

use serde::Deserialize;
use std::collections::HashSet;

/// Fixed table: style name (case and separators ignored) => weight.
/// Mirrors `Fontist::Css::Styles::WEIGHTS` (note "book" is 400 here, unlike
/// the canonical CSS keyword table in [`crate::weights`]).
pub const WEIGHTS: &[(&str, i32)] = &[
    ("thin", 100),
    ("hairline", 100),
    ("extralight", 200),
    ("ultralight", 200),
    ("light", 300),
    ("regular", 400),
    ("normal", 400),
    ("book", 400),
    ("medium", 500),
    ("semibold", 600),
    ("demibold", 600),
    ("bold", 700),
    ("extrabold", 800),
    ("ultrabold", 800),
    ("black", 900),
    ("heavy", 900),
];

/// One resolved face: its weight, italic flag, and the index of the style in
/// the flattened style list it came from (the first style for its tuple).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub weight: i32,
    pub italic: bool,
    pub style_index: usize,
}

fn weight_for(name: &str) -> Option<i32> {
    WEIGHTS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, weight)| *weight)
}

/// Ruby's `Styles.face_for`: the style name lowercased, the italic/oblique
/// tokens removed, separators dropped; the fixed table read on that base
/// (empty base is "regular"). None when the name is not in the table.
pub fn face_for(name: &str) -> Option<(i32, bool)> {
    let lowered = name.to_ascii_lowercase();
    let italic = lowered.contains("italic") || lowered.contains("oblique");
    let base = lowered.replace("italic", "").replace("oblique", "");
    let base: String = base
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '_' && *c != '-')
        .collect();
    let key = if base.is_empty() {
        "regular".to_string()
    } else {
        base
    };
    weight_for(&key).map(|weight| (weight, italic))
}

/// Ruby's `Styles.faces` over style names in formula order: resolve each
/// style to its face, keep the first style of each (italic, weight) tuple,
/// and sort upright first by weight.
pub fn faces(names: &[String]) -> Vec<Face> {
    let mut seen: HashSet<(bool, i32)> = HashSet::new();
    let mut out: Vec<Face> = Vec::new();
    for (style_index, name) in names.iter().enumerate() {
        let Some((weight, italic)) = face_for(name) else {
            continue;
        };
        if seen.insert((italic, weight)) {
            out.push(Face {
                weight,
                italic,
                style_index,
            });
        }
    }
    out.sort_by_key(|face| (face.italic as u8, face.weight));
    out
}

/// `Styles.token`: "600i" for italic 600, "400" for upright 400.
pub fn token(italic: bool, weight: i32) -> String {
    format!("{}{}", weight, if italic { "i" } else { "" })
}

/// Ruby's `Styles.parse`: comma-separated weight tokens ("300,600i") to the
/// sorted unique `(italic as u8, weight)` tuples; Err(token) for a malformed
/// token (Ruby's InvalidStyleError).
pub fn parse(styles: &[String]) -> Result<Vec<(u8, i32)>, String> {
    let mut out: Vec<(u8, i32)> = Vec::new();
    for value in styles {
        for token in value.split(',') {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            let parsed = parse_token(token)?;
            if !out.contains(&parsed) {
                out.push(parsed);
            }
        }
    }
    out.sort();
    Ok(out)
}

fn parse_token(token: &str) -> Result<(u8, i32), String> {
    let bytes = token.as_bytes();
    let shape = (bytes.len() == 3 || bytes.len() == 4)
        && (b'1'..=b'9').contains(&bytes[0])
        && bytes.get(1) == Some(&b'0')
        && bytes.get(2) == Some(&b'0');
    if !shape {
        return Err(token.to_string());
    }
    let italic = match bytes.get(3) {
        None => 0,
        Some(b'i') => 1,
        Some(_) => return Err(token.to_string()),
    };
    Ok((italic, i32::from(bytes[0] - b'0') * 100))
}

// The formula shape the resolver reads: `fonts` followed by the collection
// fonts (`Formula#all_fonts`), each style named by `preferred_type || type`.
#[derive(Debug, Deserialize)]
struct FormulaDoc {
    #[serde(default)]
    fonts: Vec<Family>,
    #[serde(default)]
    font_collections: Vec<Collection>,
}

#[derive(Debug, Deserialize)]
struct Collection {
    #[serde(default)]
    fonts: Vec<Family>,
}

#[derive(Debug, Deserialize)]
struct Family {
    #[serde(default)]
    styles: Vec<Style>,
}

#[derive(Debug, Deserialize)]
struct Style {
    #[serde(rename = "type", default)]
    style_type: Option<String>,
    #[serde(default)]
    preferred_type: Option<String>,
}

impl Style {
    fn name(&self) -> String {
        self.preferred_type
            .clone()
            .or_else(|| self.style_type.clone())
            .unwrap_or_default()
    }
}

impl FormulaDoc {
    fn style_names(&self) -> Vec<String> {
        let collection_styles = self
            .font_collections
            .iter()
            .flat_map(|collection| collection.fonts.iter())
            .flat_map(|family| family.styles.iter());
        self.fonts
            .iter()
            .flat_map(|family| family.styles.iter())
            .chain(collection_styles)
            .map(Style::name)
            .collect()
    }
}

/// The face list for one formula YAML document, resolving the style names in
/// `Formula#all_fonts` order.
pub fn faces_from_yaml(yaml: &str) -> Result<Vec<Face>, serde_yaml::Error> {
    let doc: FormulaDoc = serde_yaml::from_str(yaml)?;
    Ok(faces(&doc.style_names()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_style_names_to_weight_and_italic() {
        assert_eq!(face_for("Regular"), Some((400, false)));
        assert_eq!(face_for("Bold"), Some((700, false)));
        assert_eq!(face_for("Bold Italic"), Some((700, true)));
        assert_eq!(face_for("SemiBold"), Some((600, false)));
        assert_eq!(face_for("Extra Light"), Some((200, false)));
        assert_eq!(face_for("Book"), Some((400, false)));
        assert_eq!(face_for("Light Oblique"), Some((300, true)));
        assert_eq!(face_for("Demi_Bold"), Some((600, false)));
        assert_eq!(face_for("MediumItalic"), Some((500, true)));
        assert_eq!(face_for("Italic"), Some((400, true)));
        assert_eq!(face_for("Vendor Thing"), None);
    }

    #[test]
    fn faces_dedup_first_style_and_sort_upright_first() {
        let names: Vec<String> = ["Regular", "Italic", "Bold", "Regular", "Book"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let faces = faces(&names);
        assert_eq!(
            faces,
            vec![
                Face {
                    weight: 400,
                    italic: false,
                    style_index: 0
                },
                Face {
                    weight: 700,
                    italic: false,
                    style_index: 2
                },
                Face {
                    weight: 400,
                    italic: true,
                    style_index: 1
                },
            ]
        );
    }

    #[test]
    fn parses_style_tokens() {
        let styles = vec![
            "600i, 300".to_string(),
            "400".to_string(),
            "300".to_string(),
        ];
        assert_eq!(parse(&styles).unwrap(), vec![(0, 300), (0, 400), (1, 600)]);
        assert_eq!(parse(&["".to_string()]).unwrap(), vec![]);
        assert_eq!(parse(&["99".to_string()]).unwrap_err(), "99");
        assert_eq!(parse(&["400I".to_string()]).unwrap_err(), "400I");
        assert_eq!(token(true, 600), "600i");
        assert_eq!(token(false, 400), "400");
    }

    #[test]
    fn reads_fonts_then_collection_fonts() {
        let yaml = r#"---
schema_version: 5
fonts:
- name: Family
  styles:
  - family_name: Family
    type: Regular
  - family_name: Family
    type: Regular
    preferred_type: Bold
font_collections:
- filename: Pack.ttc
  fonts:
  - name: Face
    styles:
    - type: Italic
"#;
        let faces = faces_from_yaml(yaml).unwrap();
        let tuples: Vec<(i32, bool, usize)> = faces
            .iter()
            .map(|f| (f.weight, f.italic, f.style_index))
            .collect();
        assert_eq!(
            tuples,
            vec![(400, false, 0), (700, false, 1), (400, true, 2)]
        );
    }
}
