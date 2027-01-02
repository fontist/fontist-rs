//! Windows font listing: DirectWrite's system font collection, the files GDI
//! has loaded (through DirectWrite's GDI interop), and the machine and
//! per-user font registry keys.
//!
//! Mirrors DesignCraft's `FontDb` scan and craft-libs' `font-os-windows`
//! (`storytold/craft-libs` rev
//! `80903f65e3bde87b7fceca75753fa21a24e124ee`,
//! `crates/font-catalog/src/system.rs`,
//! `crates/font-os-windows/src/gdi.rs`): DirectWrite lists installed fonts,
//! per-user fonts and font-service fonts with their files; fonts a font
//! service loaded with GDI from its own folders, which DirectWrite's
//! collection does not always hold, are read through
//! `IDWriteGdiInterop::CreateFontFaceFromHdc`; and the registry's font values
//! are the file fallback when neither service lists a file.
//!
//! The bindings are pure Rust (`windows` and `windows-registry`); each Win32
//! call is unsafe and contained in a small helper.

use super::{registry_display_name, sort_located_rows, LocatedFont};
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::core::{Interface, BOOL};
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFont, IDWriteFontCollection, IDWriteFontFace,
    IDWriteFontFile, IDWriteGdiInterop, IDWriteLocalFontFileLoader, IDWriteLocalizedStrings,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_OBLIQUE,
    DWRITE_INFORMATIONAL_STRING_ID, DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontIndirectW, DeleteDC, DeleteObject, EnumFontFamiliesExW,
    SelectObject, DEFAULT_CHARSET, HDC, HGDIOBJ, LOGFONTW, RASTER_FONTTYPE, TEXTMETRICW,
};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

/// The most font faces taken from the platform sources.
const MAX_FONTS: usize = 1 << 16;
/// The most files one font face is made of (one, but for a few Type 1 fonts).
const MAX_FACE_FILES: u32 = 8;
/// The longest file path taken, in UTF-16 units (Windows' own path limit).
const MAX_PATH_UNITS: u32 = 32_767;
/// The machine and per-user font registry keys.
const FONTS_KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Fonts";

