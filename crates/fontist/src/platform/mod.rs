//! Optional platform font-listing sources, opt-in behind feature flags.
//!
//! Folder discovery ([`crate::env::font_dirs`], [`crate::fontconfig`],
//! [`crate::catalog`]) stays the default and cross-platform. Platform listing
//! adds the fonts the platform's font service itself has available, which
//! includes fonts registered from folders outside the platform font folders
//! (Adobe Fonts, RightFont, per-user installs and font services):
//!
//! - **macOS** (`platform-macos`, target `macos`): CoreText's available font
//!   collection (`CTFontCollectionCreateFromAvailableFonts` and its matching
//!   font descriptors, carrying URL, family, style and PostScript name) and
//!   `CTFontManagerCopyAvailableFontURLs` for URL-only entries.
//! - **Windows** (`platform-windows`, target `windows`): DirectWrite's system
//!   font collection (family, face, PostScript name, weight, slant, file and
//!   collection face index), the files GDI has loaded through DirectWrite's
//!   GDI interop (`IDWriteGdiInterop::CreateFontFaceFromHdc`, for fonts a
//!   font service loaded without DirectWrite's collection listing them), and
//!   the machine and per-user font registry keys as a file fallback.
//!
//! Every source returns [`LocatedFont`] rows with `path`, `collection_index`
//! (where the platform exposes it), family/style names and the face facts the
//! platform exposes (PostScript name, weight, italic). Folder-based facts
//! (full face-facts traits, coverage) are read through
//! [`crate::face_facts`] or the [`FontCatalog`](crate::catalog::FontCatalog);
//! CoreText rows have no collection index and Windows rows carry the
//! DirectWrite face index.
//!
//! On other targets, or without the feature, [`is_available`] is false and
//! [`list_fonts`] / [`list_files`] return empty; no platform binding is pulled
//! in. The bindings are pure Rust (`objc2-core-text` / `objc2-core-foundation`
//! and `windows` / `windows-registry`): no C build scripts, no compiled C.
//!
//! Adapted from DesignCraft (`storytold/designcraft` main `f141dd47`,
//! `crates/fonts/src/mac_fonts.rs`, `crates/fonts/src/fontdb/system.rs`) and
//! craft-libs (`storytold/craft-libs` rev
//! `80903f65e3bde87b7fceca75753fa21a24e124ee`,
//! `crates/font-catalog/src/system.rs`, `crates/font-os-windows/src/gdi.rs`);
//! MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the contributors.

use crate::located::LocatedFont;
use std::path::PathBuf;

#[cfg(all(feature = "platform-macos", target_os = "macos"))]
mod macos;
#[cfg(all(feature = "platform-windows", target_os = "windows"))]
mod windows;

/// Whether this build includes a native platform font-listing source for the
/// target it was compiled for.
pub const fn is_available() -> bool {
    (cfg!(feature = "platform-macos") && cfg!(target_os = "macos"))
        || (cfg!(feature = "platform-windows") && cfg!(target_os = "windows"))
}

/// The fonts the platform's font service lists right now, as located rows,
/// deterministically sorted and deduplicated.
///
/// Returns empty when the target/feature has no native listing source.
pub fn list_fonts() -> Vec<LocatedFont> {
    #[cfg(all(feature = "platform-macos", target_os = "macos"))]
    {
        macos::list_fonts()
    }
    #[cfg(all(feature = "platform-windows", target_os = "windows"))]
    {
        windows::list_fonts()
    }
    #[cfg(not(any(
        all(feature = "platform-macos", target_os = "macos"),
        all(feature = "platform-windows", target_os = "windows")
    )))]
    {
        Vec::new()
    }
}

/// The sorted, deduplicated file paths of [`list_fonts`].
pub fn list_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = list_fonts()
        .into_iter()
        .filter(|face| !face.path.is_empty())
        .map(|face| PathBuf::from(face.path))
        .collect();
    files.sort();
    files.dedup();
    files
}

/// Sort rows deterministically by path, collection face, family, style, full
/// name and PostScript name, then drop exact duplicates.
#[cfg_attr(
    not(any(
        all(feature = "platform-macos", target_os = "macos"),
        all(feature = "platform-windows", target_os = "windows")
    )),
    allow(dead_code)
)]
pub(crate) fn sort_located_rows(rows: &mut Vec<LocatedFont>) {
    let key = |face: &LocatedFont| {
        (
            face.path.clone(),
            face.collection_index,
            face.family_name.clone(),
            face.style_type.clone(),
            face.full_name.clone(),
            face.postscript_name.clone().unwrap_or_default(),
        )
    };
    rows.sort_by_key(key);
    rows.dedup();
}

