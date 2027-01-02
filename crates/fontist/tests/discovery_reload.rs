#![cfg(feature = "fontisan-engine")]
//! Incremental reload over real fonts (gated on `FONTIST_REPO`, like
//! `face_facts_real_fonts.rs`): copying, replacing and removing real font
//! files in a synthetic directory, watching the catalog delta, the located
//! rows and the coverage provider cache invalidation.

use fontist::catalog::{FontCatalog, FontReload};
use fontist::coverage::FontisanCoverage;
use fontist::face_facts::{read_coverage_ranges_path, read_located_file};
use fontist::located::FaceKind;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn repo_available() -> Option<PathBuf> {
    let repo = PathBuf::from(std::env::var_os("FONTIST_REPO")?);
    repo.join("spec/examples/fonts").is_dir().then_some(repo)
}

fn example(repo: &Path, name: &str) -> PathBuf {
    repo.join("spec/examples/fonts").join(name)
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("fontist-rs-reload-{}-{label}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(label: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "fontist-rs-reload-file-{}-{label}",
            std::process::id()
        ));
        fs::write(&path, bytes).expect("write temp file");
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn set_mtime(path: &Path, secs: u64) {
    let file = fs::File::options()
        .write(true)
        .open(path)
        .expect("open for mtime");
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
        .expect("set mtime");
}

fn file_paths(files: &[fontist::catalog::FontFile]) -> Vec<String> {
    files
        .iter()
        .map(|file| file.path.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn read_located_file_enumerates_single_and_collection_faces() {
    let Some(repo) = repo_available() else {
        eprintln!("skipping reload test: set FONTIST_REPO to the fontist gem checkout");
        return;
    };
    let single = example(&repo, "overpass-regular.otf");
    let rows = read_located_file(&single);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].family_name, "Overpass");
    assert_eq!(rows[0].collection_index, None);

    let collection = example(&repo, "NotoSansOriya.ttc");
    let rows = read_located_file(&collection);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].collection_index, Some(0));
    assert_eq!(rows[1].collection_index, Some(1));
    assert_eq!(rows[0].family_name, rows[1].family_name);
    assert_ne!(rows[0].typographic_style(), rows[1].typographic_style());

    assert!(read_located_file(Path::new("/nonexistent/fontist-rs/missing.ttf")).is_empty());
    let corrupt = TempFile::new("corrupt.ttf", b"not a font");
    assert!(read_located_file(&corrupt.path).is_empty());
}

