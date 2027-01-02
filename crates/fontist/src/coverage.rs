//! Character coverage for the scoped resolution and fallback policy.
//!
//! [`ScopedFonts::fallback_for`](crate::scoped::ScopedFonts::fallback_for) and
//! [`ScopedFonts::replacement_face`](crate::scoped::ScopedFonts::replacement_face)
//! are generic over a [`Coverage`] value supplied by the caller. This module
//! owns the coverage seam:
//!
//! - [`RangeCoverage`] — precomputed sorted inclusive ranges per
//!   `(path, collection_index)` face, built from caller rows or from
//!   [`FaceFacts`] rows.
//! - [`NoCoverage`] — covers nothing (every lookup misses).
//! - `FontisanCoverage` (feature `fontisan-engine`) — the default lazy
//!   provider over fontisan-rs: authoritative per-face ranges from the best
//!   Unicode cmap subtable (format 12 preferred over format 4), read once per
//!   `(path, collection_index)` and cached. A missing file, unreadable face or
//!   out-of-range collection index yields no coverage and never panics.
//!
//! [`ScopedFonts`](crate::scoped::ScopedFonts)'s `fallback_for_auto`,
//! `fallback_for_styled_auto` and `replacement_face_auto` use
//! `FontisanCoverage` when `fontisan-engine` is enabled and [`NoCoverage`]
//! otherwise, so a host without a custom provider need not hand-build
//! coverage
//! ([`ScopedFonts::fallback_for`](crate::scoped::ScopedFonts::fallback_for) and
//! [`ScopedFonts::replacement_face`](crate::scoped::ScopedFonts::replacement_face)
//! stay unchanged for callers that supply their own).
//!
//! Character coverage is a per-face fact (fontisan-rs's side of the split);
//! this module only caches and queries it.

use crate::face_facts::FaceFacts;
use crate::located::LocatedFont;
use std::collections::BTreeMap;

/// Which characters a face covers, supplied by the caller (a fontisan-rs
/// cmap read, or a test table): character coverage is a per-face fact, not
/// policy.
pub trait Coverage {
    /// Whether `face` has a glyph for `c`.
    fn covers(&self, face: &LocatedFont, c: char) -> bool;
}

/// Coverage that covers nothing (every fallback misses).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoCoverage;

impl Coverage for NoCoverage {
    fn covers(&self, _face: &LocatedFont, _c: char) -> bool {
        false
    }
}

/// Inclusive Unicode range coverage (`[start, end]`).
pub type CoverageRanges = Vec<(u32, u32)>;

/// Whether sorted inclusive `ranges` contain `code`.
pub(crate) fn ranges_cover(ranges: &[(u32, u32)], code: u32) -> bool {
    ranges
        .iter()
        .any(|&(start, end)| start <= code && code <= end)
}

/// Coverage from a per-face range table keyed by `(path, collection_index)`.
/// The rows come from the caller's font reader (fontisan-rs), or from
/// [`FaceFacts`] rows through [`RangeCoverage::from_face_facts`] /
/// [`RangeCoverage::from_located_facts`].
#[derive(Clone, Debug, Default)]
pub struct RangeCoverage {
    rows: BTreeMap<(String, Option<i64>), CoverageRanges>,
}

impl RangeCoverage {
    /// Build from `(path, collection_index, ranges)` rows. The first row for a
    /// face wins.
    pub fn new(rows: Vec<(String, Option<i64>, CoverageRanges)>) -> Self {
        let mut map = BTreeMap::new();
        for (path, index, ranges) in rows {
            map.entry((path, index)).or_insert(ranges);
        }
        Self { rows: map }
    }

    /// Build from `(path, collection_index, facts)` rows, taking each face's
    /// [`FaceFacts::coverage_ranges`] (the canonical face-facts document's
    /// best-Unicode-cmap ranges).
    ///
    /// The canonical document caps its ranges at its entry limit
    /// ([`FaceFacts::coverage_ranges_truncated`]); use `FontisanCoverage`
    /// when the full, untruncated cmap ranges are needed.
    pub fn from_face_facts<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = (String, Option<i64>, FaceFacts)>,
    {
        Self::new(
            rows.into_iter()
                .map(|(path, index, facts)| (path, index, facts.coverage_ranges))
                .collect(),
        )
    }

