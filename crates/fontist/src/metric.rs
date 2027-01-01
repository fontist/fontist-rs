//! Metric-compatible and otherwise substitutable family candidates.
//!
//! Two tables, kept apart like their sources:
//!
//! - [`metric_family_candidates`]: metric-compatible open candidates for a
//!   named family, in preference order (adapted from `craft-font-catalog`'s
//!   `metric.rs`, storytold/craft-libs rev
//!   80903f65e3bde87b7fceca75753fa21a24e124ee; MIT OR Apache-2.0).
//! - [`substitute_candidates`]: the wider substitute policy table adapted from
//!   DesignCraft's `ScopedFonts::substitute_family` (`crates/fonts/src/fontdb/
//!   scoped.rs`, storytold/designcraft main f141dd47; MIT OR Apache-2.0,
//!   Copyright (c) 2026 ArtCraft Team and the DesignCraft contributors).
//!
//! Calling either does not change the catalog's own family or style matching:
//! a substitute is still a missing original ([`crate::scoped::ScopedFonts::
//! has_family`] stays false for the requested name).

/// The metrics-compatible candidates for a named family, in preference order.
pub fn metric_family_candidates(family: &str) -> &'static [&'static str] {
    const CANDIDATES: &[(&str, &[&str])] = &[
        ("Calibri", &["Carlito"]),
        ("Arial", &["Liberation Sans"]),
        ("Times New Roman", &["Liberation Serif"]),
        ("Courier New", &["Liberation Mono"]),
        ("Cambria", &["Caladea"]),
    ];
    let family = family.trim();
    CANDIDATES
        .iter()
        .find_map(|(name, candidates)| name.eq_ignore_ascii_case(family).then_some(*candidates))
        .unwrap_or_default()
}

/// The family a caller falls back to when nothing requested is installed
/// (DesignCraft's UI sans).
pub const FALLBACK_FAMILY: &str = "Source Sans 3";

/// The substitute families tried for `family`, in preference order.
pub fn substitute_candidates(family: &str) -> &'static [&'static str] {
    let lower = family.to_lowercase();
    match lower.as_str() {
        "calibri" | "calibri light" => &["Carlito", "Liberation Sans"],
        "cambria" | "cambria math" => &["Caladea", "Liberation Serif"],
        "arial" | "helvetica" => &["Liberation Sans", "Arial", "Helvetica"],
        "times new roman" | "times" => &["Liberation Serif", "Times New Roman", "Times"],
        "courier new" | "courier" => &["Liberation Mono", "Courier New", "Courier"],
        _ if lower.contains("arabic") || lower.contains("naskh") => {
            &["Amiri", "Noto Naskh Arabic", "Geeza Pro"]
        }
        // Adobe's Japanese and Latin faces (not installed without a Creative
        // Cloud licence) fall back to their open-source counterparts: Source
        // Han / Noto CJK are Adobe-Google's, Source Serif / Sans are Adobe's
        // own answers to Minion and Myriad.
        _ if family.contains("明朝")
            || (lower.starts_with("koz") && lower.contains("min"))
            || lower.starts_with("ryumin") =>
        {
            &[
                "Source Han Serif JP",
                "Noto Serif JP",
                "Noto Serif CJK JP",
                "Hiragino Mincho ProN",
                "YuMincho",
                "Yu Mincho",
                "BIZ UDMincho",
                "MS Mincho",
            ]
        }
        _ if family.contains("ゴシック")
            || lower.starts_with("koz")
            || lower.starts_with("gothicbbb") =>
        {
            &[
                "Source Han Sans JP",
                "Noto Sans JP",
                "Noto Sans CJK JP",
                "Hiragino Sans",
                "Yu Gothic",
                "BIZ UDPGothic",
                "MS Gothic",
            ]
        }
        _ if lower.starts_with("minion") => {
            &["Source Serif 4", "Source Serif Pro", "Liberation Serif"]
        }
        _ if lower.starts_with("myriad") => {
            &["Source Sans 3", "Source Sans Pro", "Liberation Sans"]
        }
        _ if family.contains('楷') => &["Kaiti SC", "STKaiti", "KaiTi", "Songti SC"],
        _ if family.contains("仿宋") => &["STFangsong", "FangSong", "Songti SC"],
        _ if family.contains('宋') => &["Songti SC", "Noto Serif CJK SC", "SimSun"],
        _ if family.contains('黑') || family.contains("雅黑") => {
            &["PingFang SC", "Noto Sans CJK SC", "Microsoft YaHei"]
        }
        _ if family
            .chars()
            .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) =>
        {
            &["Songti SC", "Noto Serif CJK SC", "PingFang SC"]
        }
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_candidates_match_case_insensitively_and_trim() {
        assert_eq!(metric_family_candidates("calibri"), &["Carlito"]);
        assert_eq!(metric_family_candidates("  Arial "), &["Liberation Sans"]);
        assert!(metric_family_candidates("No Such Font").is_empty());
    }

    #[test]
    fn substitute_candidates_follow_the_designcraft_table() {
        assert_eq!(
            substitute_candidates("Calibri Light"),
            &["Carlito", "Liberation Sans"]
        );
        assert_eq!(
            substitute_candidates("Minion Pro"),
            &["Source Serif 4", "Source Serif Pro", "Liberation Serif"]
        );
        assert_eq!(
            substitute_candidates("Myriad Pro"),
            &["Source Sans 3", "Source Sans Pro", "Liberation Sans"]
        );
        assert_eq!(
            substitute_candidates("Noto Sans Arabic"),
            &["Amiri", "Noto Naskh Arabic", "Geeza Pro"]
        );
        assert_eq!(
            substitute_candidates("小塚明朝 Pro"),
            &[
                "Source Han Serif JP",
                "Noto Serif JP",
                "Noto Serif CJK JP",
                "Hiragino Mincho ProN",
                "YuMincho",
                "Yu Mincho",
                "BIZ UDMincho",
                "MS Mincho",
            ]
        );
        // A Han ideograph with no other rule falls to the CJK serif list.
        assert_eq!(
            substitute_candidates("测试字体"),
            &["Songti SC", "Noto Serif CJK SC", "PingFang SC"]
        );
        assert!(substitute_candidates("Inter").is_empty());
    }
}
