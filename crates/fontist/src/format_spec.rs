//! Format requirements for font installation and lookup, mirroring
//! `Fontist::FormatSpec`: format selection, variable axes selection, the
//! static/variable preference (`variable:`, `prefer_variable:`,
//! `all_variants:`), the weights request, and the font-operation options
//! carried through the pipeline.
//!
//! The static/variable preference is the contract the manifest locate
//! selection and the installer read (fontist/fontist#601, #591):
//! `variable: None` is "any", `Some(true)` requests variable files,
//! `Some(false)` requests static cuts; `prefer_variable` and non-empty
//! `variable_axes` also request a variable file, and `all_variants` keeps
//! every file.

use serde::{Deserialize, Serialize};

/// `variable_axes` input as the Ruby API accepts it: a list or a
/// comma-separated string (`FormatSpec.parse_variable_axes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VariableAxesInput {
    List(Vec<String>),
    Text(String),
}

impl From<Vec<String>> for VariableAxesInput {
    fn from(value: Vec<String>) -> Self {
        Self::List(value)
    }
}

impl From<&[&str]> for VariableAxesInput {
    fn from(value: &[&str]) -> Self {
        Self::List(value.iter().map(|s| (*s).to_string()).collect())
    }
}

impl From<String> for VariableAxesInput {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for VariableAxesInput {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

/// The option bag `FormatSpec.from_options` accepts. The flag fields map
/// to the Ruby options hash: `variable` is `:variable`, `static_only` is
/// `:static`, `both` is `:both`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatSpecOptions {
    pub format: Option<String>,
    pub variable_axes: Option<VariableAxesInput>,
    pub prefer_variable: bool,
    /// Explicit `--variable`: requests variable files.
    pub variable: bool,
    /// Explicit `--static`: requests static cuts.
    pub static_only: bool,
    /// `--both`: install both static and variable variants.
    pub both: bool,
    pub prefer_format: Option<String>,
    pub transcode_path: Option<String>,
    pub keep_original: Option<bool>,
    pub collection_index: Option<i64>,
    pub weights: Option<Vec<i32>>,
    pub subset_unicodes: Option<String>,
    pub subset_text: Option<String>,
    pub instance: Option<String>,
    pub fallback_to_original: bool,
}

/// One spec's format constraints, mirroring `Fontist::FormatSpec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatSpec {
    pub format: Option<String>,
    pub variable_axes: Option<Vec<String>>,
    pub prefer_variable: bool,
    /// `None` = any, `Some(true)` = variable only, `Some(false)` = static only.
    pub variable: Option<bool>,
    /// Install both static and variable variants in one call (`--both`).
    pub all_variants: bool,
    pub prefer_format: Option<String>,
    pub transcode_path: Option<String>,
    pub keep_original: bool,
    pub collection_index: Option<i64>,
    pub subset_unicodes: Option<String>,
    pub subset_text: Option<String>,
    /// Static instance of a variable font: "wght=300,wdth=90".
    pub instance: Option<String>,
    /// Numeric weights the family must offer as static cuts, whatever its
    /// formula ships: each missing one is instanced from the variable file.
    pub weights: Vec<i32>,
    pub fallback_to_original: bool,
}

impl Default for FormatSpec {
    fn default() -> Self {
        Self {
            format: None,
            variable_axes: None,
            prefer_variable: false,
            variable: None,
            all_variants: false,
            prefer_format: None,
            transcode_path: None,
            keep_original: true,
            collection_index: None,
            subset_unicodes: None,
            subset_text: None,
            instance: None,
            weights: Vec::new(),
            fallback_to_original: false,
        }
    }
}

/// The derived predicates of one spec, mirroring the Ruby predicates of
/// `Fontist::FormatSpec` (`has_constraints?`, `variable_requested?`,
/// `static_requested?`, `subset_requested?`, `instance_requested?`,
/// `specific_collection_index?`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatSpecFlags {
    pub has_constraints: bool,
    pub variable_requested: bool,
    pub static_requested: bool,
    pub subset_requested: bool,
    pub instance_requested: bool,
    pub specific_collection_index: bool,
}

impl FormatSpec {
    /// Ruby's `FormatSpec.from_options(options = {})`: explicit
    /// `variable`/`static` flags win over the legacy `prefer_variable`;
    /// `prefer_variable` is ignored when an explicit preference is set.
    pub fn from_options(options: &FormatSpecOptions) -> Self {
        let preference = if options.variable {
            Some(true)
        } else if options.static_only {
            Some(false)
        } else {
            None
        };
        Self {
            format: options.format.clone(),
            variable_axes: Self::parse_variable_axes(options.variable_axes.clone()),
            prefer_variable: preference.is_none() && options.prefer_variable,
            variable: preference,
            all_variants: options.both,
            prefer_format: options.prefer_format.clone(),
            transcode_path: options.transcode_path.clone(),
            keep_original: options.keep_original.unwrap_or(true),
            collection_index: options.collection_index,
            subset_unicodes: options.subset_unicodes.clone(),
            subset_text: options.subset_text.clone(),
            instance: options.instance.clone(),
            weights: options.weights.clone().unwrap_or_default(),
            fallback_to_original: options.fallback_to_original,
        }
    }