    /// Build from located rows paired with their facts: the row's
    /// `(path, collection_index)` identity keys the facts' coverage ranges.
    pub fn from_located_facts<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = (LocatedFont, FaceFacts)>,
    {
        Self::new(
            rows.into_iter()
                .map(|(face, facts)| {
                    let (path, index) = face.face_id();
                    (path, index, facts.coverage_ranges)
                })
                .collect(),
        )
    }

    /// The ranges of one face, if it has a row.
    pub fn ranges(&self, face: &LocatedFont) -> Option<&[(u32, u32)]> {
        let id = face.face_id();
        self.rows.get(&id).map(Vec::as_slice)
    }

    /// The number of faces in the table.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table has no faces.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl Coverage for RangeCoverage {
    fn covers(&self, face: &LocatedFont, c: char) -> bool {
        self.ranges(face)
            .is_some_and(|ranges| ranges_cover(ranges, c as u32))
    }
}

#[cfg(feature = "fontisan-engine")]
mod fontisan_provider {
    use super::*;
    use crate::face_facts::read_coverage_ranges_path;
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::{Arc, Mutex, MutexGuard};

    type Cache = HashMap<(String, Option<i64>), Option<Arc<CoverageRanges>>>;

    /// Lazy coverage over fontisan-rs's authoritative per-face ranges (the
    /// best Unicode cmap subtable, format 12 preferred over format 4).
    ///
    /// Each `(path, collection_index)` face is read once, on first use, and
    /// cached, including misses: a missing file, corrupt font, face without a
    /// Unicode cmap or out-of-range collection index caches "no coverage" and
    /// never panics. Call [`FontisanCoverage::invalidate`],
    /// [`FontisanCoverage::invalidate_path`] or
    /// [`FontisanCoverage::invalidate_delta`] after a font file changes or is
    /// removed (for example from a [`FontCatalog`](crate::catalog::FontCatalog)
    /// reload delta).
    ///
    /// Clones share the same cache. The provider is `Send + Sync`, so one
    /// instance can be used from several threads.
    #[derive(Clone, Debug, Default)]
    pub struct FontisanCoverage {
        cache: Arc<Mutex<Cache>>,
    }

    impl FontisanCoverage {
        /// An empty provider with its own cache.
        pub fn new() -> Self {
            Self::default()
        }

        fn lock(&self) -> MutexGuard<'_, Cache> {
            self.cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        fn cached(&self, path: &str, collection_index: Option<i64>) -> Option<Arc<CoverageRanges>> {
            let id = (path.to_string(), collection_index);
            {
                let cache = self.lock();
                if let Some(hit) = cache.get(&id) {
                    return hit.clone();
                }
            }
            // A missing file, unreadable face or out-of-range index is None,
            // never an error or a panic.
            let ranges = if path.is_empty() {
                None
            } else {
                read_coverage_ranges_path(Path::new(path), collection_index).map(Arc::new)
            };
            let mut cache = self.lock();
            cache.insert(id, ranges.clone());
            ranges
        }

        /// The face's sorted inclusive ranges, reading and caching them on
        /// first use. `None` when the file or face cannot be read or maps no
        /// codepoint.
        pub fn ranges(&self, face: &LocatedFont) -> Option<CoverageRanges> {
            let (path, index) = face.face_id();
            self.ranges_for(&path, index)
        }

        /// The ranges of the face at `path` and `collection_index` (`None` or
        /// `Some(0)` for a single-face font), reading and caching them on first
        /// use.
        pub fn ranges_for(
            &self,
            path: &str,
            collection_index: Option<i64>,
        ) -> Option<CoverageRanges> {
            self.cached(path, collection_index)
                .map(|ranges| (*ranges).clone())
        }

