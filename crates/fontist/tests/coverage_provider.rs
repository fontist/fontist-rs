#![cfg(feature = "fontisan-engine")]
//! Coverage provider seam over the fontist gem's example fonts (gated on
//! `FONTIST_REPO`, like `face_facts_real_fonts.rs`): authoritative
//! best-Unicode-cmap ranges, the `(path, collection_index)` cache, missing and
//! corrupt inputs, the precomputed `RangeCoverage` constructors, and the
//! `*_auto` fallback/replacement paths needing no caller-built coverage.

use fontisan::sfnt::{Font, Options};
use fontist::coverage::{Coverage, FontisanCoverage, NoCoverage, RangeCoverage};
use fontist::face_facts::{read_face_facts_path, read_located};
use fontist::located::LocatedFont;
use fontist::scoped::ScopedFonts;
use std::path::{Path, PathBuf};

fn repo_available() -> Option<PathBuf> {
    let repo = PathBuf::from(std::env::var_os("FONTIST_REPO")?);
    repo.join("spec/examples/fonts").is_dir().then_some(repo)
}

fn example(repo: &Path, name: &str) -> PathBuf {
    repo.join("spec/examples/fonts").join(name)
}

fn font_ranges(path: &Path, index: usize) -> Vec<(u32, u32)> {
    let bytes = std::fs::read(path).expect("read font");
    Font::load(&bytes, index, Options::default())
        .expect("load font")
        .coverage_ranges()
}

fn covers_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let code = c as u32;
    ranges
        .iter()
        .any(|&(start, end)| start <= code && code <= end)
}

fn rename_family(face: &mut LocatedFont, family: &str) {
    face.family_name = family.to_string();
    face.preferred_family_name = Some(family.to_string());
    face.full_name = format!("{family} {}", face.style_type);
}

/// A temporary file removed on drop.
struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(label: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "fontist-rs-coverage-{}-{label}",
            std::process::id()
        ));
        std::fs::write(&path, bytes).expect("write temp file");
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[test]
fn provider_matches_fontisan_ranges_for_static_collection_and_variable_fonts() {
    let Some(repo) = repo_available() else {
        eprintln!("skipping coverage provider test: set FONTIST_REPO to the fontist gem checkout");
        return;
    };
    let cases: [(PathBuf, Option<i64>, usize); 5] = [
        (example(&repo, "overpass-regular.otf"), None, 0),
        (example(&repo, "Lato-Heavy.ttf"), None, 0),
        (example(&repo, "NotoSansOriya.ttc"), Some(0), 0),
        (example(&repo, "NotoSansOriya.ttc"), Some(1), 1),
        (
            repo.join("spec/fixtures/fonts/MonaSansVF/MonaSansMonoVF[wght].ttf"),
            None,
            0,
        ),
    ];
    let provider = FontisanCoverage::new();
    for (path, collection_index, font_index) in cases {
        let face = read_located(&path, collection_index).expect("located face");
        let expected = font_ranges(&path, font_index);
        assert!(!expected.is_empty(), "{path:?}");
        let got = provider.ranges(&face).expect("provider ranges");
        assert_eq!(got, expected, "{path:?}");
        assert_eq!(
            got,
            fontist::face_facts::read_coverage_ranges_path(&path, collection_index)
                .expect("bridge ranges"),
            "{path:?}"
        );
        for c in ['A', 'g', 'é', '一', 'କ', '\u{1F600}', '\u{10FFFF}'] {
            assert_eq!(
                provider.covers(&face, c),
                covers_ranges(&expected, c),
                "{path:?} {c:?}"
            );
        }
    }

    // The two collection faces are cached as separate keys.
    let oriya = example(&repo, "NotoSansOriya.ttc");
    let regular = read_located(&oriya, Some(0)).expect("face 0");
    let bold = read_located(&oriya, Some(1)).expect("face 1");
    let faces = FontisanCoverage::new();
    assert_eq!(faces.ranges(&regular), Some(font_ranges(&oriya, 0)));
    assert_eq!(faces.ranges(&bold), Some(font_ranges(&oriya, 1)));
    assert_eq!(faces.cached_len(), 2);
}

#[test]
fn provider_treats_missing_corrupt_and_out_of_range_faces_as_no_coverage() {
    let Some(repo) = repo_available() else {
        return;
    };
    let provider = FontisanCoverage::new();

    let missing = LocatedFont {
        path: "/nonexistent/fontist-rs/coverage/missing.ttf".to_string(),
        ..LocatedFont::default()
    };
    assert!(!provider.covers(&missing, 'A'));
    assert_eq!(provider.ranges(&missing), None);

    // An out-of-range collection index and a negative index are misses.
    let oriya = example(&repo, "NotoSansOriya.ttc");
    let oriya_text = oriya.to_string_lossy().into_owned();
    let out_of_range = LocatedFont {
        path: oriya_text.clone(),
        collection_index: Some(99),
        ..LocatedFont::default()
    };
    assert!(!provider.covers(&out_of_range, 'A'));
    assert_eq!(provider.ranges(&out_of_range), None);
    assert_eq!(provider.ranges_for(&oriya_text, Some(-1)), None);

    // A file that is not a font is a miss, never a panic.
    let corrupt_file = TempFile::new("corrupt.ttf", b"this is not a font");
    let corrupt = LocatedFont {
        path: corrupt_file.path.to_string_lossy().into_owned(),
        ..LocatedFont::default()
    };
    assert!(!provider.covers(&corrupt, 'A'));
    assert_eq!(provider.ranges(&corrupt), None);

    // The synthetic last-resort face has no path at all.
    let synthetic = LocatedFont::default();
    assert!(!provider.covers(&synthetic, 'A'));
    assert_eq!(provider.ranges(&synthetic), None);
}

