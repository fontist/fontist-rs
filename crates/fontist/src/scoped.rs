//! Scoped font views and the resolution / fallback policies over indexed
//! fonts: a document-local scope (`own`) over a shared catalog (`faces`).
//!
//! The policy semantics are adapted from DesignCraft's `ScopedFonts`
//! (`crates/fonts/src/fontdb/scoped.rs`, storytold/designcraft main
//! f141dd47; MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the
//! DesignCraft contributors), expressed over Fontist's index rows
//! ([`LocatedFont`]) instead of loaded font bytes: Fontist owns discovery,
//! the catalog/index, scoped views, resolution and fallback policy; the
//! per-face facts on the rows (names, kinds, axes, weights) come from
//! fontisan-rs.
//!
//! Everything here is a pure function of its arguments — no process-global
//! state, no filesystem reads except [`font_dirs`](crate::env::font_dirs) —
//! so a caller (Arrolio) selects fonts deterministically for any environment.
//!
//! Two invariants carry through every method:
//!
//! - **A substitute is still missing original**: [`ScopedFonts::substitute_family`]
//!   returns a stand-in without changing [`ScopedFonts::has_family`], and a
//!   [`Resolution`] says whether the chosen face is the family asked for
//!   (`original_missing` / `substituted` / `fallback`).
//! - **No silent substitution**: [`ScopedFonts::face`] reports the
//!   substitution flags; [`ScopedFonts::exact_face`] returns `None` rather
//!   than another style or family.

use crate::fallback::{cjk_chain, sans_by_name, script_chain};
use crate::generic::{self, Generic};
use crate::located::{casecmp_eq, AxisFact, FontGroup, LocatedFont};
use crate::metric::{self, FALLBACK_FAMILY};
use serde::{Deserialize, Serialize};

// Coverage lives in `crate::coverage` (the provider seam); the paths under
// `fontist::scoped` stay re-exported so existing callers keep working.
pub use crate::coverage::{Coverage, CoverageRanges, NoCoverage, RangeCoverage};

/// A document's view of the font catalog: its own faces (`own`) take
/// precedence over the shared catalog (`faces`: fontist-installed, user and
/// system entries in that index order).
#[derive(Clone, Copy, Debug, Default)]
pub struct ScopedFonts<'a> {
    /// Document-local faces (`Document Fonts`), in file order.
    pub own: &'a [LocatedFont],
    /// Shared faces: fontist-installed, user, system — the index order.
    pub faces: &'a [LocatedFont],
}

/// The result of [`ScopedFonts::substitute_family`]: the family that stands
/// in for a missing original, and whether the original is missing. The
/// catalog is never changed: [`ScopedFonts::has_family`] stays false for the
/// original.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Substitute {
    /// The family selected to stand in for the requested one.
    pub family: String,
    /// The family that was requested.
    pub original: String,
    /// True when the requested family is not installed: the selected family is
    /// a substitute, still missing the original.
    pub original_missing: bool,
}

/// The result of [`ScopedFonts::face`]: the chosen face plus what was
/// substituted so no substitution is silent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    /// The chosen face (a synthetic last-resort face when the catalog is empty).
    pub face: LocatedFont,
    /// The family that was requested.
    pub requested_family: String,
    /// The style that was requested.
    pub requested_style: String,
    /// True when the requested family is not installed (the chosen face is a
    /// substitute or the fallback face).
    pub original_missing: bool,
    /// True when the family was chosen by [`ScopedFonts::substitute_family`].
    pub substituted: bool,
    /// True when the face came from the fallback chain
    /// (`Source Sans 3`, then the first catalog face, then the synthetic last
    /// resort).
    pub fallback: bool,
    /// True when the requested family was found as named or under an alternate
    /// name (see [`ScopedFonts::alternate_names`]).
    pub exact_family: bool,
    /// True when the chosen face is the requested style, not the nearest style
    /// of the family.
    pub exact_style: bool,
}

/// A family as font menus list it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyInfo {
    /// The family name documents store.
    pub family: String,
    /// The menu group (Western, Japanese, Simplified/Traditional Chinese,
    /// Korean).
    pub group: FontGroup,
    /// A CJK family's name in its group's language, when the font has one that
    /// differs.
    pub native: Option<String>,
}

/// The attribute `bold`/`italic` toggles of [`ScopedFonts::linked_style`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkToggle {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
}