    /// Ruby's `FormatSpec.parse_variable_axes`: `None` stays `None`; a list
    /// is kept; a comma-separated string splits with each part stripped.
    pub fn parse_variable_axes(value: Option<VariableAxesInput>) -> Option<Vec<String>> {
        match value {
            None => None,
            Some(VariableAxesInput::List(list)) => Some(list),
            Some(VariableAxesInput::Text(text)) => {
                if text.is_empty() {
                    return Some(Vec::new());
                }
                // Ruby's String#split(",") drops trailing empty fields but
                // keeps interior ones; each part is then stripped.
                let mut parts: Vec<&str> = text.split(',').collect();
                while parts.last() == Some(&"") {
                    parts.pop();
                }
                Some(
                    parts
                        .into_iter()
                        .map(|part| part.trim().to_string())
                        .collect(),
                )
            }
        }
    }

    /// Whether any format constraint is specified.
    pub fn has_constraints(&self) -> bool {
        self.format.is_some()
            || !self.axes().is_empty()
            || self.prefer_variable
            || self.variable.is_some()
            || self.all_variants
            || self.prefer_format.is_some()
    }

    /// Whether a variable font is requested.
    pub fn variable_requested(&self) -> bool {
        self.variable == Some(true) || !self.axes().is_empty() || self.prefer_variable
    }

    /// Whether a static font is requested.
    pub fn static_requested(&self) -> bool {
        self.variable == Some(false)
    }

    /// The variable axes, never `None` (Ruby's `Array(variable_axes)`).
    pub fn axes(&self) -> &[String] {
        self.variable_axes.as_deref().unwrap_or(&[])
    }

    /// Whether a transcode might be needed: a format was requested that the
    /// available formats do not include.
    pub fn needs_transcode(&self, available_formats: &[String]) -> bool {
        match &self.format {
            None => false,
            Some(format) => !available_formats
                .iter()
                .any(|available| available == format),
        }
    }

    /// Whether a subset of characters was requested.
    pub fn subset_requested(&self) -> bool {
        !(self
            .subset_unicodes
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
            && self.subset_text.as_deref().unwrap_or("").is_empty())
    }

    /// Whether a static instance of a variable font was requested.
    pub fn instance_requested(&self) -> bool {
        !self.instance.as_deref().unwrap_or("").trim().is_empty()
    }

    /// Whether a specific collection index was requested.
    pub fn specific_collection_index(&self) -> bool {
        self.collection_index.is_some()
    }

    /// Axis coordinates of the requested instance: `[("wght", 300.0)]`
    /// (Ruby's `FontOperations::Instance.parse`).
    pub fn instance_coordinates(&self) -> Result<Vec<(String, f64)>, String> {
        parse_instance_coordinates(self.instance.as_deref().unwrap_or(""))
    }

    /// The derived predicates over this spec.
    pub fn flags(&self) -> FormatSpecFlags {
        FormatSpecFlags {
            has_constraints: self.has_constraints(),
            variable_requested: self.variable_requested(),
            static_requested: self.static_requested(),
            subset_requested: self.subset_requested(),
            instance_requested: self.instance_requested(),
            specific_collection_index: self.specific_collection_index(),
        }
    }
}

/// Ruby's `FontOperations::Instance.parse`: `"wght=300,wdth=90"` to
/// `[("wght", 300.0), ("wdth", 90.0)]`, preserving first-seen tag order
/// (a repeated tag keeps the last value, like Ruby's `to_h`). A malformed
/// pair is `Err` with Ruby's `InstanceError` message.
pub fn parse_instance_coordinates(value: &str) -> Result<Vec<(String, f64)>, String> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for pair in value
        .split(',')
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
    {
        let (tag, number) = pair.split_once('=').ok_or_else(|| invalid_instance(pair))?;
        if !valid_axis_tag(tag) || !valid_instance_number(number) {
            return Err(invalid_instance(pair));
        }
        let coordinate: f64 = number.parse().map_err(|_| invalid_instance(pair))?;
        match out.iter_mut().find(|(existing, _)| existing == tag) {
            Some(entry) => entry.1 = coordinate,
            None => out.push((tag.to_string(), coordinate)),
        }
    }
    Ok(out)
}

fn invalid_instance(pair: &str) -> String {
    format!("Invalid instance '{pair}'. Use e.g. wght=300,wdth=90")
}

/// `\A[A-Za-z][A-Za-z0-9 ]{2,3}\z`: a three- or four-character axis tag.
fn valid_axis_tag(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    (bytes.len() == 3 || bytes.len() == 4)
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b' ')
}

