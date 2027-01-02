#![cfg(feature = "fontisan-engine")]
//! Face facts read through the fontisan-rs bridge over the fontist gem's
//! example fonts (gated on `FONTIST_REPO`, like `weights_ruby_parity.rs`).
//!
//! These pin the bridge's reads of the published `fontisan` crate: names
//! (typographic/preferred, WWS where present, PostScript), weight/italic,
//! kind, file format, fvar axis facts and best-Unicode-cmap coverage count
//! and ranges, per collection face.

use fontist::face_facts::read_located;
use fontist::located::FaceKind;
use std::path::PathBuf;

fn repo_available() -> Option<PathBuf> {
    let repo = PathBuf::from(std::env::var_os("FONTIST_REPO")?);
    repo.join("spec/examples/fonts").is_dir().then_some(repo)
}

#[test]
fn reads_otf_facts_from_overpass_regular() {
    let Some(repo) = repo_available() else {
        eprintln!("skipping face facts test: set FONTIST_REPO to the fontist gem checkout");
        return;
    };
    let path = repo.join("spec/examples/fonts/overpass-regular.otf");
    let face = read_located(&path, None).expect("Overpass Regular reads");
    assert_eq!(face.family_name, "Overpass");
    assert_eq!(face.typographic_family(), "Overpass");
    assert_eq!(face.postscript_name.as_deref(), Some("Overpass-Regular"));
    assert_eq!(face.kind, Some(FaceKind::OpenType));
    assert_eq!(face.weight, Some(400));
    assert_eq!(face.italic, Some(false));
    assert_eq!(face.format.as_deref(), Some("otf"));
    assert!(face.font_class.is_some());
}

#[test]
fn reads_ttf_weight_and_class_from_lato_heavy() {
    let Some(repo) = repo_available() else {
        return;
    };
    let path = repo.join("spec/examples/fonts/Lato-Heavy.ttf");
    let face = read_located(&path, None).expect("Lato Heavy reads");
    assert_eq!(face.typographic_family(), "Lato");
    assert_eq!(face.typographic_style(), "Heavy");
    assert_eq!(face.weight, Some(800));
    assert_eq!(face.kind, Some(FaceKind::TrueType));
    assert_eq!(face.postscript_name.as_deref(), Some("Lato-Heavy"));
    assert!(!face
        .family_aliases
        .iter()
        .any(|alias| alias == &face.typographic_family().to_string()));
}

#[test]
fn reads_collection_faces_individually() {
    let Some(repo) = repo_available() else {
        return;
    };
    let path = repo.join("spec/examples/fonts/NotoSansOriya.ttc");
    let regular = read_located(&path, Some(0)).expect("collection face 0 reads");
    let bold = read_located(&path, Some(1)).expect("collection face 1 reads");
    assert_eq!(regular.collection_index, Some(0));
    assert_eq!(bold.collection_index, Some(1));
    assert_eq!(regular.family_name, bold.family_name);
    assert_ne!(regular.typographic_style(), bold.typographic_style());
    assert_ne!(regular.postscript_name, bold.postscript_name);
    assert_eq!(regular.weight, Some(400));
    assert_eq!(bold.weight, Some(700));
}

#[test]
fn reads_variable_axis_facts() {
    let Some(repo) = repo_available() else {
        return;
    };
    let path = repo.join("spec/fixtures/fonts/MonaSansVF/MonaSansMonoVF[wght].ttf");
    let face = read_located(&path, None).expect("Mona Sans Mono VF reads");
    assert!(face.variable_font);
    assert_eq!(face.kind, Some(FaceKind::Variable));
    assert_eq!(face.variable_axes, vec!["wght".to_string()]);
    let axis = face
        .axis_facts
        .iter()
        .find(|axis| axis.tag == "wght")
        .expect("wght axis");
    assert!(axis.min <= axis.default);
    assert!(axis.default <= axis.max);
    assert!(axis.min < axis.max);
    assert!(!axis.name.is_empty());
}