        /// Forget one face's cached coverage. Returns whether a cache entry
        /// was removed.
        pub fn invalidate(&self, path: &str, collection_index: Option<i64>) -> bool {
            self.lock()
                .remove(&(path.to_string(), collection_index))
                .is_some()
        }

        /// Forget every cached face of `path` (all collection indices).
        /// Returns the number of cache entries removed.
        pub fn invalidate_path(&self, path: &str) -> usize {
            let mut cache = self.lock();
            let before = cache.len();
            cache.retain(|(cached, _), _| cached != path);
            before - cache.len()
        }

        /// Forget every face in `changed` and `removed` of a catalog reload
        /// delta, so later lookups read the files as they are now. Returns the
        /// number of cache entries removed.
        pub fn invalidate_delta(&self, delta: &crate::catalog::FontReload) -> usize {
            let mut cache = self.lock();
            let before = cache.len();
            cache.retain(|(cached, _), _| {
                !delta
                    .changed
                    .iter()
                    .chain(delta.removed.iter())
                    .any(|file| file.path.to_string_lossy() == cached.as_str())
            });
            before - cache.len()
        }

        /// Forget every cached face.
        pub fn clear(&self) {
            self.lock().clear();
        }

        /// The number of faces currently cached, hits and misses alike.
        pub fn cached_len(&self) -> usize {
            self.lock().len()
        }
    }

    impl Coverage for FontisanCoverage {
        fn covers(&self, face: &LocatedFont, c: char) -> bool {
            let (path, index) = face.face_id();
            self.cached(&path, index)
                .is_some_and(|ranges| ranges_cover(&ranges, c as u32))
        }
    }
}

#[cfg(feature = "fontisan-engine")]
pub use fontisan_provider::FontisanCoverage;

#[cfg(test)]
mod tests {
    use super::*;

    fn face(path: &str, index: Option<i64>) -> LocatedFont {
        LocatedFont {
            path: path.to_string(),
            collection_index: index,
            ..LocatedFont::default()
        }
    }

    #[test]
    fn range_coverage_indexes_by_path_and_collection_face() {
        let coverage = RangeCoverage::new(vec![
            ("/fonts/f.ttc".to_string(), Some(0), vec![(0x41, 0x5A)]),
            ("/fonts/f.ttc".to_string(), Some(1), vec![(0x61, 0x7A)]),
            ("/fonts/g.ttf".to_string(), None, vec![(0x4E00, 0x4E2F)]),
        ]);
        assert_eq!(coverage.len(), 3);
        assert!(!coverage.is_empty());
        let first = face("/fonts/f.ttc", Some(0));
        let second = face("/fonts/f.ttc", Some(1));
        let single = face("/fonts/g.ttf", None);
        assert!(coverage.covers(&first, 'A'));
        assert!(!coverage.covers(&first, 'a'));
        assert!(coverage.covers(&second, 'a'));
        assert!(!coverage.covers(&second, 'A'));
        assert!(coverage.covers(&single, '一'));
        assert!(!coverage.covers(&face("/fonts/missing.ttf", None), 'A'));
        assert_eq!(coverage.ranges(&first), Some(&[(0x41, 0x5A)][..]));
    }

    #[test]
    fn duplicate_rows_keep_the_first_face() {
        let coverage = RangeCoverage::new(vec![
            ("/fonts/f.ttf".to_string(), None, vec![(0x41, 0x41)]),
            ("/fonts/f.ttf".to_string(), None, vec![(0x42, 0x42)]),
        ]);
        let f = face("/fonts/f.ttf", None);
        assert!(coverage.covers(&f, 'A'));
        assert!(!coverage.covers(&f, 'B'));
    }