#[test]
fn catalog_refresh_reports_real_font_changes_and_invalidates_coverage() {
    let Some(repo) = repo_available() else {
        return;
    };
    let dir = TempDir::new("catalog");
    let oriya_dest = dir.path.join("a-collection.ttc");
    let latin_dest = dir.path.join("z-latin.otf");
    fs::copy(example(&repo, "NotoSansOriya.ttc"), &oriya_dest).expect("copy collection");
    fs::copy(example(&repo, "overpass-regular.otf"), &latin_dest).expect("copy overpass");
    set_mtime(&latin_dest, 1_600_000_000);

    let mut catalog = FontCatalog::from_dirs([dir.path.clone()]);
    let first = catalog.refresh();
    assert_eq!(first.generation, 1);
    assert_eq!(
        file_paths(&first.added),
        vec![
            oriya_dest.to_string_lossy().into_owned(),
            latin_dest.to_string_lossy().into_owned()
        ]
    );
    assert!(first.changed.is_empty() && first.removed.is_empty());

    // Collection faces keep their collection indices; the single face has none.
    let collection_file = &first.added[0];
    assert_eq!(collection_file.faces.len(), 2);
    assert_eq!(collection_file.faces[0].collection_index, Some(0));
    assert_eq!(collection_file.faces[1].collection_index, Some(1));
    assert_eq!(collection_file.faces[0].weight, Some(400));
    assert_eq!(collection_file.faces[1].weight, Some(700));
    let single_file = &first.added[1];
    assert_eq!(single_file.faces.len(), 1);
    assert_eq!(single_file.faces[0].family_name, "Overpass");
    assert_eq!(single_file.faces[0].collection_index, None);
    assert_eq!(single_file.faces[0].kind, Some(FaceKind::OpenType));

    // Snapshot rows follow source order and collection order.
    let entries = catalog.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].path, collection_file.faces[0].path);
    assert_eq!(entries[0].collection_index, Some(0));
    assert_eq!(entries[1].collection_index, Some(1));
    assert_eq!(entries[2].family_name, "Overpass");

    // Cache the Overpass coverage, then replace the file with Lato Heavy.
    let provider = FontisanCoverage::new();
    let before = provider
        .ranges(&single_file.faces[0])
        .expect("Overpass coverage");
    assert_eq!(
        before,
        fontist::face_facts::read_coverage_ranges_path(
            &example(&repo, "overpass-regular.otf"),
            None
        )
        .expect("overpass ranges")
    );
    assert_eq!(provider.cached_len(), 1);

    fs::copy(example(&repo, "Lato-Heavy.ttf"), &latin_dest).expect("replace overpass");
    set_mtime(&latin_dest, 1_600_000_100);
    let changed = catalog.refresh();
    assert_eq!(changed.generation, 2);
    assert_eq!(
        file_paths(&changed.changed),
        vec![latin_dest.to_string_lossy().into_owned()]
    );
    assert!(changed.added.is_empty() && changed.removed.is_empty());
    let lato = &changed.changed[0].faces[0];
    assert_eq!(lato.typographic_family(), "Lato");
    assert_eq!(lato.typographic_style(), "Heavy");
    assert_eq!(lato.weight, Some(800));
    assert_eq!(lato.collection_index, None);

    // The delta invalidates the changed path in the coverage cache; the new
    // lookups read Lato's ranges from the replaced file.
    assert_eq!(provider.invalidate_delta(&changed), 1);
    let after = provider.ranges(lato).expect("Lato coverage");
    assert_eq!(
        after,
        read_coverage_ranges_path(&latin_dest, None).expect("latin ranges")
    );
    assert_eq!(
        after,
        fontist::face_facts::read_coverage_ranges_path(&example(&repo, "Lato-Heavy.ttf"), None)
            .expect("lato ranges")
    );
    assert_ne!(before, after);
    assert_eq!(provider.cached_len(), 1);

    // The snapshot now holds Lato instead of Overpass.
    let entries = catalog.entries();
    assert_eq!(entries.len(), 3);
    assert!(entries
        .iter()
        .any(|face| face.typographic_family() == "Lato"));
    assert!(entries.iter().all(|face| face.family_name != "Overpass"));

    // Removing the collection reports its last-known faces as removed.
    fs::remove_file(&oriya_dest).expect("remove collection");
    let removed = catalog.refresh();
    assert_eq!(removed.generation, 3);
    assert_eq!(
        file_paths(&removed.removed),
        vec![oriya_dest.to_string_lossy().into_owned()]
    );
    assert!(removed.added.is_empty() && removed.changed.is_empty());
    assert_eq!(removed.removed[0].faces.len(), 2);
    assert_eq!(removed.removed[0].faces[1].collection_index, Some(1));
    assert_eq!(catalog.entries().len(), 1);
    assert_eq!(catalog.len(), 1);
}

#[test]
fn unchanged_refresh_reads_nothing_and_returns_an_empty_delta() {
    let Some(repo) = repo_available() else {
        return;
    };
    let dir = TempDir::new("quiet");
    fs::copy(
        example(&repo, "overpass-regular.otf"),
        dir.path.join("overpass.otf"),
    )
    .expect("copy font");
    let mut catalog = FontCatalog::from_dirs([dir.path.clone()]);
    let first = catalog.refresh();
    assert_eq!(first.added.len(), 1);
    let quiet: FontReload = catalog.refresh();
    assert!(quiet.is_empty());
    assert_eq!(quiet.generation, first.generation);
    assert_eq!(catalog.generation(), first.generation);
    assert_eq!(catalog.entries().len(), 1);
}