#[test]
fn range_coverage_from_real_face_facts_matches_the_provider() {
    let Some(repo) = repo_available() else {
        return;
    };
    let path = example(&repo, "overpass-regular.otf");
    let path_text = path.to_string_lossy().into_owned();
    let located = read_located(&path, None).expect("Overpass Regular");
    let facts = read_face_facts_path(&path, None).expect("face facts");
    assert!(!facts.coverage_ranges.is_empty());

    let from_rows = RangeCoverage::from_face_facts(vec![(path_text.clone(), None, facts.clone())]);
    let from_located = RangeCoverage::from_located_facts(vec![(located.clone(), facts.clone())]);
    let provider = FontisanCoverage::new();
    assert_eq!(from_rows.len(), 1);
    assert_eq!(
        from_rows.ranges(&located),
        Some(facts.coverage_ranges.as_slice())
    );
    for c in ['A', 'z', 'é', '一', '\u{10FFFF}'] {
        let expected = provider.covers(&located, c);
        assert_eq!(from_rows.covers(&located, c), expected, "{c:?}");
        assert_eq!(from_located.covers(&located, c), expected, "{c:?}");
    }
}

#[test]
fn auto_fallback_and_replacement_use_the_real_cmap_without_caller_coverage() {
    let Some(repo) = repo_available() else {
        return;
    };
    let overpass_path = example(&repo, "overpass-regular.otf");
    let lato_path = example(&repo, "Lato-Heavy.ttf");
    let oriya_path = example(&repo, "NotoSansOriya.ttc");

    let overpass = read_located(&overpass_path, None).expect("Overpass Regular");
    let lato = read_located(&lato_path, None).expect("Lato Heavy");
    let oriya_regular = read_located(&oriya_path, Some(0)).expect("Noto Sans Oriya face 0");
    let oriya_bold = read_located(&oriya_path, Some(1)).expect("Noto Sans Oriya face 1");

    let overpass_ranges = font_ranges(&overpass_path, 0);
    let lato_ranges = font_ranges(&lato_path, 0);
    let oriya_ranges = font_ranges(&oriya_path, 0);

    // An Oriya codepoint the Latin fixtures do not cover.
    let oriya_char = oriya_ranges
        .iter()
        .flat_map(|&(start, end)| start.max(0x0B00)..=end.min(0x0B7F))
        .filter_map(char::from_u32)
        .find(|c| !covers_ranges(&overpass_ranges, *c) && !covers_ranges(&lato_ranges, *c))
        .expect("Oriya fixture covers an Oriya codepoint the Latin fonts lack");
    assert!(covers_ranges(&oriya_ranges, oriya_char));

    let faces = [
        overpass.clone(),
        lato.clone(),
        oriya_regular.clone(),
        oriya_bold.clone(),
    ];
    let scope = ScopedFonts::new(&[], &faces);

    // The lazy provider picks the Oriya face; NoCoverage finds nothing.
    let found = scope
        .fallback_for_auto(oriya_char, Some(&overpass.face_id()), None, None)
        .expect("the Oriya face covers the character");
    assert_eq!(found.path, oriya_regular.path);
    assert_eq!(found.collection_index, Some(0));
    assert!(scope
        .fallback_for(
            oriya_char,
            Some(&overpass.face_id()),
            None,
            None,
            &NoCoverage
        )
        .is_none());
    assert_eq!(
        scope
            .fallback_for_styled_auto(oriya_char, Some(&lato.face_id()), None, Some(false))
            .map(|face| (face.path, face.collection_index)),
        Some((oriya_regular.path.clone(), Some(0)))
    );

    // Replacement: give the Latin-heavy fixture the preferred candidate's name
    // and the Oriya fixture the fallback family's name; only the Oriya face
    // covers the character, so the auto path moves to it.
    let mut serif = lato;
    rename_family(&mut serif, "Source Serif 4");
    let mut sans = oriya_regular;
    rename_family(&mut sans, "Source Sans 3");
    let candidates = [serif.clone(), sans.clone()];
    let scope = ScopedFonts::new(&[], &candidates);
    let chars = [oriya_char];
    let chosen = scope.replacement_face_auto("Source Serif 4", "Regular", &chars);
    assert_eq!(chosen.family_name, "Source Sans 3");
    assert_eq!(chosen.path, sans.path);
    let without_coverage = scope.replacement_face("Source Serif 4", "Regular", &chars, &NoCoverage);
    assert_eq!(without_coverage.family_name, "Source Serif 4");
}
