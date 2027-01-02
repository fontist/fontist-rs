//! Discovered-font catalog and incremental reload over directories and files.
//!
//! [`env`](crate::env) and [`fontconfig`](crate::fontconfig) work out where a
//! platform keeps its fonts; [`platform`](crate::platform) lists what the
//! platform font service has available. This module is the host-independent
//! discovery/reload seam over those sources: a [`FontCatalog`] scans its
//! directories and explicit files (including platform-listed files when
//! asked), reads the located faces of every font file it finds, records each
//! file's [`FileStamp`] (byte length and modification time), and on
//! [`FontCatalog::refresh`] returns a [`FontReload`] delta of added, changed
//! and removed files without restarting the process.
//!
//! Existing discovery callers are unchanged: folder discovery stays the
//! default and cross-platform, platform listing is opt-in
//! ([`FontCatalog::with_platform_listing`] or
//! [`crate::platform::list_fonts`]), and no global state is kept. A catalog
//! is `Send + Sync`; sharing one between threads is the host's choice (for
//! example an `Arc<Mutex<FontCatalog>>`), with `refresh(&mut self)` taking
//! unique access.
//!
//! With `fontisan-engine` each file yields one [`LocatedFont`] row per face
//! (collections carry `collection_index: Some(0)`, `Some(1)`, ...; a
//! single-face file carries `None`) with its face traits. Without the
//! feature (the wasm and kernel-only builds) each file yields one path-only
//! row and the host supplies the per-face facts. The [`LocatedFont`] wire
//! shape is index-format-v5 compatible and is not changed here.
//!
//! A document's own font folder is host policy: Fontist does not impose a
//! file-count or size cap on it. A host that confines document fonts applies
//! its own caps and passes the admitted files or folder as explicit sources.
//!
//! Adapted in spirit from DesignCraft's `FontDb::reload_fonts` and
//! `scan_font_dirs` (storytold/designcraft main `f141dd47`,
//! `crates/fonts/src/fontdb/system.rs`; MIT OR Apache-2.0, Copyright (c) 2026
//! ArtCraft Team and the DesignCraft contributors), with file-level
//! added/changed/removed deltas over Fontist's located rows.

use crate::located::LocatedFont;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The font-file extensions a directory scan accepts, in any case (the same
/// set as the DesignCraft/craft-font-catalog scan).
pub const FONT_FILE_EXTENSIONS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];

/// Whether `path` has a font-file extension (`.ttf`, `.otf`, `.ttc`, `.otc`,
/// in any case).
pub fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            FONT_FILE_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// A font file's change stamp: its byte length and modification time.
///
/// A change in either tells [`FontCatalog::refresh`] to re-read the file.
/// Explicit files may omit a font extension (font services name their files
/// as they like); the stamp does not depend on the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    /// File length in bytes.
    pub len: u64,
    /// Last modification time, when the file system reports one.
    pub modified: Option<SystemTime>,
}

impl FileStamp {
    /// The current stamp of `path`, or `None` when it is not a readable
    /// regular file.
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

/// A discovered font file: its path, stamp and located faces.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFile {
    /// The path as discovered (under a scanned directory, as an explicit
    /// source, or as the platform listed it).
    pub path: PathBuf,
    /// The file's length and modification time when its faces were read.
    pub stamp: FileStamp,
    /// The faces read from the file. With `fontisan-engine` this is one row
    /// per readable face; without it, one path-only row. Empty when a file
    /// with a font extension cannot be parsed.
    pub faces: Vec<LocatedFont>,
}

/// What one [`FontCatalog::refresh`] changed: the new snapshot delta.
///
/// The generation increments only when the delta is non-empty, so an empty
/// delta means the snapshot is unchanged. Every list is deterministically
/// ordered: added and changed in source order then path order, removed in
/// their previous source order then path order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontReload {
    /// Snapshot generation after this refresh.
    pub generation: u64,
    /// Files that appeared since the previous refresh, with their new faces.
    pub added: Vec<FontFile>,
    /// Files whose stamp or discovered path changed, with their new faces
    /// re-read.
    pub changed: Vec<FontFile>,
    /// Files that disappeared or became unreadable, with their last-known
    /// faces.
    pub removed: Vec<FontFile>,
}

