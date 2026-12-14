//! The formula index build: the collection scan that builds the
//! key/path indexes over every formula file.
//!
//! Mirrors `Fontist::Indexes::IndexMixin#add_formula` plus the three
//! index classes' `index_key_for_style` / `normalize_key`:
//!
//! - default family: `style.default_family_name || style.family_name`,
//!   downcased (`DefaultFamilyFontIndex`)
//! - preferred family: `style.preferred_family_name || style.family_name`,
//!   downcased (`PreferredFamilyFontIndex`)
//! - filename: `style.font`, verbatim (`FilenameIndex`)
//!
//! Fonts inside a `font_collections` entry take the collection's
//! `filename` as their style font, exactly as `Formula#collection_fonts`
//! assigns `style.font = collection.filename` before indexing.
//!
//! Paths are recorded relative to the formulas directory (the prefix the
//! caller passes), appended in first-seen order, and de-duplicated per
//! key — `merge_existing_entry?`'s `concat(...).uniq!`. Entry order is
//! first-seen key order, so feeding files in the same order Ruby's
//! `Formula.all` walks them yields a row-identical index.
//!
//! One deliberate divergence: a style with no family name makes Ruby's
//! `prepare_index_key` raise and abort the whole build (the cleartype
//! formula's collection styles ship without one, so the Ruby build cannot
//! index the real corpus). Such a style is indexed under its font's name
//! instead — the key the gem's shipped index records for those styles.

use serde::Deserialize;
use serde_yaml::Value;
use std::collections::HashMap;

/// One index: ordered `(key, formula paths)` pairs.
pub type IndexEntries = Vec<(String, Vec<String>)>;

/// The three indexes `Fontist::Index.rebuild` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaIndexes {
    pub default_family: IndexEntries,
    pub preferred_family: IndexEntries,
    pub filename: IndexEntries,
}

#[derive(Debug, Deserialize)]
struct FormulaDoc {
    #[serde(default)]
    fonts: Vec<FontFamily>,
    #[serde(default)]
    font_collections: Vec<FontCollection>,
}

#[derive(Debug, Deserialize)]
struct FontCollection {
    filename: Option<String>,
    #[serde(default)]
    fonts: Vec<FontFamily>,
}

#[derive(Debug, Deserialize)]
struct FontFamily {
    name: Option<String>,
    #[serde(default)]
    styles: Vec<Style>,
}

#[derive(Debug, Deserialize)]
struct Style {
    family_name: Option<String>,
    font: Option<String>,
    preferred_family_name: Option<String>,
    default_family_name: Option<String>,
}

/// A formula file the builder could not read. Ruby's `Formula.from_file`
/// warns and drops such files (`rescue Lutaml::Model::Error ... nil`),
/// and the index build compacts them away.
#[derive(Debug)]
pub struct UnreadableFormula {
    pub path: String,
    pub message: String,
}

/// Builds the three indexes from formula files in the given order.
///
/// `formulas_dir` is the prefix stripped from each path to make it
/// relative (Ruby's `relative_formula_path`). Files that fail to parse
/// are skipped and reported, matching the Ruby build's behaviour of
/// dropping formulas `from_file` could not load.
pub fn build_indexes(
    files: &[(String, String)],
    formulas_dir: &str,
) -> (FormulaIndexes, Vec<UnreadableFormula>) {
    let mut builder = Builder::new(formulas_dir);
    let mut unreadable = Vec::new();

    for (path, yaml) in files {
        match serde_yaml::from_str::<FormulaDoc>(yaml) {
            Ok(doc) => builder.add_formula(&doc, path),
            Err(error) => unreadable.push(UnreadableFormula {
                path: path.clone(),
                message: error.to_string(),
            }),
        }
    }

    (builder.finish(), unreadable)
}

/// Whether a document is a formula at all. A file serde can read but
/// whose root is not a mapping (a scalar, a list) is not a formula, and
/// Ruby's model load rejects it.
pub fn formula_document(yaml: &str) -> bool {
    matches!(serde_yaml::from_str::<Value>(yaml), Ok(Value::Mapping(_)))
}

struct KeyIndex {
    order: Vec<String>,
    paths: HashMap<String, Vec<String>>,
}

impl KeyIndex {
    fn new() -> Self {
        Self { order: Vec::new(), paths: HashMap::new() }
    }

    fn add(&mut self, key: String, path: String) {
        match self.paths.get_mut(&key) {
            Some(paths) => {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
            None => {
                self.order.push(key.clone());
                self.paths.insert(key, vec![path]);
            }
        }
    }

    fn finish(self) -> IndexEntries {
        self.order
            .into_iter()
            .map(|key| {
                let paths = self.paths.get(&key).cloned().unwrap_or_default();
                (key, paths)
            })
            .collect()
    }
}

struct Builder {
    prefix: String,
    default_family: KeyIndex,
    preferred_family: KeyIndex,
    filename: KeyIndex,
}

impl Builder {
    fn new(formulas_dir: &str) -> Self {
        let mut prefix = formulas_dir.replace('\\', "/");
        if !prefix.is_empty() && !prefix.ends_with('/') {
            prefix.push('/');
        }
        Self {
            prefix,
            default_family: KeyIndex::new(),
            preferred_family: KeyIndex::new(),
            filename: KeyIndex::new(),
        }
    }