/// Lowercase alphanumerics only: spacing, punctuation and case don't count
/// when style names are compared (DesignCraft `norm`).
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The named style part of a style with axis settings (`Bold {wght:650}` →
/// `Bold`).
pub fn base_style(style: &str) -> &str {
    style.split('{').next().unwrap_or(style).trim()
}

/// InDesign's name for a variable font at an optical size it set
/// (`Optical Size-37.860 ExtraBold`) as a named style with that axis value
/// (`ExtraBold {opsz:37.86}`); `None` for any other style.
pub fn indesign_optical_size(style: &str) -> Option<String> {
    let rest = style.trim().strip_prefix("Optical Size-")?;
    let (size, base) = rest.split_once(' ').unwrap_or((rest, ""));
    let size: f32 = size
        .parse()
        .ok()
        .filter(|v: &f32| v.is_finite() && *v > 0.0)?;
    let base = if base.trim().is_empty() {
        "Regular"
    } else {
        base.trim()
    };
    Some(format!("{base} {{opsz:{size}}}"))
}

/// Weight implied by a style name (DesignCraft `style_weight`).
pub fn style_weight(style: &str) -> f32 {
    let s = norm(style);
    const TABLE: &[(&str, f32)] = &[
        ("extralight", 200.0),
        ("ultralight", 200.0),
        ("semibold", 600.0),
        ("demibold", 600.0),
        ("extrabold", 800.0),
        ("ultrabold", 800.0),
        ("hairline", 100.0),
        ("thin", 100.0),
        ("light", 300.0),
        ("medium", 500.0),
        ("bold", 700.0),
        ("black", 900.0),
        ("heavy", 900.0),
    ];
    TABLE
        .iter()
        .find(|(k, _)| s.contains(k))
        .map(|(_, w)| *w)
        .unwrap_or(400.0)
}

/// Whether a style name says italic or oblique (DesignCraft `style_italic`).
pub fn style_italic(style: &str) -> bool {
    let s = norm(style);
    s.contains("italic") || s.contains("oblique") || s == "it"
}

/// `family` without what layout apps add to a family name, if it has any:
/// InDesign's `$ID/` prefix (`$ID/Arial` → `Arial`) and the font-format
/// suffix appended when a family is installed in several formats
/// (`Minion Pro (OTF)` → `Minion Pro`).
fn plain_family(family: &str) -> Option<&str> {
    let unprefixed = family
        .trim_start()
        .strip_prefix("$ID/")
        .map(str::trim)
        .filter(|f| !f.is_empty());
    without_format_suffix(unprefixed.unwrap_or(family)).or(unprefixed)
}

/// `family` without the font-format suffix layout apps append when a family
/// is installed in several formats (`Minion Pro (OTF)` → `Minion Pro`), if it
/// has one.
fn without_format_suffix(family: &str) -> Option<&str> {
    const FORMATS: [&str; 5] = ["OTF", "TT", "TTF", "TTC", "T1"];
    let (base, suffix) = family.trim_end().strip_suffix(')')?.rsplit_once('(')?;
    let base = base.trim_end();
    (!base.is_empty()
        && FORMATS
            .iter()
            .any(|f| f.eq_ignore_ascii_case(suffix.trim())))
    .then_some(base)
}

/// The names `family` is looked up under when no font has it as written:
/// without surrounding spaces, then without an `$ID/` prefix or a format
/// suffix (see [`plain_family`]).
pub fn alternate_names(family: &str) -> Vec<&str> {
    let trimmed = family.trim();
    let mut out = Vec::new();
    if trimmed != family && !trimmed.is_empty() {
        out.push(trimmed);
    }
    if let Some(plain) = plain_family(trimmed) {
        if !out.contains(&plain) {
            out.push(plain);
        }
    }
    out
}

/// The trait weight/italic of a face, from the index when the fontisan-rs
/// facts carry them, else derived from its style name.
fn face_traits(face: &LocatedFont) -> (bool, f32) {
    let style = face.typographic_style();
    let weight = face
        .weight
        .map(|w| w as f32)
        .unwrap_or_else(|| style_weight(style));
    let italic = face.italic.unwrap_or_else(|| style_italic(style));
    (italic, weight)
}

/// Whether a face is variable (carries axes or marks `variable_font`).
fn is_variable(face: &LocatedFont) -> bool {
    face.variable_font || !face.axis_facts.is_empty() || !face.variable_axes.is_empty()
}

fn has_wws_family(face: &LocatedFont, family: &str) -> bool {
    face.wws()
        .is_some_and(|(fam, _)| fam.eq_ignore_ascii_case(family))
}

/// The family names a face is known by as a family name: its typographic
/// family, its legacy family (name ID 1) and its alias list (DesignCraft's
/// localized names).
fn family_known_as(face: &LocatedFont) -> impl Iterator<Item = &str> {
    std::iter::once(face.typographic_family())
        .chain(std::iter::once(face.family_name.as_str()))
        .chain(face.family_aliases.iter().map(String::as_str))
        .filter(|name| !name.is_empty())
}

/// The style names a face is known by as a style name: its typographic style,
/// its legacy subfamily and its alias list.
fn style_known_as(face: &LocatedFont) -> impl Iterator<Item = &str> {
    std::iter::once(face.typographic_style())
        .chain(std::iter::once(face.style_type.as_str()))
        .chain(face.style_aliases.iter().map(String::as_str))
        .filter(|name| !name.is_empty())
}

/// A synthetic last-resort face for an empty catalog: the fallback family's
/// Regular style, with no file behind it.
fn last_resort_face() -> LocatedFont {
    LocatedFont {
        full_name: format!("{FALLBACK_FAMILY} Regular"),
        family_name: FALLBACK_FAMILY.to_string(),
        style_type: "Regular".to_string(),
        preferred_family_name: Some(FALLBACK_FAMILY.to_string()),
        preferred_subfamily_name: Some("Regular".to_string()),
        ..LocatedFont::default()
    }
}

/// The coverage provider the `*_auto` convenience methods use: the lazy
/// fontisan-rs provider with the `fontisan-engine` feature, else no coverage.
#[cfg(feature = "fontisan-engine")]
type DefaultCoverage = crate::coverage::FontisanCoverage;
#[cfg(not(feature = "fontisan-engine"))]
type DefaultCoverage = NoCoverage;

fn default_coverage() -> DefaultCoverage {
    DefaultCoverage::default()
}

impl<'a> ScopedFonts<'a> {
    /// One document's view over `own` (document-local) and `faces` (shared).
    pub fn new(own: &'a [LocatedFont], faces: &'a [LocatedFont]) -> Self {
        Self { own, faces }
    }

    /// The document's own faces followed by the shared catalog: the face
    /// pools in scope order.
    fn all_faces(&self) -> impl Iterator<Item = &'a LocatedFont> {
        self.own.iter().chain(self.faces.iter())
    }

    /// Resolve localized and legacy family names without confusing
    /// replacement fonts with installed originals. Document-local names take
    /// precedence over shared fonts.
    ///
    /// In each scope (the document's faces, the catalog) an exact typographic
    /// name wins, then a WWS family name (an optical-size face's), which names
    /// its faces as it is, then the aliases.
    pub fn canonical_family(&self, family: &str) -> Option<String> {
        let is = |name: &str| name.eq_ignore_ascii_case(family);
        let in_faces = |faces: &[LocatedFont]| -> Option<String> {
            if let Some(f) = faces.iter().find(|f| is(f.typographic_family())) {
                return Some(f.typographic_family().to_string());
            }
            if let Some(w) = faces
                .iter()
                .find_map(|f| f.wws().filter(|(w, _)| is(w)).map(|(w, _)| w.to_string()))
            {
                return Some(w);
            }
            faces
                .iter()
                .find(|f| family_known_as(f).skip(1).any(is))
                .map(|f| f.typographic_family().to_string())
        };
        in_faces(self.own).or_else(|| in_faces(self.faces))
    }

    /// Is `family` available (the document's, or installed), as named or
    /// under an alternate name?
    pub fn has_family(&self, family: &str) -> bool {
        self.canonical_family(family).is_some()
            || alternate_names(family)
                .into_iter()
                .any(|f| self.canonical_family(f).is_some())
    }

    /// Is `face`, found for `family`, a member of `family`? `face` takes a
    /// face's legacy family name to its typographic family through the alias
    /// list.
    fn names_family(face: &LocatedFont, family: &str) -> bool {
        let names = |f: &str| family_known_as(face).any(|name| name.eq_ignore_ascii_case(f));
        std::iter::once(family)
            .chain(alternate_names(family))
            .any(names)
    }

    /// Whether a style with axis settings or InDesign's optical-size style
    /// matches `face`: the face is variable and its base style is the style
    /// asked for (or its optical-size qualification).
    fn special_style_match(&self, face: &LocatedFont, family: &str, style: &str) -> bool {
        if style.contains('{') {
            return is_variable(face) && norm(face.typographic_style()) == norm(base_style(style));
        }
        if let Some(spec) = indesign_optical_size(style) {
            return self
                .optical_size_instance(family, &spec, style)
                .is_some_and(|f| f.face_id() == face.face_id());
        }
        false
    }

    /// Is `face`, found for `family`, named `style` by its own style name or,
    /// for an optical-size face, its WWS names? Not by an alias: a Light face's
    /// legacy subfamily is often "Regular".
    fn is_named_style(&self, face: &LocatedFont, family: &str, style: &str) -> bool {
        let spec = indesign_optical_size(style);
        let spec = spec.as_deref().unwrap_or(style);
        let axes_apply = !spec.contains('{') || is_variable(face);
        let wws_named = |w: (&str, &str)| {
            std::iter::once(family)
                .chain(alternate_names(family))
                .any(|f| w.0.eq_ignore_ascii_case(f))
                && norm(w.1) == norm(base_style(spec))
                && axes_apply
        };
        if !Self::names_family(face, family) {
            return face.wws().is_some_and(wws_named);
        }
        norm(face.typographic_style()) == norm(style)
            || face.wws().is_some_and(wws_named)
            || self.special_style_match(face, family, style)
    }

    /// Whether the requested style exists, including localized names and axis
    /// instances.
    pub fn has_style(&self, family: &str, style: &str) -> bool {
        if !self.has_family(family) {
            return false;
        }
        let face = self.face(family, style).face;
        self.is_named_style(&face, family, style)
            || (!style.contains('{')
                && Self::names_family(&face, family)
                && style_known_as(&face).any(|alias| norm(alias) == norm(style)))
    }

    /// The style names available for `family` (Regular first, then by weight).
    pub fn styles(&self, family: &str) -> Vec<String> {
        self.style_traits(family).into_iter().map(|t| t.2).collect()
    }

    /// Weight and italic of a style of `family`: from the font when it is
    /// known, else from the style's name. Returns `(weight, italic)`.
    pub fn traits_of(&self, family: &str, style: &str) -> (f32, bool) {
        let base = base_style(style);
        self.style_traits(family)
            .into_iter()
            .find(|t| t.2.eq_ignore_ascii_case(base))
            .map_or(
                (style_weight(base), style_italic(base)),
                |(italic, weight, _)| (weight, italic),
            )
    }

    /// Style linking: the style of `family` that sets bold (`bold`) and italic
    /// (`italic`) as asked and keeps the other from `current` (Bold from Italic
    /// is Bold Italic). `None` when the family has no such style.
    pub fn linked_style(
        &self,
        family: &str,
        current: &str,
        bold: Option<bool>,
        italic: Option<bool>,
    ) -> Option<String> {
        let (weight, cur_italic) = self.traits_of(family, current);
        let want_italic = italic.unwrap_or(cur_italic);
        let want_weight = match bold {
            Some(true) => 700.0,
            Some(false) => 400.0,
            None => weight,
        };
        // Width words (Condensed, Extended…) of the current style are kept
        // when the family allows.
        const WIDTHS: &[&str] = &[
            "condensed",
            "compressed",
            "narrow",
            "extended",
            "expanded",
            "wide",
        ];
        let widths = |s: &str| {
            let n = norm(s);
            WIDTHS.iter().filter(|w| n.contains(*w)).count()
        };
        let cur_widths = widths(current);
        self.style_traits(family)
            .into_iter()
            .filter(|(i, w, _)| *i == want_italic && bold.is_none_or(|b| b == (*w >= 600.0)))
            .min_by(|a, b| {
                let key = |t: &(bool, f32, String)| {
                    (
                        (t.1 - want_weight).abs(),
                        usize::from(widths(&t.2) != cur_widths),
                        t.2.len(),
                    )
                };
                let (ka, kb) = (key(a), key(b));
                ka.0.total_cmp(&kb.0)
                    .then(ka.1.cmp(&kb.1))
                    .then(ka.2.cmp(&kb.2))
            })
            .map(|t| t.2)
    }

    /// `(italic, weight, name)` of each style of `family` (the document's or
    /// installed), Regular first, then by weight.
    fn style_traits(&self, family: &str) -> Vec<(bool, f32, String)> {
        let v = self.exact_style_traits(family);
        if !v.is_empty() {
            return v;
        }
        alternate_names(family)
            .into_iter()
            .map(|f| self.exact_style_traits(f))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    }

    fn exact_style_traits(&self, family: &str) -> Vec<(bool, f32, String)> {
        let canonical = self.canonical_family(family);
        let family = canonical.as_deref().unwrap_or(family);
        let v = self.named_style_traits(family, false);
        // No face of that typographic family: the family may be a WWS name.
        if v.is_empty() {
            self.named_style_traits(family, true)
        } else {
            v
        }
    }

    /// [`ScopedFonts::exact_style_traits`] by the faces' typographic names, or
    /// by their WWS names when `by_wws`.
    fn named_style_traits(&self, family: &str, by_wws: bool) -> Vec<(bool, f32, String)> {
        let mut v: Vec<(bool, f32, String)> = Vec::new();
        for f in self.all_faces() {
            if f.typographic_style().contains('{') {
                continue;
            }
            let Some((fam, style)) = known_as(f, by_wws) else {
                continue;
            };
            if fam.eq_ignore_ascii_case(family) {
                let (italic, weight) = face_traits(f);
                v.push((italic, weight, style.to_string()));
            }
        }
        // The catalog (shared faces not already represented by an own face of
        // the same style name).
        for f in self.faces {
            let Some((fam, style)) = known_as(f, by_wws) else {
                continue;
            };
            if fam.eq_ignore_ascii_case(family)
                && !v.iter().any(|(_, _, s)| s.eq_ignore_ascii_case(style))
            {
                let (italic, weight) = face_traits(f);
                v.push((italic, weight, style.to_string()));
            }
        }
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        v.dedup_by(|a, b| a.2 == b.2);
        v
    }

    /// Resolve a family + style to a face, falling back to the closest style
    /// of the family, then to `Source Sans 3` Regular. A family that isn't
    /// found as written is looked up without surrounding spaces, then without
    /// InDesign's `$ID/` prefix or a format suffix (`Minion Pro (OTF)` →
    /// `Minion Pro`). The resolution reports substitution and fallback flags
    /// so no substitution is silent.
    pub fn face(&self, family: &str, style: &str) -> Resolution {
        let requested_family = family.to_string();
        let requested_style = style.to_string();
        let direct = self.canonical_family(family).or_else(|| {
            alternate_names(family)
                .into_iter()
                .find_map(|f| self.canonical_family(f))
        });
        let (canonical, substituted) = match direct {
            Some(name) => (name, false),
            None => {
                let target = alternate_names(family)
                    .last()
                    .copied()
                    .unwrap_or(family)
                    .to_string();
                (self.substitute_family(&target).family, true)
            }
        };
        if let Some(face) = self.find(&canonical, style) {
            let exact_style = self.is_named_style(&face, family, style);
            return Resolution {
                face,
                requested_family,
                requested_style,
                original_missing: substituted,
                substituted,
                fallback: false,
                exact_family: !substituted,
                exact_style,
            };
        }
        let face = self
            .find(FALLBACK_FAMILY, style)
            .or_else(|| self.find(FALLBACK_FAMILY, "Regular"))
            .or_else(|| self.faces.first().cloned())
            .unwrap_or_else(last_resort_face);
        let exact_style = self.is_named_style(&face, FALLBACK_FAMILY, style);
        Resolution {
            face,
            requested_family,
            requested_style,
            original_missing: true,
            substituted: false,
            fallback: true,
            exact_family: false,
            exact_style,
        }
    }

    /// The face of `family` in exactly `style` (as [`Self::has_style`]
    /// accepts it), or `None` when the family or that style isn't available.
    /// Unlike [`Self::face`] it never stands in another style or family: what
    /// depends on one font file, such as a glyph id, must not be read in
    /// another.
    pub fn exact_face(&self, family: &str, style: &str) -> Option<LocatedFont> {
        let canonical = self.canonical_family(family).or_else(|| {
            alternate_names(family)
                .into_iter()
                .find_map(|f| self.canonical_family(f))
        })?;
        let face = self.find(&canonical, style)?;
        let alias_allowed = !style.contains('{') && indesign_optical_size(style).is_none();
        let exact = norm(face.typographic_style()) == norm(style)
            || (alias_allowed
                && style_known_as(&face)
                    .skip(1)
                    .any(|alias| norm(alias) == norm(style)))
            || face.wws().is_some_and(|(fam, sub)| {
                fam.eq_ignore_ascii_case(&canonical) && norm(sub) == norm(base_style(style))
            })
            || self.special_style_match(&face, &canonical, style);
        exact.then_some(face)
    }

    /// The family and style of the face whose PostScript name is `name`,
    /// ignoring case (the document's or an installed face). SVGs exported from
    /// Illustrator name fonts this way (`font-family="'MyriadPro-Regular'"`).
    pub fn postscript_face(&self, name: &str) -> Option<(String, String)> {
        let named = |f: &LocatedFont| {
            f.postscript_name
                .as_deref()
                .is_some_and(|ps| ps.eq_ignore_ascii_case(name))
        };
        self.all_faces().find(|f| named(f)).map(|f| {
            (
                f.typographic_family().to_string(),
                f.typographic_style().to_string(),
            )
        })
    }

    /// A variable font's axes: `(tag, name, min, default, max)`, empty for
    /// static fonts.
    pub fn axes(&self, family: &str, style: &str) -> Vec<AxisFact> {
        let face = self.face(family, base_style(style)).face;
        face.axis_facts
    }

    /// Prefer known metric-compatible substitutes, then an appropriate script
    /// family. This never changes [`ScopedFonts::has_family`]: a usable
    /// substitute is still a missing original, and [`Substitute::
    /// original_missing`] says so.
    pub fn substitute_family(&self, family: &str) -> Substitute {
        let original_missing = !self.has_family(family);
        let chosen = metric::substitute_candidates(family)
            .iter()
            .find_map(|name| self.canonical_family(name))
            .unwrap_or_else(|| FALLBACK_FAMILY.to_string());
        Substitute {
            family: chosen,
            original: family.to_string(),
            original_missing,
        }
    }

    /// A replacement suggestion must cover the text being replaced, not just
    /// its main script. Ties retain the preferred substitute; this does not
    /// install or redefine any font.
    pub fn replacement_face<C: Coverage>(
        &self,
        family: &str,
        style: &str,
        characters: &[char],
        coverage: &C,
    ) -> LocatedFont {
        let mut best = self.face(family, style).face;
        let coverage_count = |face: &LocatedFont| {
            characters
                .iter()
                .filter(|&&c| c.is_whitespace() || c.is_control() || coverage.covers(face, c))
                .count()
        };
        let mut score = coverage_count(&best);
        let candidates: &[&str] = if characters
            .iter()
            .any(|c| ('\u{0600}'..='\u{08ff}').contains(c))
        {
            &[
                "Amiri",
                "Noto Naskh Arabic",
                "Al Bayan",
                "Damascus",
                "Geeza Pro",
                "Arial",
            ]
        } else if characters
            .iter()
            .any(|c| ('\u{3400}'..='\u{9fff}').contains(c))
        {
            &[
                "Songti SC",
                "Kaiti SC",
                "Noto Serif CJK SC",
                "PingFang SC",
                "Noto Sans CJK SC",
            ]
        } else {
            &["Source Serif 4", "Source Sans 3", "Inter"]
        };
        for candidate in candidates {
            if score == characters.len() {
                break;
            }
            if !self.has_family(candidate) {
                continue;
            }
            let face = self.face(candidate, style).face;
            let next = coverage_count(&face);
            if next > score {
                best = face;
                score = next;
            }
        }
        best
    }

    /// [`Self::replacement_face`] using the default coverage provider: the
    /// lazy fontisan-rs best-Unicode-cmap ranges with `fontisan-engine`, else
    /// [`NoCoverage`]. No caller-built [`Coverage`] is needed.
    ///
    /// The provider is created per call; a host making many calls can build
    /// one `FontisanCoverage` and pass it
    /// to [`Self::replacement_face`] to share its cache.
    pub fn replacement_face_auto(
        &self,
        family: &str,
        style: &str,
        characters: &[char],
    ) -> LocatedFont {
        let coverage = default_coverage();
        self.replacement_face(family, style, characters, &coverage)
    }

    /// Family names available (the document's and the catalog's), sorted and
    /// deduplicated.
    pub fn families(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .all_faces()
            .map(|f| f.typographic_family().to_string())
            .collect();
        v.sort_by_key(|a| a.to_lowercase());
        v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        v
    }

    /// The available families as the font menus list them, each with its group
    /// and native name, in first-seen order.
    pub fn family_infos(&self) -> Vec<FamilyInfo> {
        let mut out: Vec<FamilyInfo> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for f in self.all_faces() {
            let family = f.typographic_family().to_string();
            if seen.insert(family.to_lowercase()) {
                out.push(FamilyInfo {
                    family,
                    group: f.group.unwrap_or(FontGroup::Western),
                    native: f.native_name.clone(),
                });
            }
        }
        out
    }

    /// A face other than `exclude` that covers `c` in `language` (a BCP 47
    /// tag, `None` when unknown). CJK characters try their language's chain
    /// first, Malayalam the fonts made for it; then the first face (fallback
    /// family first, then catalog order, the document's fonts last) that
    /// covers `c`.
    pub fn fallback_for<C: Coverage>(
        &self,
        c: char,
        exclude: Option<&(String, Option<i64>)>,
        language: Option<&str>,
        prefer_sans: Option<bool>,
        coverage: &C,
    ) -> Option<LocatedFont> {
        self.fallback_for_styled(c, exclude, language, prefer_sans, coverage)
    }

    /// [`Self::fallback_for`] following the style of the font that was asked
    /// for: `Some(true)` takes the sans chain, so a missing Dotum or Gothic
    /// face is replaced by a sans one instead of by the first installed serif.
    /// `None` keeps the chain as it was.
    pub fn fallback_for_styled<C: Coverage>(
        &self,
        c: char,
        exclude: Option<&(String, Option<i64>)>,
        language: Option<&str>,
        prefer_sans: Option<bool>,
        coverage: &C,
    ) -> Option<LocatedFont> {
        if let Some(chain) = cjk_chain(c, language, prefer_sans).or_else(|| script_chain(c)) {
            if let Some(face) = chain
                .iter()
                .find_map(|family| self.chain_face(family, c, exclude, coverage))
            {
                return Some(face);
            }
        }
        self.loaded_fallback(c, exclude, coverage)
    }

    /// [`Self::fallback_for`] using the default coverage provider: the lazy
    /// fontisan-rs best-Unicode-cmap ranges with `fontisan-engine`, else
    /// [`NoCoverage`]. No caller-built [`Coverage`] is needed; missing files
    /// and faces cover nothing (and never panic).
    ///
    /// The provider is created per call; a host making many calls can build
    /// one `FontisanCoverage` and pass it
    /// to [`Self::fallback_for`] to share its cache.
    pub fn fallback_for_auto(
        &self,
        c: char,
        exclude: Option<&(String, Option<i64>)>,
        language: Option<&str>,
        prefer_sans: Option<bool>,
    ) -> Option<LocatedFont> {
        self.fallback_for_styled_auto(c, exclude, language, prefer_sans)
    }

    /// [`Self::fallback_for_styled`] using the default coverage provider: the
    /// lazy fontisan-rs best-Unicode-cmap ranges with `fontisan-engine`, else
    /// [`NoCoverage`].
    pub fn fallback_for_styled_auto(
        &self,
        c: char,
        exclude: Option<&(String, Option<i64>)>,
        language: Option<&str>,
        prefer_sans: Option<bool>,
    ) -> Option<LocatedFont> {
        let coverage = default_coverage();
        self.fallback_for_styled(c, exclude, language, prefer_sans, &coverage)
    }

    /// The face of `family` (the document's first, regular first) that covers
    /// `c`.
    fn chain_face<C: Coverage>(
        &self,
        family: &str,
        c: char,
        exclude: Option<&(String, Option<i64>)>,
        coverage: &C,
    ) -> Option<LocatedFont> {
        let excluded = |f: &LocatedFont| {
            exclude.is_some_and(|id| f.path == id.0 && f.collection_index == id.1)
        };
        let mut order: Vec<&LocatedFont> = self
            .all_faces()
            .filter(|f| !excluded(f) && f.typographic_family().eq_ignore_ascii_case(family))
            .collect();
        order.sort_by_key(|f| {
            let (italic, weight) = face_traits(f);
            (italic, (weight - 400.0).abs() as i32)
        });
        order.into_iter().find(|f| coverage.covers(f, c)).cloned()
    }

    fn loaded_fallback<C: Coverage>(
        &self,
        c: char,
        exclude: Option<&(String, Option<i64>)>,
        coverage: &C,
    ) -> Option<LocatedFont> {
        let excluded = |f: &LocatedFont| {
            exclude.is_some_and(|id| f.path == id.0 && f.collection_index == id.1)
        };
        // The shared catalog first, the document's own faces last.
        let mut order: Vec<&LocatedFont> = self
            .faces
            .iter()
            .chain(self.own.iter())
            .filter(|f| !excluded(f))
            .collect();
        order.sort_by_key(|f| {
            let (italic, weight) = face_traits(f);
            (
                !f.typographic_family().eq_ignore_ascii_case(FALLBACK_FAMILY),
                italic,
                (weight - 400.0).abs() as i32,
            )
        });
        order.into_iter().find(|f| coverage.covers(f, c)).cloned()
    }

    /// The installed family for `generic` as the catalog names it: the
    /// service's names, then the platform's list, then the other platforms'
    /// lists. The first name that resolves wins.
    pub fn generic_family(
        &self,
        generic: Generic,
        os: crate::env::Os,
        service: &[String],
        sans_service: &[String],
    ) -> Option<String> {
        generic::generic_family(generic, os, service, sans_service, |name| {
            self.canonical_family(name)
        })
    }

    /// Find a face of `family` in `style`, falling back to the nearest style
    /// of the family (by weight and slant). WWS names and style aliases match
    /// as DesignCraft's `find` does.
    pub fn find(&self, family: &str, style: &str) -> Option<LocatedFont> {
        if style.contains('{') {
            return self.find(family, base_style(style));
        }
        if let Some(spec) = indesign_optical_size(style) {
            if let Some(f) = self.optical_size_instance(family, &spec, style) {
                return Some(f);
            }
        }
        let named = |f: &&LocatedFont| f.typographic_family().eq_ignore_ascii_case(family);
        let own: Vec<&LocatedFont> = self.own.iter().filter(named).collect();
        let kept = |f: &&LocatedFont| {
            !own.iter()
                .any(|o| norm(o.typographic_style()) == norm(f.typographic_style()))
        };
        let mut cands: Vec<&LocatedFont> = own
            .iter()
            .copied()
            .chain(self.faces.iter().filter(named).filter(kept))
            .collect();
        // No face of that typographic family: the family may be a WWS name,
        // whose faces carry their WWS style names.
        let by_wws = cands.is_empty();
        if by_wws {
            let aliased = |f: &&LocatedFont| has_wws_family(f, family);
            let own: Vec<&LocatedFont> = self.own.iter().filter(aliased).collect();
            // These faces are told apart by their WWS style names, not their typographic ones.
            let wws_style =
                |f: &LocatedFont| norm(f.wws().map(|(_, s)| s).unwrap_or(f.typographic_style()));
            let kept = |f: &&LocatedFont| !own.iter().any(|o| wws_style(o) == wws_style(f));
            cands = own
                .iter()
                .copied()
                .chain(self.faces.iter().filter(aliased).filter(kept))
                .collect();
        }
        if cands.is_empty() {
            return None;
        }
        let style_of = |f: &LocatedFont| -> String {
            if by_wws {
                norm(f.wws().map(|(_, s)| s).unwrap_or(f.typographic_style()))
            } else {
                norm(f.typographic_style())
            }
        };
        let ns = norm(style);
        // A face's own style name first: another face's legacy subfamily
        // ("Black" faces named "Regular" in their RIBBI family) or localized
        // name must not shadow it.
        if let Some(f) = cands
            .iter()
            .find(|f| style_of(f) == ns)
            .or_else(|| {
                cands.iter().find(|f| {
                    !style.contains('{')
                        && indesign_optical_size(style).is_none()
                        && style_known_as(f).skip(1).any(|alias| norm(alias) == ns)
                })
            })
            .or_else(|| {
                cands
                    .iter()
                    .find(|f| self.special_style_match(f, family, style))
            })
        {
            return Some((*f).clone());
        }
        let (tw, ti) = (style_weight(style), style_italic(style));
        cands
            .iter()
            .min_by(|a, b| {
                let (ia, wa) = face_traits(a);
                let (ib, wb) = face_traits(b);
                let sa = (wa - tw).abs() + if ia != ti { 1000.0 } else { 0.0 };
                let sb = (wb - tw).abs() + if ib != ti { 1000.0 } else { 0.0 };
                sa.total_cmp(&sb)
            })
            .map(|f| (*f).clone())
    }

    /// InDesign's optical size style (`spec` as [`indesign_optical_size`] gives
    /// it) when the font can show it: it has an `opsz` axis and the named
    /// style it starts from is the one asked for, or that style qualified by
    /// an optical size (`Text ExtraBold` for `ExtraBold`) with the same weight
    /// and slant.
    fn optical_size_instance(&self, family: &str, spec: &str, _label: &str) -> Option<LocatedFont> {
        let wanted = base_style(spec);
        if indesign_optical_size(wanted).is_some() {
            return None;
        }
        let base = self.find(family, wanted)?;
        let has_opsz = base.axis_facts.iter().any(|a| a.tag == "opsz")
            || base.variable_axes.iter().any(|tag| tag == "opsz");
        // A family named by its WWS name finds its faces by their WWS style
        // (`Light`, not the typographic `Light Display`), so that is the style
        // to compare.
        let by_wws = !base.typographic_family().eq_ignore_ascii_case(family)
            && has_wws_family(&base, family);
        let base_name = if by_wws {
            base.wws()
                .map(|(_, s)| s)
                .unwrap_or(base.typographic_style())
        } else {
            base.typographic_style()
        };
        // The named style itself, or one qualified by its optical size
        // (`Text ExtraBold`), never a fallback to another weight, slant or
        // width.
        let (b, w) = (norm(base_name), norm(wanted));
        if w.is_empty() {
            return None;
        }
        // What the face adds in front of the style asked for must be an
        // optical size (`Text`, `Display`), not a width (`Cn`, `Condensed`) or
        // anything else.
        const OPTICAL_SIZES: [&str; 12] = [
            "text",
            "display",
            "caption",
            "subheading",
            "subhead",
            "headline",
            "deck",
            "poster",
            "small",
            "micro",
            "title",
            "body",
        ];
        let is_optical_size = |mut q: &str| {
            while !q.is_empty() {
                let Some(rest) = OPTICAL_SIZES.iter().find_map(|x| q.strip_prefix(x)) else {
                    return false;
                };
                q = rest;
            }
            true
        };
        let qualified = b
            .strip_suffix(w.as_str())
            .is_some_and(|q| !q.is_empty() && is_optical_size(q))
            && style_weight(base_name) == style_weight(wanted)
            && style_italic(base_name) == style_italic(wanted);
        if !has_opsz || !(b == w || qualified) {
            return None;
        }
        Some(base)
    }
}