impl FontReload {
    /// Whether nothing was added, changed or removed.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

#[derive(Clone, Debug)]
struct Discovered {
    key: PathBuf,
    path: PathBuf,
    stamp: FileStamp,
}

#[derive(Clone, Debug)]
struct TrackedFile {
    /// Position in source order (directories in the order added, each
    /// directory's files sorted; then explicit files; then platform files).
    rank: usize,
    file: FontFile,
}

/// A font catalog over configured directories and explicit files, with
/// file-stamp based incremental reload.
///
/// The first [`refresh`](Self::refresh) reports every discovered file as
/// added; later refreshes report only the files that appeared, changed or
/// disappeared. Sources are rescanned on every refresh, so directories that
/// were missing when configured are picked up when they appear.
///
/// Deterministic ordering: directories are scanned in the order added (each
/// directory's font files sorted by path), then explicit files in the order
/// added, then, when enabled, the platform's listed files (sorted). A file
/// reachable through more than one source is tracked once at its first
/// occurrence. [`entries`](Self::entries) returns rows in that source order,
/// with collection faces in collection-index order.
#[derive(Clone, Debug, Default)]
pub struct FontCatalog {
    dirs: Vec<PathBuf>,
    files: Vec<PathBuf>,
    platform: bool,
    tracked: BTreeMap<PathBuf, TrackedFile>,
    generation: u64,
}

impl FontCatalog {
    /// An empty catalog; add sources with the builder or mutator methods.
    pub fn new() -> Self {
        Self::default()
    }

    /// A catalog scanning `dirs` (in order; only `.ttf`, `.otf`, `.ttc` and
    /// `.otc` files are picked up from directories).
    pub fn from_dirs<I, P>(dirs: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        let mut catalog = Self::new();
        for dir in dirs {
            catalog.add_dir(dir);
        }
        catalog
    }

    /// A catalog scanning the platform font folders for `env`
    /// ([`crate::env::font_dirs`]); Office folders stay opt-in through
    /// [`add_dir`](Self::add_dir).
    pub fn from_env(env: &crate::env::FontEnv) -> Self {
        Self::from_dirs(crate::env::font_dirs(env))
    }

    /// Add a directory to scan recursively (without repeats). Missing
    /// directories are kept: they are scanned again on each refresh, so
    /// fonts installed into a folder that did not exist yet are found.
    pub fn add_dir(&mut self, dir: impl Into<PathBuf>) -> &mut Self {
        let dir = dir.into();
        if !self.dirs.contains(&dir) {
            self.dirs.push(dir);
        }
        self
    }

    /// Add an explicit font file (without repeats), which may have any
    /// extension: font services name their files as they like, and
    /// [`crate::platform`] sources are files too. The file must exist for a
    /// refresh to track it.
    pub fn add_file(&mut self, file: impl Into<PathBuf>) -> &mut Self {
        let file = file.into();
        if !self.files.contains(&file) {
            self.files.push(file);
        }
        self
    }

    /// Include the files the platform's font service lists when the
    /// `platform-macos` / `platform-windows` feature applies to the target
    /// ([`crate::platform::list_files`]); the list is asked for again on every
    /// refresh. A no-op on targets without a native listing source.
    pub fn set_platform_listing(&mut self, enabled: bool) -> &mut Self {
        self.platform = enabled;
        self
    }

    /// Builder form of [`set_platform_listing`](Self::set_platform_listing).
    pub fn with_platform_listing(mut self) -> Self {
        self.platform = true;
        self
    }

    /// The configured scan directories, in order.
    pub fn source_dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// The configured explicit files, in order.
    pub fn source_files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Whether platform-listed files are included on refresh.
    pub fn uses_platform_listing(&self) -> bool {
        self.platform
    }

    /// The snapshot generation: incremented each time a refresh changes the
    /// snapshot.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The number of tracked font files.
    pub fn len(&self) -> usize {
        self.tracked.len()
    }

    /// Whether no font file is tracked.
    pub fn is_empty(&self) -> bool {
        self.tracked.is_empty()
    }

