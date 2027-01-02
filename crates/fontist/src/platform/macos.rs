//! macOS CoreText font listing: the fonts CoreText's font manager has
//! available, including fonts registered from folders outside the font
//! folders (Adobe Fonts, RightFont and other font services).
//!
//! Mirrors DesignCraft's `mac_fonts.rs` / `FontDb` scan (storytold/designcraft
//! main `f141dd47`): the available font collection
//! (`CTFontCollectionCreateFromAvailableFonts`) and its matching descriptors
//! give each face's URL, family, style and PostScript name;
//! `CTFontManagerCopyAvailableFontURLs` lists the files CoreText has available
//! and adds URL-only rows for any file the descriptor pass did not represent.

use super::{sort_located_rows, LocatedFont};
use objc2_core_foundation::{CFString, CFType, CFURLPathStyle, CFURL};
use objc2_core_text::{
    kCTFontDisplayNameAttribute, kCTFontFamilyNameAttribute, kCTFontNameAttribute,
    kCTFontStyleNameAttribute, kCTFontURLAttribute, CTFontCollection, CTFontDescriptor,
    CTFontManagerCopyAvailableFontURLs,
};
use std::collections::HashSet;
use std::panic::catch_unwind;
use std::path::PathBuf;

/// The most descriptors and URLs taken from CoreText (a system has a few
/// thousand faces).
const MAX_FONTS: usize = 1 << 16;

/// The fonts CoreText lists as available now, one row per listed face (URL-only
/// rows for available files without a descriptor). Deterministically sorted.
/// A CoreText failure yields an empty list rather than a panic.
pub fn list_fonts() -> Vec<LocatedFont> {
    catch_unwind(collect_available_fonts).unwrap_or_default()
}

fn collect_available_fonts() -> Vec<LocatedFont> {
    let mut rows: Vec<LocatedFont> = Vec::new();
    let mut represented: HashSet<PathBuf> = HashSet::new();

    // SAFETY: CoreText owns the returned objects; each attribute is cast to
    // the type CoreText documents for it before use. The whole pass runs under
    // `catch_unwind`, so an unexpected attribute type cannot take the caller
    // down.
    unsafe {
        let collection = CTFontCollection::from_available_fonts(None);
        if let Some(descriptors) = collection.matching_font_descriptors() {
            // CoreText arrays are untyped; every element is a CoreFoundation
            // object (`CFType`), downcast before use.
            let descriptors = descriptors.cast_unchecked::<CFType>();
            for descriptor in descriptors.iter().take(MAX_FONTS) {
                let Ok(descriptor) = descriptor.downcast::<CTFontDescriptor>() else {
                    continue;
                };
                let Some(path) = descriptor_path(&descriptor) else {
                    continue;
                };
                let family =
                    descriptor_string(&descriptor, kCTFontFamilyNameAttribute).unwrap_or_default();
                let style =
                    descriptor_string(&descriptor, kCTFontStyleNameAttribute).unwrap_or_default();
                let postscript = descriptor_string(&descriptor, kCTFontNameAttribute);
                let display = descriptor_string(&descriptor, kCTFontDisplayNameAttribute);
                let full_name = display.unwrap_or_else(|| join_names(&family, &style));
                represented.insert(path.clone());
                rows.push(LocatedFont {
                    path: path.to_string_lossy().into_owned(),
                    full_name,
                    family_name: family,
                    style_type: if style.is_empty() {
                        "Regular".to_string()
                    } else {
                        style
                    },
                    postscript_name: postscript,
                    ..LocatedFont::default()
                });
            }
        }

        // CoreText also lists available font files as URLs; keep any file the
        // descriptor pass did not represent (for example a font without a
        // matching descriptor).
        let urls = CTFontManagerCopyAvailableFontURLs();
        let urls = urls.cast_unchecked::<CFType>();
        for url in urls.iter().take(MAX_FONTS) {
            let Ok(url) = url.downcast::<CFURL>() else {
                continue;
            };
            let Some(path) = url_path(&url) else {
                continue;
            };
            if path.as_os_str().is_empty() || !represented.insert(path.clone()) {
                continue;
            }
            rows.push(LocatedFont {
                path: path.to_string_lossy().into_owned(),
                ..LocatedFont::default()
            });
        }
    }

    sort_located_rows(&mut rows);
    rows
}

fn join_names(family: &str, style: &str) -> String {
    match (family.is_empty(), style.is_empty()) {
        (true, _) => style.to_string(),
        (false, true) => family.to_string(),
        (false, false) => format!("{family} {style}"),
    }
}

unsafe fn descriptor_path(descriptor: &CTFontDescriptor) -> Option<PathBuf> {
    let value = descriptor.attribute(kCTFontURLAttribute)?;
    let url = value.downcast::<CFURL>().ok()?;
    url_path(&url)
}

unsafe fn descriptor_string(descriptor: &CTFontDescriptor, key: &CFString) -> Option<String> {
    let value = descriptor.attribute(key)?;
    let string = value.downcast::<CFString>().ok()?;
    let text = string.to_string();
    (!text.is_empty()).then_some(text)
}

fn url_path(url: &CFURL) -> Option<PathBuf> {
    if let Some(path) = url.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle) {
        let path = path.to_string();
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }
    url.to_file_path()
}