/// `\A-?\d+(\.\d+)?\z`.
fn valid_instance_number(number: &str) -> bool {
    let digits = number.strip_prefix('-').unwrap_or(number);
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let all_digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    all_digits(whole) && fraction.is_none_or(all_digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_options_honors_explicit_static_and_variable_flags() {
        let spec = FormatSpec::from_options(&FormatSpecOptions {
            variable_axes: Some("wght, wdth".into()),
            prefer_variable: true,
            ..FormatSpecOptions::default()
        });
        assert_eq!(spec.format, None);
        assert_eq!(spec.axes(), &["wght".to_string(), "wdth".to_string()]);
        assert!(spec.prefer_variable);
        assert!(spec.variable_requested());
        assert!(!spec.static_requested());
        assert!(spec.keep_original);

        let static_spec = FormatSpec::from_options(&FormatSpecOptions {
            prefer_variable: true,
            static_only: true,
            ..FormatSpecOptions::default()
        });
        assert_eq!(static_spec.variable, Some(false));
        assert!(!static_spec.prefer_variable);
        assert!(static_spec.static_requested());
        assert!(!static_spec.variable_requested());
        assert!(static_spec.has_constraints());

        let variable_spec = FormatSpec::from_options(&FormatSpecOptions {
            variable: true,
            static_only: true,
            ..FormatSpecOptions::default()
        });
        assert_eq!(variable_spec.variable, Some(true));
    }

    #[test]
    fn constraints_and_variable_requests_follow_the_ruby_predicates() {
        assert!(!FormatSpec::default().has_constraints());
        assert!(!FormatSpec::default().variable_requested());

        let with_format = FormatSpec {
            format: Some("woff2".into()),
            ..FormatSpec::default()
        };
        assert!(with_format.has_constraints());
        assert!(!with_format.variable_requested());

        let with_axes = FormatSpec {
            variable_axes: Some(vec!["wght".into()]),
            ..FormatSpec::default()
        };
        assert!(with_axes.variable_requested());

        let both = FormatSpec {
            all_variants: true,
            ..FormatSpec::default()
        };
        assert!(both.has_constraints());
    }

    #[test]
    fn parses_variable_axes_strings_and_lists() {
        assert_eq!(FormatSpec::parse_variable_axes(None), None);
        assert_eq!(
            FormatSpec::parse_variable_axes(Some("wght,wdth,ital".into())),
            Some(vec!["wght".into(), "wdth".into(), "ital".into()])
        );
        assert_eq!(
            FormatSpec::parse_variable_axes(Some("wght, wdth , ital".into())),
            Some(vec!["wght".into(), "wdth".into(), "ital".into()])
        );
        assert_eq!(
            FormatSpec::parse_variable_axes(Some(vec!["wght".into()].into())),
            Some(vec!["wght".into()])
        );
        assert_eq!(
            FormatSpec::parse_variable_axes(Some("".into())),
            Some(vec![])
        );
        assert_eq!(
            FormatSpec::parse_variable_axes(Some("wght,".into())),
            Some(vec!["wght".into()])
        );
    }

    #[test]
    fn transcode_subset_and_instance_predicates() {
        let spec = FormatSpec {
            format: Some("woff2".into()),
            ..FormatSpec::default()
        };
        assert!(!spec.needs_transcode(&["ttf".into(), "woff2".into()]));
        assert!(spec.needs_transcode(&["ttf".into()]));

        let subset = FormatSpec {
            subset_text: Some("ab".into()),
            ..FormatSpec::default()
        };
        assert!(subset.subset_requested());
        assert!(!subset.has_constraints());
        assert!(!FormatSpec::default().subset_requested());

        let instance = FormatSpec {
            instance: Some("wght=300".into()),
            ..FormatSpec::default()
        };
        assert!(instance.instance_requested());
        assert_eq!(
            instance.instance_coordinates().unwrap(),
            vec![("wght".to_string(), 300.0)]
        );
        assert!(!FormatSpec::default().instance_requested());
    }

    #[test]
    fn instance_coordinates_parse_and_reject_like_ruby() {
        assert_eq!(
            parse_instance_coordinates("wght=300,wdth=90.5").unwrap(),
            vec![("wght".to_string(), 300.0), ("wdth".to_string(), 90.5)]
        );
        assert_eq!(
            parse_instance_coordinates("wght=300,wght=600").unwrap(),
            vec![("wght".to_string(), 600.0)]
        );
        assert!(parse_instance_coordinates("").unwrap().is_empty());
        assert!(parse_instance_coordinates("wght").is_err());
        assert!(parse_instance_coordinates("=300").is_err());
        assert!(parse_instance_coordinates("wg=300").is_err());
        assert!(parse_instance_coordinates("wght=abc").is_err());
        assert!(parse_instance_coordinates("wght=300.").is_err());
    }
}
