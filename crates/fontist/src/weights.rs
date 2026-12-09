//! Numeric font-weight resolution, mirroring the Ruby gem's
//! `Fontist::Weights` (fontist/fontist#575): the canonical CSS name mapping
//! is the Tier-2 fallback under a style's own OS/2 value and any formula
//! declaration.

/// CSS font-weight keywords to numeric weights (CSS Fonts Level 3 absolute
/// keyword mappings). Tokens are matched case-insensitively against the
/// words of a style name; "italic"/"oblique" carry no weight and are
/// skipped. Names outside this table ("Book", "Text", vendor inventions)
/// have no canonical number by definition.
pub const CANONICAL: &[(&str, i32)] = &[
    ("thin", 100),
    ("hairline", 100),
    ("extra light", 200),
    ("extralight", 200),
    ("ultra light", 200),
    ("ultralight", 200),
    ("light", 300),
    ("regular", 400),
    ("normal", 400),
    ("medium", 500),
    ("semi bold", 600),
    ("semibold", 600),
    ("demi bold", 600),
    ("demibold", 600),
    ("bold", 700),
    ("extra bold", 800),
    ("extrabold", 800),
    ("ultra bold", 800),
    ("ultrabold", 800),
    ("black", 900),
    ("heavy", 900),
];

const NON_WEIGHT_TOKENS: [&str; 2] = ["italic", "oblique"];

fn lookup(name: &str) -> Option<i32> {
    CANONICAL
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
}

/// Canonical CSS number for a style name ("Bold Italic" -> 700), or `None`
/// when the name carries no canonical weight keyword.
pub fn canonical_for(style_name: &str) -> Option<i32> {
    let lowercased = style_name.to_lowercase();
    let words: Vec<&str> = lowercased
        .split_whitespace()
        .filter(|w| !NON_WEIGHT_TOKENS.contains(w))
        .collect();

    if words.is_empty() {
        return None;
    }

    let joined = words.join(" ");
    if let Some(number) = lookup(&joined) {
        return Some(number);
    }

    words.iter().find_map(|w| lookup(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_canonical_names() {
        assert_eq!(canonical_for("Regular"), Some(400));
        assert_eq!(canonical_for("Bold Italic"), Some(700));
        assert_eq!(canonical_for("SemiBold"), Some(600));
        assert_eq!(canonical_for("ExtraBold"), Some(800));
        assert_eq!(canonical_for("Ultra Light"), Some(200));
        assert_eq!(canonical_for("Heavy"), Some(900));
    }

    #[test]
    fn skips_italic_and_oblique_tokens() {
        assert_eq!(canonical_for("SemiBold Italic"), Some(600));
        assert_eq!(canonical_for("Oblique"), None);
    }

    #[test]
    fn vendor_names_have_no_canonical_number() {
        assert_eq!(canonical_for("Book"), None);
        assert_eq!(canonical_for("Text"), None);
        assert_eq!(canonical_for("Retina"), None);
    }
}