/// The fonts DirectWrite, GDI and the font registry list now, as located rows.
/// Each source is best-effort: a failure leaves that source empty rather than
/// failing the listing. Deterministically sorted and deduplicated.
pub fn list_fonts() -> Vec<LocatedFont> {
    let mut rows = directwrite_rows();
    let dw_paths: HashSet<String> = rows
        .iter()
        .map(|face| path_key(Path::new(&face.path)))
        .collect();
    let mut represented: HashSet<String> = dw_paths.clone();

    // GDI-loaded fonts the DirectWrite collection does not list: add each
    // face's file with the GDI face name, weight and slant. Faces whose file
    // DirectWrite already represents are left to DirectWrite's richer rows.
    for face in gdi_faces() {
        for path in &face.files {
            let key = path_key(path);
            if dw_paths.contains(&key) {
                continue;
            }
            represented.insert(key);
            rows.push(LocatedFont {
                path: path.to_string_lossy().into_owned(),
                full_name: join_names(&face.family, &face.face_name),
                family_name: face.family.clone(),
                style_type: if face.face_name.is_empty() {
                    "Regular".to_string()
                } else {
                    face.face_name.clone()
                },
                collection_index: face.collection_index,
                weight: Some(face.weight),
                italic: Some(face.italic),
                ..LocatedFont::default()
            });
        }
    }

    // Registry values are the fallback for files neither service listed. The
    // value name gives a display name; full facts come from the file itself
    // through `face_facts` / the catalog.
    for (path, name) in registry_entries() {
        let key = path_key(&path);
        if !represented.insert(key) {
            continue;
        }
        rows.push(LocatedFont {
            path: path.to_string_lossy().into_owned(),
            full_name: name,
            ..LocatedFont::default()
        });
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

fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn is_collection_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttc") || ext.eq_ignore_ascii_case("otc"))
}

fn face_collection_index(path: &Path, index: u32) -> Option<i64> {
    (index > 0 || is_collection_path(path)).then_some(i64::from(index))
}

// ---------------------------------------------------------------------------
// DirectWrite system font collection
// ---------------------------------------------------------------------------

fn directwrite_rows() -> Vec<LocatedFont> {
    let mut rows = Vec::new();
    let Ok(factory) = directwrite_factory() else {
        return rows;
    };
    let mut collection: Option<IDWriteFontCollection> = None;
    // SAFETY: `factory` is a live DirectWrite factory; `collection` is a valid
    // out pointer owned by this function.
    if unsafe { factory.GetSystemFontCollection(&mut collection, false) }.is_err() {
        return rows;
    }
    let Some(collection) = collection else {
        return rows;
    };
    // SAFETY: `collection` is a live system font collection; indices are
    // bounded by GetFontFamilyCount.
    let family_count = unsafe { collection.GetFontFamilyCount() };
    for family_index in 0..family_count {
        if rows.len() >= MAX_FONTS {
            break;
        }
        // SAFETY: `family_index` is below GetFontFamilyCount.
        let Ok(family) = (unsafe { collection.GetFontFamily(family_index) }) else {
            continue;
        };
        let family_name = localized_name(unsafe { family.GetFamilyNames() });
        let font_count = unsafe { family.GetFontCount() };
        for font_index in 0..font_count {
            if rows.len() >= MAX_FONTS {
                break;
            }
            // SAFETY: `font_index` is below GetFontCount.
            let Ok(font) = (unsafe { family.GetFont(font_index) }) else {
                continue;
            };
            let face_name = localized_name(unsafe { font.GetFaceNames() });
            let postscript = informational_name(&font, DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME);
            let weight = unsafe { font.GetWeight() }.0;
            let style = unsafe { font.GetStyle() };
            let italic = style == DWRITE_FONT_STYLE_ITALIC || style == DWRITE_FONT_STYLE_OBLIQUE;
            let Ok(face) = (unsafe { font.CreateFontFace() }) else {
                continue;
            };
            let index = unsafe { face.GetIndex() };
            for path in unsafe { face_files(&face) } {
                rows.push(LocatedFont {
                    path: path.to_string_lossy().into_owned(),
                    full_name: join_names(&family_name, &face_name),
                    family_name: family_name.clone(),
                    style_type: if face_name.is_empty() {
                        "Regular".to_string()
                    } else {
                        face_name.clone()
                    },
                    collection_index: face_collection_index(&path, index),
                    weight: Some(weight),
                    italic: Some(italic),
                    postscript_name: postscript.clone(),
                    ..LocatedFont::default()
                });
            }
        }
    }
    rows
}

fn directwrite_factory() -> windows::core::Result<IDWriteFactory> {
    // SAFETY: DWriteCreateFactory initializes a shared factory for the
    // requested interface id.
    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
}

fn localized_name(strings: windows::core::Result<IDWriteLocalizedStrings>) -> String {
    let Ok(strings) = strings else {
        return String::new();
    };
    unsafe { localized_string(&strings) }.unwrap_or_default()
}

fn informational_name(font: &IDWriteFont, id: DWRITE_INFORMATIONAL_STRING_ID) -> Option<String> {
    let mut strings: Option<IDWriteLocalizedStrings> = None;
    let mut exists = BOOL(0);
    // SAFETY: `font` is a live DirectWrite font; `strings` and `exists` are
    // valid out pointers.
    unsafe { font.GetInformationalStrings(id, &mut strings, &mut exists) }.ok()?;
    if !exists.as_bool() {
        return None;
    }
    let strings = strings?;
    unsafe { localized_string(&strings) }
}

/// An English (`en-us`) localized string when present, else the first one.
unsafe fn localized_string(strings: &IDWriteLocalizedStrings) -> Option<String> {
    let count = strings.GetCount();
    if count == 0 {
        return None;
    }
    let mut index = 0u32;
    let mut exists = BOOL(0);
    let english = strings
        .FindLocaleName(windows::core::w!("en-us"), &mut index, &mut exists)
        .is_ok()
        && exists.as_bool()
        && index < count;
    let index = if english { index } else { 0 };
    let len = strings.GetStringLength(index).ok()?;
    if len == 0 {
        return None;
    }
    let mut buffer = vec![0u16; len as usize + 1];
    strings.GetString(index, &mut buffer).ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

/// The local file paths of a DirectWrite font face.
unsafe fn face_files(face: &IDWriteFontFace) -> Vec<PathBuf> {
    let mut count = 0u32;
    if face.GetFiles(&mut count, None).is_err() || count == 0 || count > MAX_FACE_FILES {
        return Vec::new();
    }
    let mut files: Vec<Option<IDWriteFontFile>> = vec![None; count as usize];
    if face.GetFiles(&mut count, Some(files.as_mut_ptr())).is_err() {
        return Vec::new();
    }
    files
        .iter()
        .flatten()
        .filter_map(|file| font_file_path(file))
        .filter(|path| path.is_absolute())
        .collect()
}

/// The local path of a DirectWrite font file reference.
unsafe fn font_file_path(file: &IDWriteFontFile) -> Option<PathBuf> {
    let loader: IDWriteLocalFontFileLoader = file.GetLoader().ok()?.cast().ok()?;
    let mut key: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut size = 0u32;
    file.GetReferenceKey(&mut key, &mut size).ok()?;
    let len = loader.GetFilePathLengthFromKey(key, size).ok()?;
    if len == 0 || len > MAX_PATH_UNITS {
        return None;
    }
    let mut path = vec![0u16; len as usize + 1];
    loader.GetFilePathFromKey(key, size, &mut path).ok()?;
    Some(PathBuf::from(OsString::from_wide(&path[..len as usize])))
}

// ---------------------------------------------------------------------------
// GDI-loaded fonts through DirectWrite's GDI interop
// ---------------------------------------------------------------------------

struct GdiFace {
    family: String,
    face_name: String,
    weight: i32,
    italic: bool,
    collection_index: Option<i64>,
    files: Vec<PathBuf>,
}

/// A GDI face's identity for deduplication: name, weight, slant and charset.
type FaceKey = ([u16; 32], i32, u8, u8);

fn face_key(font: &LOGFONTW) -> FaceKey {
    (
        font.lfFaceName,
        font.lfWeight,
        font.lfItalic,
        font.lfCharSet.0,
    )
}

/// A memory device context, deleted when dropped.
struct MemoryDc(HDC);

impl MemoryDc {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: a device context compatible with the screen; owned by the
        // guard and deleted on drop.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            Err(windows::core::Error::from_thread())
        } else {
            Ok(Self(dc))
        }
    }
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: the guard's own device context.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

fn gdi_faces() -> Vec<GdiFace> {
    let Ok(factory) = directwrite_factory() else {
        return Vec::new();
    };
    // SAFETY: `factory` is a live DirectWrite factory.
    let Ok(interop) = (unsafe { factory.GetGdiInterop() }) else {
        return Vec::new();
    };
    let Ok(dc) = MemoryDc::new() else {
        return Vec::new();
    };

    let mut families: BTreeSet<[u16; 32]> = BTreeSet::new();
    enum_fonts(&dc, [0u16; 32], add_family, &mut families);

    let mut faces = Vec::new();
    for family in &families {
        if faces.len() >= MAX_FONTS {
            break;
        }
        let family_name = wide_string(trim_nul(family));
        let mut logfonts: Vec<LOGFONTW> = Vec::new();
        enum_fonts(&dc, *family, add_face, &mut logfonts);
        logfonts.sort_by_key(face_key);
        logfonts.dedup_by_key(|font| face_key(font));
        for logfont in logfonts {
            if faces.len() >= MAX_FONTS {
                break;
            }
            let face_name = wide_string(trim_nul(&logfont.lfFaceName));
            let Some((files, index)) = with_font(&dc, &logfont, || face_from_hdc(&interop, &dc))
            else {
                continue;
            };
            if files.is_empty() {
                continue;
            }
            let collection_index = files.first().map(|path| face_collection_index(path, index));
            faces.push(GdiFace {
                family: family_name.clone(),
                face_name,
                weight: logfont.lfWeight,
                italic: logfont.lfItalic != 0,
                collection_index: collection_index.flatten(),
                files,
            });
        }
    }
    faces
}

/// The files and collection face index of the DirectWrite font face GDI uses
/// for the font selected into `dc`.
fn face_from_hdc(interop: &IDWriteGdiInterop, dc: &MemoryDc) -> (Vec<PathBuf>, u32) {
    // SAFETY: `interop` and the font selected into `dc` are live.
    let Ok(face) = (unsafe { interop.CreateFontFaceFromHdc(dc.0) }) else {
        return (Vec::new(), 0);
    };
    let index = unsafe { face.GetIndex() };
    (unsafe { face_files(&face) }, index)
}

fn enum_fonts<T>(
    dc: &MemoryDc,
    family: [u16; 32],
    add: unsafe extern "system" fn(*const LOGFONTW, *const TEXTMETRICW, u32, LPARAM) -> i32,
    out: &mut T,
) {
    let query = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        lfFaceName: family,
        ..LOGFONTW::default()
    };
    // SAFETY: `add` reads the fonts GDI passes and casts the LPARAM back to
    // the `T` it is, which outlives the call (GDI calls back before
    // returning).
    let _ =
        unsafe { EnumFontFamiliesExW(dc.0, &query, Some(add), LPARAM(out as *mut T as isize), 0) };
}