#[test]
fn coverage_ranges_helpers_and_file_enumeration_match_typed_faces() {
    let Some(repo) = repo_available() else {
        return;
    };
    let single = repo.join("spec/examples/fonts/overpass-regular.otf");
    let bytes = std::fs::read(&single).expect("read Overpass");
    let font = fontisan::sfnt::Font::load(&bytes, 0, fontisan::sfnt::Options::default())
        .expect("load Overpass");
    assert_eq!(
        fontist::face_facts::read_coverage_ranges(&bytes, 0),
        Some(font.coverage_ranges())
    );
    assert_eq!(
        fontist::face_facts::read_coverage_ranges_path(&single, None),
        Some(font.coverage_ranges())
    );
    assert_eq!(
        fontist::face_facts::read_coverage_ranges_path(&single, Some(-1)),
        None
    );
    let rows = fontist::face_facts::read_located_file(&single);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].collection_index, None);
    assert_eq!(rows[0].family_name, "Overpass");

    let collection = repo.join("spec/examples/fonts/NotoSansOriya.ttc");
    let rows = fontist::face_facts::read_located_file(&collection);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].collection_index, Some(0));
    assert_eq!(rows[1].collection_index, Some(1));
    for (index, row) in rows.iter().enumerate() {
        let bytes = std::fs::read(&collection).expect("read collection");
        let font = fontisan::sfnt::Font::load(&bytes, index, fontisan::sfnt::Options::default())
            .expect("load face");
        assert_eq!(
            fontist::face_facts::read_coverage_ranges_path(&collection, Some(index as i64)),
            Some(font.coverage_ranges())
        );
        assert_eq!(row.path, collection.to_string_lossy());
    }
}

#[test]
fn canonical_document_and_typed_accessors_agree() {
    let Some(repo) = repo_available() else {
        return;
    };
    let cases = [
        (
            repo.join("spec/examples/fonts/overpass-regular.otf"),
            0usize,
        ),
        (repo.join("spec/examples/fonts/Lato-Heavy.ttf"), 0),
        (repo.join("spec/examples/fonts/NotoSansOriya.ttc"), 1),
        (
            repo.join("spec/fixtures/fonts/MonaSansVF/MonaSansMonoVF[wght].ttf"),
            0,
        ),
    ];
    for (path, index) in cases {
        let bytes = std::fs::read(&path).expect("read font");
        let font = fontisan::sfnt::Font::load(&bytes, index, fontisan::sfnt::Options::default())
            .expect("load font");
        let facts = fontist::face_facts::read_face_facts(&bytes, index).expect("facts");
        let traits = font.traits();
        assert_eq!(facts.weight, Some(i32::from(traits.weight)), "{path:?}");
        assert_eq!(facts.italic, Some(traits.italic), "{path:?}");
        assert_eq!(
            facts.codepoint_count,
            Some(font.codepoint_count() as u32),
            "{path:?}"
        );
        let doc = fontist::face_facts::canonical_face_facts(&bytes, index).expect("document");
        assert_eq!(
            doc["coverage"]["codepoints"].as_u64(),
            Some(font.codepoint_count() as u64),
            "{path:?}"
        );
        let full_ranges = font.coverage_ranges();
        let typed_ranges: Vec<(u32, u32)> = full_ranges
            .iter()
            .copied()
            .take(fontisan::sfnt::facts::MAX_COVERAGE_RANGES)
            .collect();
        assert!(!typed_ranges.is_empty(), "{path:?}");
        assert!(
            typed_ranges.iter().all(|(start, end)| start <= end),
            "{path:?}"
        );
        let doc_ranges: Vec<(u32, u32)> = doc["coverage"]["ranges"]
            .as_array()
            .expect("coverage ranges")
            .iter()
            .map(|range| {
                (
                    range[0].as_u64().expect("range start") as u32,
                    range[1].as_u64().expect("range end") as u32,
                )
            })
            .collect();
        assert_eq!(doc_ranges, typed_ranges, "{path:?}");
        assert_eq!(facts.coverage_ranges, typed_ranges, "{path:?}");
        let truncated = doc["coverage"]["ranges_truncated"]
            .as_bool()
            .unwrap_or(false);
        assert_eq!(
            truncated,
            full_ranges.len() > fontisan::sfnt::facts::MAX_COVERAGE_RANGES,
            "{path:?}"
        );
        assert_eq!(facts.coverage_ranges_truncated, truncated, "{path:?}");
        if !truncated {
            let covered: u64 = typed_ranges
                .iter()
                .map(|&(start, end)| u64::from(end) - u64::from(start) + 1)
                .sum();
            assert_eq!(covered, font.codepoint_count() as u64, "{path:?}");
        }
        assert_eq!(
            doc["traits"]["weight"].as_i64(),
            Some(i64::from(traits.weight))
        );
        assert_eq!(doc["traits"]["italic"].as_bool(), Some(traits.italic));
        if let Some(names) = doc["names"].as_object() {
            assert_eq!(
                names["family"].as_str(),
                Some(
                    facts
                        .preferred_family_name
                        .as_deref()
                        .unwrap_or(&facts.family_name)
                ),
                "{path:?}"
            );
        }
    }
}