    fn add_formula(&mut self, doc: &FormulaDoc, path: &str) {
        let relative = self.relative_path(path);
        for family in &doc.fonts {
            for style in &family.styles {
                self.add_style(style, style.font.as_deref(), family.name.as_deref(), &relative);
            }
        }
        for collection in &doc.font_collections {
            for family in &collection.fonts {
                for style in &family.styles {
                    self.add_style(
                        style,
                        collection.filename.as_deref(),
                        family.name.as_deref(),
                        &relative,
                    );
                }
            }
        }
    }

    fn add_style(&mut self, style: &Style, font: Option<&str>, font_name: Option<&str>, relative: &str) {
        if let Some(key) = family_key(
            style.default_family_name.as_deref(),
            &style.family_name,
            font_name,
        ) {
            self.default_family.add(key, relative.to_string());
        }
        if let Some(key) = family_key(
            style.preferred_family_name.as_deref(),
            &style.family_name,
            font_name,
        ) {
            self.preferred_family.add(key, relative.to_string());
        }
        if let Some(font) = font {
            if !font.is_empty() {
                self.filename.add(font.to_string(), relative.to_string());
            }
        }
    }

    fn relative_path(&self, path: &str) -> String {
        let normalized = path.replace('\\', "/");
        normalized
            .strip_prefix(&self.prefix)
            .unwrap_or(&normalized)
            .to_string()
    }

    fn finish(self) -> FormulaIndexes {
        FormulaIndexes {
            default_family: self.default_family.finish(),
            preferred_family: self.preferred_family.finish(),
            filename: self.filename.finish(),
        }
    }
}

/// `index_key_for_style` for the family indexes: the specific name when
/// present, otherwise the family name, then downcased. A style with
/// neither — which makes Ruby raise and abort the build — falls back to
/// the font's own name, so one malformed formula cannot drop the corpus.
fn family_key(
    specific: Option<&str>,
    family_name: &Option<String>,
    font_name: Option<&str>,
) -> Option<String> {
    let raw = specific
        .filter(|name| !name.is_empty())
        .or(family_name.as_deref())
        .filter(|name| !name.is_empty())
        .or(font_name.filter(|name| !name.is_empty()))?;
    Some(raw.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "/formulas";

    fn file(path: &str, yaml: &str) -> (String, String) {
        (path.to_string(), yaml.to_string())
    }

    #[test]
    fn indexes_families_and_collections_in_first_seen_order() {
        let files = vec![
            file(
                "/formulas/google/nacelle.yml",
                r#"
fonts:
- name: Nacelle
  styles:
  - family_name: Nacelle
    default_family_name: Nacelle
    font: Nacelle-Regular.otf
  - family_name: Nacelle
    type: Bold
    preferred_family_name: Nacelle
    font: Nacelle-Bold.otf
font_collections:
- filename: Nacelle.ttc
  fonts:
  - name: Nacelle Display
    styles:
    - family_name: Nacelle Display
      font: ignored-inside-a-collection.otf
"#,
            ),
            file(
                "/formulas/andale.yml",
                r#"
fonts:
- name: Nacelle
  styles:
  - family_name: Nacelle
    font: AndaleMo.TTF
"#,
            ),
        ];

        let (indexes, unreadable) = build_indexes(&files, DIR);
        assert!(unreadable.is_empty());

        // The collection's filename overrides the style's own font, and
        // the second formula appends to the key already seen.
        assert_eq!(
            indexes.default_family,
            vec![
                ("nacelle".into(), vec!["google/nacelle.yml".into(), "andale.yml".into()]),
                ("nacelle display".into(), vec!["google/nacelle.yml".into()]),
            ]
        );
        assert_eq!(
            indexes.filename,
            vec![
                ("Nacelle-Regular.otf".into(), vec!["google/nacelle.yml".into()]),
                ("Nacelle-Bold.otf".into(), vec!["google/nacelle.yml".into()]),
                ("Nacelle.ttc".into(), vec!["google/nacelle.yml".into()]),
                ("AndaleMo.TTF".into(), vec!["andale.yml".into()]),
            ]
        );
    }

    #[test]
    fn a_repeated_path_is_recorded_once() {
        let files = vec![file(
            "/formulas/dup.yml",
            r#"
fonts:
- name: Dup
  styles:
  - family_name: Dup
    font: Dup.otf
  - family_name: Dup
    font: Dup-Bold.otf
"#,
        )];

        let (indexes, _) = build_indexes(&files, DIR);
        assert_eq!(indexes.default_family, vec![("dup".into(), vec!["dup.yml".into()])]);
        assert_eq!(indexes.filename.len(), 2);
    }

    #[test]
    fn an_unreadable_file_is_skipped_and_reported() {
        let files = vec![
            file("/formulas/broken.yml", "fonts: ["),
            file(
                "/formulas/ok.yml",
                "fonts:\n- name: Ok\n  styles:\n  - family_name: Ok\n    font: Ok.otf\n",
            ),
        ];

        let (indexes, unreadable) = build_indexes(&files, DIR);
        assert_eq!(unreadable.len(), 1);
        assert_eq!(unreadable[0].path, "/formulas/broken.yml");
        assert_eq!(indexes.default_family, vec![("ok".into(), vec!["ok.yml".into()])]);
    }

    #[test]
    fn paths_outside_the_formulas_dir_stay_absolute() {
        let files = vec![file(
            "/elsewhere/extra.yml",
            "fonts:\n- name: X\n  styles:\n  - family_name: X\n    font: X.otf\n",
        )];

        let (indexes, _) = build_indexes(&files, DIR);
        assert_eq!(indexes.filename[0].1, vec!["/elsewhere/extra.yml".to_string()]);
    }
}