unsafe extern "system" fn add_family(
    font: *const LOGFONTW,
    _metric: *const TEXTMETRICW,
    kind: u32,
    out: LPARAM,
) -> i32 {
    // SAFETY: GDI passes a valid font, and `out` is the set `enum_fonts` was
    // given.
    let (Some(font), Some(out)) = (unsafe { font.as_ref() }, unsafe {
        (out.0 as *mut BTreeSet<[u16; 32]>).as_mut()
    }) else {
        return 0;
    };
    // Bitmap fonts have no file DirectWrite reads; `@` names are vertical
    // writing's copies.
    if kind & RASTER_FONTTYPE == 0
        && font
            .lfFaceName
            .first()
            .is_some_and(|&c| c != 0 && c != u16::from(b'@'))
    {
        out.insert(font.lfFaceName);
    }
    i32::from(out.len() < MAX_FONTS)
}

unsafe extern "system" fn add_face(
    font: *const LOGFONTW,
    _metric: *const TEXTMETRICW,
    kind: u32,
    out: LPARAM,
) -> i32 {
    // SAFETY: GDI passes a valid font, and `out` is the list `enum_fonts` was
    // given.
    let (Some(font), Some(out)) = (unsafe { font.as_ref() }, unsafe {
        (out.0 as *mut Vec<LOGFONTW>).as_mut()
    }) else {
        return 0;
    };
    if kind & RASTER_FONTTYPE == 0 && out.len() < MAX_FONTS {
        out.push(*font);
    }
    i32::from(out.len() < MAX_FONTS)
}