    /// The tracked files in deterministic source order.
    pub fn files(&self) -> Vec<&FontFile> {
        let mut files: Vec<&TrackedFile> = self.tracked.values().collect();
        files.sort_by(|a, b| {
            a.rank
                .cmp(&b.rank)
                .then_with(|| a.file.path.cmp(&b.file.path))
        });
        files.into_iter().map(|tracked| &tracked.file).collect()
    }

    /// The located rows of every tracked file in deterministic source order,
    /// ready for [`ScopedFonts`](crate::scoped::ScopedFonts).
    pub fn entries(&self) -> Vec<LocatedFont> {
        self.files()
            .into_iter()
            .flat_map(|file| file.faces.iter().cloned())
            .collect()
    }

    /// The stamp of the tracked file at `path`, if it is tracked.
    pub fn stamp(&self, path: &Path) -> Option<FileStamp> {
        self.tracked
            .get(&file_key(path))
            .map(|tracked| tracked.file.stamp)
    }

    /// Rescan every source and return the delta since the previous refresh:
    /// added, changed and removed files. Unchanged files keep the faces read
    /// before and are not re-read. Missing or unreadable folders and files
    /// are skipped (and tracked files that vanished are reported as removed);
    /// a refresh never panics.
    pub fn refresh(&mut self) -> FontReload {
        let discovered = self.discover();
        let mut next: BTreeMap<PathBuf, TrackedFile> = BTreeMap::new();
        let mut added: Vec<(usize, FontFile)> = Vec::new();
        let mut changed: Vec<(usize, FontFile)> = Vec::new();

        for (rank, found) in discovered.into_iter().enumerate() {
            if let Some(old) = self.tracked.remove(&found.key) {
                if old.file.stamp == found.stamp && old.file.path == found.path {
                    // Unchanged: keep the faces already read.
                    next.insert(
                        found.key,
                        TrackedFile {
                            rank,
                            file: old.file,
                        },
                    );
                    continue;
                }
                let file = FontFile {
                    path: found.path.clone(),
                    stamp: found.stamp,
                    faces: read_faces(&found.path),
                };
                changed.push((rank, file.clone()));
                next.insert(found.key, TrackedFile { rank, file });
                continue;
            }
            let file = FontFile {
                path: found.path.clone(),
                stamp: found.stamp,
                faces: read_faces(&found.path),
            };
            added.push((rank, file.clone()));
            next.insert(found.key, TrackedFile { rank, file });
        }

        // Whatever was not rediscovered is gone.
        let mut removed: Vec<(usize, FontFile)> = self
            .tracked
            .values()
            .map(|tracked| (tracked.rank, tracked.file.clone()))
            .collect();
        removed.sort_by(|(rank_a, file_a), (rank_b, file_b)| {
            rank_a
                .cmp(rank_b)
                .then_with(|| file_a.path.cmp(&file_b.path))
        });
        self.tracked = next;

        let added: Vec<FontFile> = added.into_iter().map(|(_, file)| file).collect();
        let changed: Vec<FontFile> = changed.into_iter().map(|(_, file)| file).collect();
        let removed: Vec<FontFile> = removed.into_iter().map(|(_, file)| file).collect();
        if !added.is_empty() || !changed.is_empty() || !removed.is_empty() {
            self.generation = self.generation.wrapping_add(1);
        }
        FontReload {
            generation: self.generation,
            added,
            changed,
            removed,
        }
    }

    /// The files currently discoverable from the configured sources, in
    /// source order and deduplicated by file identity.
    fn discover(&self) -> Vec<Discovered> {
        let mut seen_files: HashSet<PathBuf> = HashSet::new();
        let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
        let mut found: Vec<Discovered> = Vec::new();

        for dir in &self.dirs {
            let mut files = Vec::new();
            collect_dir(dir, true, &mut seen_dirs, &mut files);
            files.sort();
            for path in files {
                push_discovered(&path, &mut seen_files, &mut found);
            }
        }
        for path in &self.files {
            push_discovered(path, &mut seen_files, &mut found);
        }
        if self.platform {
            for path in crate::platform::list_files() {
                push_discovered(&path, &mut seen_files, &mut found);
            }
        }
        found
    }
}

fn push_discovered(path: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<Discovered>) {
    let Some(stamp) = FileStamp::of(path) else {
        return;
    };
    let key = file_key(path);
    if !seen.insert(key.clone()) {
        return;
    }
    out.push(Discovered {
        key,
        path: path.to_path_buf(),
        stamp,
    });
}

/// Recursively collect the font files under `dir`, skipping a top-level
/// `.staging` folder (an in-progress font store install, not an installed
/// font) and looping links (each folder is listed once).
fn collect_dir(dir: &Path, top: bool, seen_dirs: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    if !seen_dirs.insert(path_key(dir)) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    children.sort();
    for path in children {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if top && path.file_name().is_some_and(|name| name == ".staging") {
                continue;
            }
            collect_dir(&path, false, seen_dirs, out);
        } else if meta.is_file() && is_font_file(&path) {
            out.push(path);
        }
    }
}

