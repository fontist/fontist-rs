//! Generic families: the installed family to use for `sans-serif`, `serif`,
//! `monospace` or `system-ui` text when a caller has no family name, or the
//! name it has is not installed.
//!
//! Adapted from `craft-font-catalog`'s `generic.rs` (storytold/craft-libs,
//! `crates/font-catalog/src/generic.rs`, rev
//! 80903f65e3bde87b7fceca75753fa21a24e124ee; MIT OR Apache-2.0, Copyright
//! (c) 2026 ArtCraft Team and the Craft contributors).

use crate::env::Os;

/// A generic family, as CSS names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Generic {
    /// `sans-serif`.
    SansSerif,
    /// `serif`.
    Serif,
    /// `monospace`.
    Monospace,
    /// `system-ui`: the face the platform draws its own interface with.
    SystemUi,
}

impl Generic {
    /// Every generic family.
    pub const ALL: [Generic; 4] = [
        Generic::SansSerif,
        Generic::Serif,
        Generic::Monospace,
        Generic::SystemUi,
    ];

    /// The CSS keyword (`sans-serif`, `serif`, `monospace`, `system-ui`).
    pub fn css_name(self) -> &'static str {
        match self {
            Generic::SansSerif => "sans-serif",
            Generic::Serif => "serif",
            Generic::Monospace => "monospace",
            Generic::SystemUi => "system-ui",
        }
    }

    /// Parse a CSS generic family keyword.
    pub fn from_css_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "sans-serif" | "sans" => Some(Generic::SansSerif),
            "serif" => Some(Generic::Serif),
            "monospace" => Some(Generic::Monospace),
            "system-ui" => Some(Generic::SystemUi),
            _ => None,
        }
    }
}

/// The platforms in the order their lists are tried after the catalog's own.
const OSES: [Os; 4] = [Os::Windows, Os::MacOs, Os::Unix, Os::Haiku];

/// The families tried for `generic` on `os`, most likely first.
pub fn names(generic: Generic, os: Os) -> &'static [&'static str] {
    match (generic, os) {
        (Generic::SansSerif, Os::Windows) => &["Arial", "Segoe UI", "Tahoma", "Verdana"],
        (Generic::SansSerif, Os::MacOs) => &["Helvetica", "Helvetica Neue", "Arial"],
        (Generic::SansSerif, Os::Unix) => &[
            "DejaVu Sans",
            "Noto Sans",
            "Liberation Sans",
            "Cantarell",
            "Ubuntu",
            "FreeSans",
        ],
        (Generic::SansSerif, Os::Haiku) => &["Noto Sans", "DejaVu Sans"],
        (Generic::Serif, Os::Windows) => &["Times New Roman", "Cambria", "Georgia"],
        (Generic::Serif, Os::MacOs) => &["Times", "Times New Roman", "New York"],
        (Generic::Serif, Os::Unix) => &[
            "DejaVu Serif",
            "Noto Serif",
            "Liberation Serif",
            "FreeSerif",
        ],
        (Generic::Serif, Os::Haiku) => &["Noto Serif", "DejaVu Serif"],
        (Generic::Monospace, Os::Windows) => &["Consolas", "Cascadia Mono", "Courier New"],
        (Generic::Monospace, Os::MacOs) => {
            &["Menlo", "SF Mono", "Monaco", "Courier", "Courier New"]
        }
        (Generic::Monospace, Os::Unix) => &[
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "Liberation Mono",
            "FreeMono",
        ],
        (Generic::Monospace, Os::Haiku) => &["Noto Sans Mono", "DejaVu Sans Mono"],
        (Generic::SystemUi, Os::Windows) => &["Segoe UI", "Tahoma"],
        (Generic::SystemUi, Os::MacOs) => &[
            ".SF NS",
            "SF Pro",
            "SF Pro Text",
            "Helvetica Neue",
            "Lucida Grande",
        ],
        (Generic::SystemUi, Os::Unix) => &["Cantarell", "Ubuntu", "Noto Sans", "DejaVu Sans"],
        (Generic::SystemUi, Os::Haiku) => &["Noto Sans"],
        (_, Os::None) => &[],
    }
}

/// The names a generic family resolution tries, in order: the font service's
/// (`service`) and the list for `os`, then the other platforms' lists. For
/// [`Generic::SystemUi`], the font service's and `os`'s sans-serif names
/// (`sans_service`) come before the other platforms' lists, and their
/// sans-serif lists come last.
pub fn candidates<'a>(
    generic: Generic,
    os: Os,
    service: &'a [String],
    sans_service: &'a [String],
) -> Vec<&'a str> {
    let others = |generic: Generic| {
        OSES.into_iter()
            .filter(move |o| *o != os)
            .flat_map(move |o| names(generic, o).iter().copied())
    };
    let mut out: Vec<&str> = service
        .iter()
        .map(String::as_str)
        .chain(names(generic, os).iter().copied())
        .collect();
    if generic == Generic::SystemUi {
        out.extend(
            sans_service
                .iter()
                .map(String::as_str)
                .chain(names(Generic::SansSerif, os).iter().copied()),
        );
        out.extend(others(generic).chain(others(Generic::SansSerif)));
    } else {
        out.extend(others(generic));
    }
    out
}

/// The installed family for `generic`, as the catalog names it: the first
/// candidate that resolves through `resolve` (which returns the catalog's
/// canonical family name for a family, or `None`). A fixed list for `os`
/// comes first, then the other platforms' lists; `SystemUi` tries the
/// sans-serif lists too.
pub fn generic_family<F>(
    generic: Generic,
    os: Os,
    service: &[String],
    sans_service: &[String],
    resolve: F,
) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    candidates(generic, os, service, sans_service)
        .into_iter()
        .find_map(&resolve)
}