/// Run `f` with a font made from `font` selected into `dc`, then restore the
/// context's own font and delete the temporary font.
fn with_font<R>(dc: &MemoryDc, font: &LOGFONTW, f: impl FnOnce() -> R) -> Option<R> {
    // SAFETY: the font is selected into the guard's device context only while
    // `f` runs, then the context's own font goes back and the font is deleted.
    unsafe {
        let gdi_font = CreateFontIndirectW(font);
        if gdi_font.is_invalid() {
            return None;
        }
        let handle = HGDIOBJ(gdi_font.0);
        let first = SelectObject(dc.0, handle);
        if first.is_invalid() {
            let _ = DeleteObject(handle);
            return None;
        }
        let out = f();
        SelectObject(dc.0, first);
        let _ = DeleteObject(handle);
        Some(out)
    }
}

fn trim_nul(wide: &[u16]) -> &[u16] {
    match wide.iter().position(|&c| c == 0) {
        Some(end) => &wide[..end],
        None => wide,
    }
}

fn wide_string(wide: &[u16]) -> String {
    String::from_utf16_lossy(wide)
}

// ---------------------------------------------------------------------------
// Font registry fallback
// ---------------------------------------------------------------------------

/// The font files the machine and per-user font registry keys name, with the
/// values' display names.
fn registry_entries() -> Vec<(PathBuf, String)> {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let fonts_dir = windir.join("Fonts");
    let mut seen: HashSet<String> = HashSet::new();
    let mut entries: Vec<(PathBuf, String)> = Vec::new();
    for root in [LOCAL_MACHINE, CURRENT_USER] {
        let Ok(key) = root.open(FONTS_KEY) else {
            continue;
        };
        let Ok(values) = key.values() else {
            continue;
        };
        for (name, value) in values {
            let Ok(data) = String::try_from(value) else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            let path = PathBuf::from(data);
            let path = if path.is_absolute() {
                path
            } else {
                fonts_dir.join(path)
            };
            let key = path_key(&path);
            if seen.insert(key) {
                entries.push((path, registry_display_name(&name).to_string()));
            }
        }
    }
    entries.sort();
    entries
}