/// A file's identity for deduplication: its canonical path (case-folded on
/// Windows, where paths compare ignoring case). Falls back to the path as
/// given when canonicalization fails.
fn file_key(path: &Path) -> PathBuf {
    path_key(path)
}

fn path_key(path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    let canonical = PathBuf::from(canonical.to_string_lossy().to_lowercase());
    canonical
}

#[cfg(feature = "fontisan-engine")]
fn read_faces(path: &Path) -> Vec<LocatedFont> {
    crate::face_facts::read_located_file(path)
}

#[cfg(not(feature = "fontisan-engine"))]
fn read_faces(path: &Path) -> Vec<LocatedFont> {
    vec![LocatedFont {
        path: path.to_string_lossy().into_owned(),
        ..LocatedFont::default()
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "fontist-rs-catalog-{}-{label}-{n}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test dir");
            Self { path }
        }

        fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(&path, bytes).expect("write test file");
            path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn paths(files: &[FontFile]) -> Vec<String> {
        files
            .iter()
            .map(|file| file.path.to_string_lossy().into_owned())
            .collect()
    }

    fn set_mtime(path: &Path, secs: u64) {
        let file = fs::File::options()
            .write(true)
            .open(path)
            .expect("open for mtime");
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .expect("set mtime");
    }

    #[test]
    fn refresh_reports_added_changed_removed_entries() {
        let dir = TestDir::new("delta");
        let a = dir.write("a.ttf", b"a");
        let b = dir.write("nested/b.otf", b"b");
        dir.write("notes.txt", b"ignored");
        dir.write(".staging/x.ttf", b"staged");
        let catalog = FontCatalog::from_dirs([dir.path.clone()]);
        let mut catalog = catalog;

        let first = catalog.refresh();
        assert_eq!(first.generation, 1);
        assert_eq!(catalog.generation(), 1);
        assert_eq!(
            paths(&first.added),
            vec![
                a.to_string_lossy().into_owned(),
                b.to_string_lossy().into_owned()
            ]
        );
        assert!(first.changed.is_empty());
        assert!(first.removed.is_empty());
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog.files().len(), 2);
        assert_eq!(catalog.files()[0].stamp.len, 1);
        assert_eq!(catalog.stamp(&a).map(|stamp| stamp.len), Some(1));
        assert!(catalog.stamp(&dir.path.join("notes.txt")).is_none());

        // Nothing changed: empty delta, same generation.
        let quiet = catalog.refresh();
        assert!(quiet.is_empty());
        assert_eq!(quiet.generation, 1);
        assert_eq!(catalog.generation(), 1);

        // A new file is added; ordering is by directory then path.
        let c = dir.write("c.otc", b"c");
        let added = catalog.refresh();
        assert_eq!(added.generation, 2);
        assert_eq!(paths(&added.added), vec![c.to_string_lossy().into_owned()]);
        assert!(added.changed.is_empty() && added.removed.is_empty());

        // A size change is a changed file.
        fs::write(&a, b"a-longer").expect("grow file");
        let changed = catalog.refresh();
        assert_eq!(changed.generation, 3);
        assert_eq!(
            paths(&changed.changed),
            vec![a.to_string_lossy().into_owned()]
        );
        assert_eq!(changed.changed[0].stamp.len, 8);
        assert!(changed.added.is_empty() && changed.removed.is_empty());

        // A modification-time change with the same size is a changed file too.
        let before = catalog.stamp(&b).expect("b tracked");
        set_mtime(&b, 1_700_000_000);
        let mtime_changed = catalog.refresh();
        assert_eq!(mtime_changed.generation, 4);
        assert_eq!(
            paths(&mtime_changed.changed),
            vec![b.to_string_lossy().into_owned()]
        );
        assert_ne!(mtime_changed.changed[0].stamp, before);

        // Removing a file is reported as removed with its last-known faces.
        fs::remove_file(&c).expect("remove c");
        let removed = catalog.refresh();
        assert_eq!(removed.generation, 5);
        assert_eq!(
            paths(&removed.removed),
            vec![c.to_string_lossy().into_owned()]
        );
        assert!(removed.added.is_empty() && removed.changed.is_empty());
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog.generation(), 5);
    }

    #[test]
    fn explicit_files_and_missing_directories_are_handled() {
        let dir = TestDir::new("explicit");
        let listed = dir.write("service/private-font", b"font-bytes");
        let mut catalog = FontCatalog::new();
        catalog.add_dir(dir.path.join("not-yet"));
        catalog.add_file(&listed);
        catalog.add_file(&listed);

        let first = catalog.refresh();
        assert_eq!(first.generation, 1);
        assert_eq!(
            paths(&first.added),
            vec![listed.to_string_lossy().into_owned()]
        );
        assert_eq!(catalog.source_files().len(), 1);

        // A folder that appears later is picked up on the next refresh.
        let later = dir.write("not-yet/later.ttf", b"later");
        let next = catalog.refresh();
        assert_eq!(next.generation, 2);
        assert_eq!(
            paths(&next.added),
            vec![later.to_string_lossy().into_owned()]
        );

        // Explicit files are deduplicated against scanned directories: the
        // directory occurrence (added first) keeps its position.
        let mut both = FontCatalog::from_dirs([dir.path.clone()]);
        both.add_file(&later);
        let first = both.refresh();
        assert_eq!(
            paths(&first.added),
            vec![later.to_string_lossy().into_owned()]
        );

        // A directory disappearing reports all its files as removed.
        fs::remove_dir_all(dir.path.join("not-yet")).expect("remove dir");
        let gone = catalog.refresh();
        assert_eq!(
            paths(&gone.removed),
            vec![later.to_string_lossy().into_owned()]
        );
        assert_eq!(catalog.len(), 1);
    }

    #[test]
    fn refresh_postpones_reading_files_until_they_change() {
        let dir = TestDir::new("stamps");
        let a = dir.write("a.ttf", b"one");
        let mut catalog = FontCatalog::from_dirs([dir.path.clone()]);
        assert_eq!(catalog.refresh().added.len(), 1);

        // Stamp is captured at discovery; a same-size rewrite with a new
        // mtime reloads the file on the next refresh.
        let stamp = catalog.stamp(&a).expect("tracked");
        set_mtime(&a, 1_600_000_000);
        let reload = catalog.refresh();
        assert_eq!(reload.changed.len(), 1);
        assert_ne!(reload.changed[0].stamp, stamp);
        assert_eq!(reload.changed[0].stamp.len, 3);

        // The next refresh reads nothing new.
        assert!(catalog.refresh().is_empty());
    }

    #[test]
    fn font_file_extensions_are_case_insensitive() {
        assert!(is_font_file(Path::new("/fonts/A.TTF")));
        assert!(is_font_file(Path::new("/fonts/a.otf")));
        assert!(is_font_file(Path::new("/fonts/a.ttc")));
        assert!(is_font_file(Path::new("/fonts/a.OTC")));
        assert!(!is_font_file(Path::new("/fonts/a.pfb")));
        assert!(!is_font_file(Path::new("/fonts/a")));
    }

    #[test]
    fn catalog_is_send_and_sync_and_can_move_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<FontCatalog>();
        assert_send_sync::<FontReload>();
        assert_send_sync::<FontFile>();

        let dir = TestDir::new("thread");
        dir.write("a.ttf", b"a");
        let mut catalog = FontCatalog::from_dirs([dir.path.clone()]);
        let handle = std::thread::spawn(move || {
            let delta = catalog.refresh();
            let entries = catalog.entries();
            (delta, entries, catalog.generation())
        });
        let (delta, _entries, generation) = handle.join().expect("refresh thread");
        assert_eq!(delta.added.len(), 1);
        assert_eq!(generation, 1);
    }
}