/// The family and style a face is known by: its typographic names, or its WWS
/// names when `by_wws`.
fn known_as(face: &LocatedFont, by_wws: bool) -> Option<(&str, &str)> {
    if by_wws {
        face.wws()
    } else {
        Some((face.typographic_family(), face.typographic_style()))
    }
}

/// Convenience: the best fallback for a missing character, choosing the sans
/// Korean chain when the requested family's name says sans
/// ([`sans_by_name`]).
pub fn prefer_sans_for(family: &str) -> Option<bool> {
    sans_by_name(family)
}

/// Convenience used by callers: whether two style names name the same face
/// (spacing, punctuation and case don't count).
pub fn same_style(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

/// Convenience used by callers: case-insensitive family equality for a
/// [`LocatedFont`]'s typographic family.
pub fn family_matches(face: &LocatedFont, family: &str) -> bool {
    casecmp_eq(face.typographic_family(), family)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(family: &str, style: &str, weight: Option<i32>, italic: Option<bool>) -> LocatedFont {
        LocatedFont {
            path: format!("/fonts/{family}-{style}.ttf").replace(' ', "_"),
            full_name: format!("{family} {style}"),
            family_name: family.to_string(),
            style_type: style.to_string(),
            preferred_family_name: Some(family.to_string()),
            preferred_subfamily_name: Some(style.to_string()),
            weight,
            italic,
            ..LocatedFont::default()
        }
    }

    fn scoped<'a>(own: &'a [LocatedFont], faces: &'a [LocatedFont]) -> ScopedFonts<'a> {
        ScopedFonts::new(own, faces)
    }

    #[test]
    fn canonical_family_resolves_exact_wws_and_alias_names() {
        let mut f = face("Source Sans 3", "Regular", Some(400), Some(false));
        f.wws_family_name = Some("Source Sans 3 Display".to_string());
        f.wws_subfamily_name = Some("Regular".to_string());
        f.family_aliases = vec!["Source Sans Pro".to_string()];
        let faces = [f];

        let scope = scoped(&[], &faces);
        assert_eq!(
            scope.canonical_family("source sans 3").as_deref(),
            Some("Source Sans 3")
        );
        assert_eq!(
            scope.canonical_family("Source Sans 3 Display").as_deref(),
            Some("Source Sans 3 Display")
        );
        assert_eq!(
            scope.canonical_family("Source Sans Pro").as_deref(),
            Some("Source Sans 3")
        );
        assert_eq!(scope.canonical_family("No Such Font"), None);
    }

    #[test]
    fn document_local_names_take_precedence_over_shared_fonts() {
        let own = [face("Source Sans 3", "Regular", Some(400), Some(false))];
        let shared = [
            face("Source Sans 3", "Regular", Some(400), Some(false)),
            face("Inter", "Regular", Some(400), Some(false)),
        ];
        let scope = scoped(&own, &shared);
        let found = scope.face("Source Sans 3", "Regular").face;
        assert_eq!(found.path, own[0].path);
        assert!(scope.has_family("Inter"));
        assert!(scope.has_style("Inter", "Regular"));
        assert!(!scope.has_style("Inter", "Bold"));
    }

    #[test]
    fn face_picks_the_nearest_style_of_the_family() {
        let faces = [
            face("Demo", "Light", Some(300), Some(false)),
            face("Demo", "Bold", Some(700), Some(false)),
            face("Demo", "Bold Italic", Some(700), Some(true)),
        ];
        let scope = scoped(&[], &faces);
        assert_eq!(
            scope.face("Demo", "Medium").face.typographic_style(),
            "Light"
        );
        assert_eq!(
            scope.face("Demo", "SemiBold").face.typographic_style(),
            "Bold"
        );
        assert_eq!(
            scope.face("Demo", "Bold Italic").face.typographic_style(),
            "Bold Italic"
        );
        // An upright request prefers the nearest upright over any italic.
        assert_eq!(
            scope.face("Demo", "Italic").face.typographic_style(),
            "Bold Italic"
        );
        assert!(scope.face("Demo", "Bold Italic").exact_style);
        assert!(!scope.face("Demo", "Medium").exact_style);
    }

    #[test]
    fn exact_face_never_substitutes_another_style_or_family() {
        let faces = [
            face("Demo", "Regular", Some(400), Some(false)),
            face("Other", "Regular", Some(400), Some(false)),
        ];
        let scope = scoped(&[], &faces);
        assert!(scope.exact_face("Demo", "Regular").is_some());
        assert!(scope.exact_face("Demo", "Bold").is_none());
        assert!(scope.exact_face("Missing", "Regular").is_none());
    }

    #[test]
    fn a_substitute_is_still_a_missing_original() {
        let faces = [face("Carlito", "Regular", Some(400), Some(false))];
        let scope = scoped(&[], &faces);
        let sub = scope.substitute_family("Calibri");
        assert_eq!(sub.family, "Carlito");
        assert_eq!(sub.original, "Calibri");
        assert!(sub.original_missing);
        // The invariant: substituting does not make the original present.
        assert!(!scope.has_family("Calibri"));
        let res = scope.face("Calibri", "Regular");
        assert!(res.substituted);
        assert!(res.original_missing);
        assert_eq!(res.face.family_name, "Carlito");
        assert!(!res.exact_family);
        assert!(!res.exact_style);
        // A substitute for an installed original reports original_missing=false.
        let present = scope.substitute_family("Carlito");
        assert!(!present.original_missing);
    }

    #[test]
    fn fallback_is_reported_not_silent() {
        let scope = scoped(&[], &[]);
        let res = scope.face("Missing", "Bold");
        assert!(res.fallback);
        assert!(res.original_missing);
        assert_eq!(res.face.family_name, FALLBACK_FAMILY);
        assert_eq!(res.face.style_type, "Regular");
        assert_eq!(res.face.path, "");
    }

    #[test]
    fn linked_style_toggles_bold_and_italic_and_keeps_width() {
        let faces = [
            face("Demo", "Regular", Some(400), Some(false)),
            face("Demo", "Bold", Some(700), Some(false)),
            face("Demo", "Italic", Some(400), Some(true)),
            face("Demo", "Bold Italic", Some(700), Some(true)),
            face("Demo Condensed", "Regular", Some(400), Some(false)),
            face("Demo Condensed", "Bold", Some(700), Some(false)),
        ];
        let scope = scoped(&[], &faces);
        assert_eq!(
            scope
                .linked_style("Demo", "Regular", Some(true), None)
                .as_deref(),
            Some("Bold")
        );
        assert_eq!(
            scope
                .linked_style("Demo", "Regular", None, Some(true))
                .as_deref(),
            Some("Italic")
        );
        assert_eq!(
            scope
                .linked_style("Demo", "Italic", Some(true), None)
                .as_deref(),
            Some("Bold Italic")
        );
        assert_eq!(
            scope
                .linked_style("Demo", "Bold Italic", Some(false), None)
                .as_deref(),
            Some("Italic")
        );
        assert_eq!(
            scope.linked_style("No Such", "Regular", Some(true), None),
            None
        );
    }

    #[test]
    fn styles_lists_regular_first_then_by_weight() {
        let faces = [
            face("Demo", "Bold", Some(700), Some(false)),
            face("Demo", "Light", Some(300), Some(false)),
            face("Demo", "Regular", Some(400), Some(false)),
            face("Demo", "Italic", Some(400), Some(true)),
        ];
        let scope = scoped(&[], &faces);
        assert_eq!(
            scope.styles("Demo"),
            vec!["Light", "Regular", "Bold", "Italic"]
        );
        assert_eq!(scope.traits_of("Demo", "Bold"), (700.0, false));
        assert_eq!(scope.traits_of("Demo", "Italic"), (400.0, true));
        assert_eq!(scope.traits_of("Demo", "Mystery"), (400.0, false));
    }

    #[test]
    fn wws_names_resolve_a_family_and_its_styles() {
        let mut regular = face("Kepler Std", "Regular Display", Some(400), Some(false));
        regular.wws_family_name = Some("Kepler Std Display".to_string());
        regular.wws_subfamily_name = Some("Regular".to_string());
        let mut bold = face("Kepler Std", "Bold Display", Some(700), Some(false));
        bold.wws_family_name = Some("Kepler Std Display".to_string());
        bold.wws_subfamily_name = Some("Bold".to_string());
        let faces = [regular, bold];
        let scope = scoped(&[], &faces);
        assert!(scope.has_family("Kepler Std Display"));
        assert!(scope.has_style("Kepler Std Display", "Bold"));
        assert_eq!(
            scope
                .exact_face("Kepler Std Display", "Bold")
                .map(|f| f.typographic_style().to_string()),
            Some("Bold Display".to_string())
        );
        assert_eq!(scope.styles("Kepler Std Display"), vec!["Regular", "Bold"]);
    }

    #[test]
    fn axis_styles_match_a_variable_face_only() {
        let mut variable = face("Var Family", "Regular", Some(400), Some(false));
        variable.variable_font = true;
        variable.axis_facts = vec![AxisFact {
            tag: "wght".to_string(),
            name: "Weight".to_string(),
            min: 100.0,
            default: 400.0,
            max: 900.0,
        }];
        let static_face = face("Static Family", "Regular", Some(400), Some(false));
        let faces = [variable, static_face];
        let scope = scoped(&[], &faces);

        assert!(scope.has_style("Var Family", "Regular {wght:650}"));
        assert!(scope
            .exact_face("Var Family", "Regular {wght:650}")
            .is_some());
        assert_eq!(scope.axes("Var Family", "Regular").len(), 1);
        assert_eq!(scope.axes("Var Family", "Regular")[0].tag, "wght");
        assert!(scope.axes("Static Family", "Regular").is_empty());
        assert!(!scope.has_style("Static Family", "Regular {wght:650}"));
        assert!(scope
            .exact_face("Static Family", "Regular {wght:650}")
            .is_none());
    }

    #[test]
    fn postscript_names_resolve_family_and_style() {
        let mut f = face("Myriad Pro", "Regular", Some(400), Some(false));
        f.postscript_name = Some("MyriadPro-Regular".to_string());
        let faces = [f];
        let scope = scoped(&[], &faces);
        assert_eq!(
            scope.postscript_face("myriadpro-regular"),
            Some(("Myriad Pro".to_string(), "Regular".to_string()))
        );
        assert_eq!(scope.postscript_face("NoSuch-Regular"), None);
    }

    #[test]
    fn alternate_names_strip_layout_app_suffixes() {
        let faces = [face("Minion Pro", "Regular", Some(400), Some(false))];
        let scope = scoped(&[], &faces);
        assert!(scope.has_family("Minion Pro (OTF)"));
        assert!(scope.has_family("$ID/Minion Pro"));
        assert!(scope.has_family(" Minion Pro "));
        // canonical_family is exact/WWS/alias only; alternate names are applied
        // by has_family, face and exact_face.
        assert_eq!(scope.canonical_family("Minion Pro (OTF)"), None);
        let resolved = scope.face("Minion Pro (OTF)", "Regular");
        assert_eq!(resolved.face.family_name, "Minion Pro");
        assert!(resolved.exact_family);
        assert!(resolved.exact_style);
    }

    #[test]
    fn families_and_infos_are_sorted_and_deduplicated() {
        let mut jp = face("Noto Serif JP", "Regular", Some(400), Some(false));
        jp.group = Some(FontGroup::Japanese);
        jp.native_name = Some("Noto Serif JP".to_string());
        let faces = [
            face("Inter", "Regular", Some(400), Some(false)),
            jp,
            face("inter", "Bold", Some(700), Some(false)),
        ];
        let scope = scoped(&[], &faces);
        assert_eq!(scope.families(), vec!["Inter", "Noto Serif JP"]);
        let infos = scope.family_infos();
        assert_eq!(infos.len(), 2);
        assert_eq!(infos[0].family, "Inter");
        assert_eq!(infos[0].group, FontGroup::Western);
        assert_eq!(infos[1].group, FontGroup::Japanese);
        assert_eq!(infos[1].native.as_deref(), Some("Noto Serif JP"));
    }

    fn coverage_row(
        face: &LocatedFont,
        ranges: &[(u32, u32)],
    ) -> (String, Option<i64>, Vec<(u32, u32)>) {
        (face.path.clone(), face.collection_index, ranges.to_vec())
    }

    #[test]
    fn fallback_for_uses_the_cjk_chain_first() {
        let latin = face("Inter", "Regular", Some(400), Some(false));
        let jp = face("Noto Serif JP", "Regular", Some(400), Some(false));
        let faces = [latin.clone(), jp.clone()];
        let coverage = RangeCoverage::new(vec![
            coverage_row(&latin, &[(0x41, 0x5A)]),
            coverage_row(&jp, &[(0x3040, 0x30FF)]),
        ]);
        let scope = scoped(&[], &faces);
        let found = scope
            .fallback_for('あ', Some(&latin.face_id()), None, None, &coverage)
            .expect("Japanese chain finds the JP face");
        assert_eq!(found.family_name, "Noto Serif JP");
        // Coverage missing: no fallback.
        assert!(scope
            .fallback_for('あ', Some(&latin.face_id()), None, None, &NoCoverage)
            .is_none());
    }

    #[test]
    fn loaded_fallback_prefers_the_fallback_family() {
        let inter = face("Inter", "Regular", Some(400), Some(false));
        let fallback = face(FALLBACK_FAMILY, "Regular", Some(400), Some(false));
        let faces = [inter.clone(), fallback.clone()];
        let coverage = RangeCoverage::new(vec![
            coverage_row(&inter, &[(0x41, 0x5A)]),
            coverage_row(&fallback, &[(0x41, 0x5A), (0x2500, 0x257F)]),
        ]);
        let scope = scoped(&[], &faces);
        let found = scope
            .fallback_for('─', Some(&inter.face_id()), None, None, &coverage)
            .expect("fallback family covers the character");
        assert_eq!(found.family_name, FALLBACK_FAMILY);
    }

    #[test]
    fn replacement_face_prefers_a_candidate_that_covers_more_characters() {
        let missing = face("Missing", "Regular", Some(400), Some(false));
        let serif = face("Source Serif 4", "Regular", Some(400), Some(false));
        let sans = face(FALLBACK_FAMILY, "Regular", Some(400), Some(false));
        let faces = [serif.clone(), sans.clone()];
        let coverage = RangeCoverage::new(vec![
            coverage_row(&serif, &[(0x41, 0x42)]),
            coverage_row(&sans, &[(0x41, 0x42), (0x43, 0x43)]),
        ]);
        let scope = scoped(&[], &faces);
        let chars: Vec<char> = "ABC".chars().collect();
        let chosen = scope.replacement_face("Missing", "Regular", &chars, &coverage);
        assert_eq!(chosen.family_name, FALLBACK_FAMILY);
        // With equal coverage the preferred substitute is kept.
        let cjk_chars: Vec<char> = "字".chars().collect();
        let best = scope.replacement_face("Missing", "Regular", &cjk_chars, &NoCoverage);
        assert_eq!(best.family_name, FALLBACK_FAMILY);
        assert_eq!(missing.family_name, "Missing");
    }

    #[test]
    fn auto_fallback_and_replacement_need_no_caller_coverage_and_never_panic() {
        // Synthetic paths don't exist: the default provider (fontisan's lazy
        // provider with `fontisan-engine`, else `NoCoverage`) covers nothing.
        let missing = face("Missing", "Regular", Some(400), Some(false));
        let other = face("Inter", "Regular", Some(400), Some(false));
        let faces = [missing.clone(), other];
        let scope = scoped(&[], &faces);

        assert!(scope
            .fallback_for_auto('あ', Some(&missing.face_id()), None, None)
            .is_none());
        assert!(scope
            .fallback_for_styled_auto('A', None, Some("en"), Some(false))
            .is_none());

        let chars: Vec<char> = "AB".chars().collect();
        let chosen = scope.replacement_face_auto("Missing", "Regular", &chars);
        assert_eq!(chosen.family_name, "Missing");
        assert_eq!(missing.family_name, "Missing");
    }

    #[test]
    fn generic_family_resolution_tries_platform_lists_in_order() {
        let faces = [
            face("Noto Sans", "Regular", Some(400), Some(false)),
            face("Helvetica", "Regular", Some(400), Some(false)),
        ];
        let scope = scoped(&[], &faces);
        assert_eq!(
            scope
                .generic_family(Generic::SansSerif, crate::env::Os::MacOs, &[], &[])
                .as_deref(),
            Some("Helvetica")
        );
        assert_eq!(
            scope
                .generic_family(Generic::SansSerif, crate::env::Os::Unix, &[], &[])
                .as_deref(),
            Some("Noto Sans")
        );
        assert_eq!(
            scope.generic_family(Generic::Serif, crate::env::Os::Unix, &[], &[]),
            None
        );
    }

    #[test]
    fn optical_size_style_resolves_only_with_an_opsz_axis() {
        let mut display = face("Kepler Std", "Light", Some(300), Some(false));
        display.wws_family_name = Some("Kepler Std Display".to_string());
        display.wws_subfamily_name = Some("Light".to_string());
        display.axis_facts = vec![AxisFact {
            tag: "opsz".to_string(),
            name: "Optical Size".to_string(),
            min: 6.0,
            default: 12.0,
            max: 72.0,
        }];
        display.variable_font = true;
        let faces = [display];
        let scope = scoped(&[], &faces);
        assert_eq!(
            scope
                .face("Kepler Std Display", "Optical Size-37.860 Light")
                .face
                .typographic_style(),
            "Light"
        );
        assert!(scope.has_style("Kepler Std Display", "Optical Size-37.860 Light"));
        assert!(scope
            .exact_face("Kepler Std Display", "Optical Size-37.860 Light")
            .is_some());
    }
}