/// A Windows font-registry value name without its resource suffix:
/// `"Arial Bold (TrueType)"` becomes `"Arial Bold"`. Other names are returned
/// trimmed.
#[cfg_attr(
    not(any(test, all(feature = "platform-windows", target_os = "windows"))),
    allow(dead_code)
)]
pub(crate) fn registry_display_name(name: &str) -> &str {
    const SUFFIXES: [&str; 6] = [
        "truetype", "opentype", "all res", "type 1", "bitmap", "vector",
    ];
    let trimmed = name.trim();
    if let Some(open) = trimmed.rfind(" (") {
        if trimmed.ends_with(')') {
            let inner = trimmed[open + 2..trimmed.len() - 1].trim();
            if SUFFIXES
                .iter()
                .any(|suffix| inner.eq_ignore_ascii_case(suffix))
            {
                return trimmed[..open].trim_end();
            }
        }
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_names_drop_the_font_resource_suffix() {
        assert_eq!(registry_display_name("Arial (TrueType)"), "Arial");
        assert_eq!(registry_display_name("Arial Bold (TrueType)"), "Arial Bold");
        assert_eq!(
            registry_display_name("Yu Gothic Regular (OpenType)"),
            "Yu Gothic Regular"
        );
        assert_eq!(registry_display_name("MS Gothic (All Res)"), "MS Gothic");
        assert_eq!(registry_display_name("  Batang  "), "Batang");
        assert_eq!(registry_display_name("Font (Custom)"), "Font (Custom)");
        assert_eq!(registry_display_name(""), "");
    }

    #[test]
    fn target_without_a_platform_feature_lists_nothing() {
        if cfg!(all(feature = "platform-macos", target_os = "macos"))
            || cfg!(all(feature = "platform-windows", target_os = "windows"))
        {
            return;
        }
        assert!(!is_available());
        assert!(list_fonts().is_empty());
        assert!(list_files().is_empty());
    }

    #[cfg(all(feature = "platform-windows", target_os = "windows"))]
    #[test]
    fn directwrite_gdi_and_registry_list_installed_fonts() {
        assert!(is_available());
        let rows = list_fonts();
        assert!(!rows.is_empty(), "Windows lists installed fonts");
        assert!(rows
            .iter()
            .all(|face| std::path::Path::new(&face.path).is_absolute()));
        assert!(rows
            .iter()
            .any(|face| std::path::Path::new(&face.path).is_file()));
        assert!(rows
            .iter()
            .any(|face| !face.family_name.is_empty() && !face.style_type.is_empty()));
        assert_eq!(rows, list_fonts());

        let files = list_files();
        assert!(!files.is_empty());
        assert!(files.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(files.iter().all(|path| rows
            .iter()
            .any(|face| std::path::Path::new(&face.path) == path)));
    }

    #[cfg(all(feature = "platform-macos", target_os = "macos"))]
    #[test]
    fn coretext_lists_installed_fonts_as_located_rows() {
        assert!(is_available());
        let rows = list_fonts();
        if rows.is_empty() {
            eprintln!("CoreText listed no fonts; skipping row checks");
            return;
        }
        // Every row has an absolute file path; the system has real font files.
        assert!(rows
            .iter()
            .all(|face| std::path::Path::new(&face.path).is_absolute()));
        assert!(rows
            .iter()
            .any(|face| std::path::Path::new(&face.path).is_file()));
        // Descriptor rows carry names; URL-only fallbacks may not.
        assert!(rows
            .iter()
            .any(|face| !face.family_name.is_empty() && !face.style_type.is_empty()));
        assert!(rows.iter().any(|face| face.postscript_name.is_some()));

        // The listing is deterministic and the file list is a sorted subset.
        assert_eq!(rows, list_fonts());
        let files = list_files();
        assert!(!files.is_empty());
        assert!(files.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(files.iter().all(|path| rows
            .iter()
            .any(|face| std::path::Path::new(&face.path) == path)));
    }
}