    #[test]
    fn range_coverage_builds_from_face_facts_rows() {
        let facts = FaceFacts {
            coverage_ranges: vec![(0x20, 0x7E), (0x4E00, 0x4E2F)],
            codepoint_count: Some(120),
            ..FaceFacts::default()
        };
        let from_rows = RangeCoverage::from_face_facts(vec![(
            "/fonts/facts.ttf".to_string(),
            None,
            facts.clone(),
        )]);
        let located = LocatedFont {
            path: "/fonts/facts.ttf".to_string(),
            collection_index: None,
            ..LocatedFont::default()
        };
        assert!(from_rows.covers(&located, 'A'));
        assert!(from_rows.covers(&located, '一'));
        assert!(!from_rows.covers(&located, '\u{1F600}'));

        let from_located = RangeCoverage::from_located_facts(vec![(located.clone(), facts)]);
        assert!(from_located.covers(&located, 'A'));
        assert_eq!(
            from_located.ranges(&located),
            Some(&[(0x20, 0x7E), (0x4E00, 0x4E2F)][..])
        );
    }

    #[test]
    fn no_coverage_never_covers() {
        let f = face("/fonts/f.ttf", None);
        assert!(!NoCoverage.covers(&f, 'A'));
        assert!(!NoCoverage.covers(&f, '\0'));
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn fontisan_coverage_caches_missing_faces_without_panicking() {
        let provider = FontisanCoverage::new();
        let missing = face("/nonexistent/fontist-rs/provider/missing.ttf", None);
        assert!(!provider.covers(&missing, 'A'));
        assert_eq!(provider.cached_len(), 1);
        // A cached miss does not read the file system again.
        assert!(!provider.covers(&missing, 'Z'));
        assert_eq!(provider.cached_len(), 1);
        assert_eq!(provider.ranges(&missing), None);
        // An empty path (the synthetic last-resort face) is a miss, not a panic.
        let synthetic = LocatedFont::default();
        assert!(!provider.covers(&synthetic, 'A'));
        assert_eq!(provider.cached_len(), 2);
        // Invalid collection indices are misses too.
        assert_eq!(
            provider.ranges_for("/nonexistent/fontist-rs/provider/missing.ttf", Some(-1)),
            None
        );
        assert_eq!(
            provider.ranges_for("/nonexistent/fontist-rs/provider/missing.ttf", Some(99)),
            None
        );
        assert_eq!(provider.cached_len(), 4);

        // A shared clone sees the same cache; invalidation drops entries.
        let clone = provider.clone();
        assert_eq!(clone.cached_len(), provider.cached_len());
        assert!(provider.invalidate(&missing.path, None));
        assert!(!provider.invalidate(&missing.path, None));
        assert_eq!(clone.cached_len(), provider.cached_len());
        // Every collection index of the path goes too.
        assert_eq!(provider.invalidate_path(&missing.path), 2);
        assert_eq!(provider.cached_len(), 1);
        provider.clear();
        assert_eq!(provider.cached_len(), 0);
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn invalidate_delta_drops_changed_and_removed_paths() {
        use crate::catalog::{FileStamp, FontFile, FontReload};
        let provider = FontisanCoverage::new();
        for (path, index) in [
            ("/fonts/a.ttf", None),
            ("/fonts/b.ttc", Some(0)),
            ("/fonts/b.ttc", Some(1)),
            ("/fonts/c.ttf", None),
        ] {
            assert_eq!(provider.ranges_for(path, index), None);
        }
        assert_eq!(provider.cached_len(), 4);
        let stamp = FileStamp {
            len: 0,
            modified: None,
        };
        let delta = FontReload {
            generation: 1,
            added: Vec::new(),
            changed: vec![FontFile {
                path: "/fonts/a.ttf".into(),
                stamp,
                faces: Vec::new(),
            }],
            removed: vec![FontFile {
                path: "/fonts/b.ttc".into(),
                stamp,
                faces: Vec::new(),
            }],
        };
        assert_eq!(provider.invalidate_delta(&delta), 3);
        assert_eq!(provider.cached_len(), 1);
        // The untouched face stays cached.
        assert!(provider.invalidate("/fonts/c.ttf", None));
        assert_eq!(provider.cached_len(), 0);
    }

    #[cfg(feature = "fontisan-engine")]
    #[test]
    fn provider_and_range_coverage_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<FontisanCoverage>();
        assert_send_sync::<RangeCoverage>();
        assert_send_sync::<NoCoverage>();
    }
}
