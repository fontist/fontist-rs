//! wasm32 C-ABI surface of the fontist kernel.
//!
//! The font interfaces that cannot link the Rust crate directly (the
//! TypeScript port, in Node and in the browser) call the same decision
//! kernels through JSON in / JSON out over a linear-memory ABI:
//!
//! - `fontist_kernel_abi_version() -> u32`
//! - `fontist_kernel_alloc(len) -> ptr`, `fontist_kernel_free(ptr, len)`
//! - `fontist_kernel_call(op, ptr, len) -> status` (0 = ok, 1 = error)
//! - `fontist_kernel_result_ptr()`, `fontist_kernel_result_len()`
//!
//! The request bytes are a UTF-8 JSON value; the result bytes are the JSON
//! response (status 0) or the UTF-8 error message (status 1). The host
//! owns the request buffer through `alloc`/`free`; the result lives in a
//! single module-owned buffer that is valid until the next call (copy it
//! out first).
//!
//! Built without the `fontisan-engine` feature the crate cannot read font
//! files: the host reads each face's OS/2 weight (through its own font
//! reader) and passes the `(path, collection_index, weight)` rows to the
//! weight, locate and plan ops, so every decision runs here.

use crate::format_spec::{FormatSpec, FormatSpecFlags, FormatSpecOptions, VariableAxesInput};
use crate::formulas::{self, DeclaredWeights, Formula};
use crate::located::{self, LocatedFont};
use crate::manifest;
use crate::plan;
use crate::styles;
use crate::weights::{self, WeightCut};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::alloc::{alloc, dealloc, Layout};
use std::collections::HashMap;
use std::sync::Mutex;

/// ABI version of this module (`fontist_kernel_abi_version`).
pub const ABI_VERSION: u32 = 1;

/// Host-supplied per-face OS/2 weights: the file's path, the collection
/// face index (if any) and the weight the host's font reader found.
pub type FileWeightRows = Vec<(String, Option<i64>, i32)>;

/// Kernel operations, shared with the host loader.
pub mod op {
    pub const CANONICAL_FOR: u32 = 1;
    pub const PURE_WEIGHT_NAME: u32 = 2;
    pub const RESOLVE_WEIGHT: u32 = 3;
    pub const DECLARED_WEIGHTS: u32 = 4;
    pub const DECLARED_WEIGHT_FOR: u32 = 5;
    pub const STYLE_LABEL: u32 = 6;
    pub const WEIGHT_FOLDED_INTO_FAMILY: u32 = 7;
    pub const SELECT_STATIC_DEFAULT_CUTS: u32 = 8;
    pub const SELECT_LOCATED: u32 = 9;
    pub const GROUP_LOCATED: u32 = 10;
    pub const CUT_WEIGHT: u32 = 11;
    pub const ENTRIES_FOR_FAMILY: u32 = 12;
    pub const MANIFEST_SELECT: u32 = 13;
    pub const MANIFEST_LOCATE: u32 = 14;
    pub const WEIGHTS_FOR: u32 = 15;
    pub const PLAN_INSTALL: u32 = 16;
    pub const CSS_STYLE_WEIGHTS: u32 = 17;
    pub const FACE_FOR: u32 = 18;
    pub const CSS_FACES: u32 = 19;
    pub const CSS_FACE_TOKEN: u32 = 20;
    pub const PARSE_VARIABLE_AXES: u32 = 21;
    pub const FORMAT_SPEC_BUILD: u32 = 22;
    pub const FORMAT_SPEC_FROM_OPTIONS: u32 = 23;
    pub const FORMAT_SPEC_NEEDS_TRANSCODE: u32 = 24;
    pub const FORMAT_SPEC_INSTANCE_COORDINATES: u32 = 25;
    pub const CANONICAL_WEIGHTS: u32 = 26;
    pub const FORMULA_METADATA: u32 = 27;
    // Discovery, generic families and the scoped resolution / fallback policy
    // (fontist/fontist#706).
    pub const FONT_DIRS: u32 = 28;
    pub const GENERIC_FAMILY: u32 = 29;
    pub const SCOPED_CANONICAL_FAMILY: u32 = 30;
    pub const SCOPED_HAS_STYLE: u32 = 31;
    pub const SCOPED_FACE: u32 = 32;
    pub const SCOPED_EXACT_FACE: u32 = 33;
    pub const SCOPED_TRAITS_OF: u32 = 34;
    pub const SCOPED_LINKED_STYLE: u32 = 35;
    pub const SCOPED_AXES: u32 = 36;
    pub const SCOPED_SUBSTITUTE_FAMILY: u32 = 37;
    pub const SCOPED_REPLACEMENT_FACE: u32 = 38;
    pub const SCOPED_FALLBACK: u32 = 39;
    pub const SCOPED_POSTSCRIPT_FACE: u32 = 40;
    pub const SCOPED_FAMILIES: u32 = 41;
    pub const SCOPED_FAMILY_INFOS: u32 = 42;
    pub const SCOPED_STYLES: u32 = 43;
    pub const METRIC_FAMILY_CANDIDATES: u32 = 44;
    pub const SCOPED_HAS_FAMILY: u32 = 45;
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SelectionSpecInput {
    all_variants: bool,
    variable_requested: bool,
}

impl SelectionSpecInput {
    fn spec(&self) -> FormatSpec {
        FormatSpec {
            all_variants: self.all_variants,
            variable: if self.variable_requested {
                Some(true)
            } else {
                None
            },
            ..FormatSpec::default()
        }
    }
}

#[derive(Debug, Deserialize)]
struct DeclaredWeightForRequest {
    rows: Vec<(String, Option<String>, i32)>,
    #[serde(default)]
    family_name: Option<String>,
    #[serde(default)]
    style_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SelectLocatedRequest {
    located: Vec<LocatedFont>,
    #[serde(default)]
    all_variants: bool,
    #[serde(default)]
    variable_requested: bool,
    #[serde(default)]
    weights: Vec<Option<i32>>,
}

#[derive(Debug, Deserialize)]
struct GroupLocatedRequest {
    located: Vec<LocatedFont>,
    #[serde(default)]
    weights: Vec<Option<i32>>,
}

#[derive(Debug, Deserialize)]
struct CutWeightRequest {
    entry: LocatedFont,
    #[serde(default)]
    file_weight: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct EntriesForFamilyRequest {
    located: Vec<LocatedFont>,
    family: String,
    #[serde(default)]
    style: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestRequest {
    family: String,
    #[serde(default)]
    styles: Vec<String>,
    located: Vec<LocatedFont>,
    #[serde(default)]
    spec: SelectionSpecInput,
    #[serde(default)]
    file_weights: FileWeightRows,
}

#[derive(Debug, Deserialize)]
struct WeightsForRequest {
    family: String,
    located: Vec<LocatedFont>,
    #[serde(default)]
    declared_rows: Option<Vec<(String, Option<String>, i32)>>,
    #[serde(default)]
    file_weights: FileWeightRows,
}

#[derive(Debug, Deserialize)]
struct PlanInstallRequest {
    formula: Formula,
    family: String,
    #[serde(default)]
    requested_weights: Vec<i32>,
    #[serde(default)]
    present_weights: Vec<i32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EnvInput {
    os: Option<String>,
    root: Option<String>,
    home: Option<String>,
    xdg_data_home: Option<String>,
    xdg_data_dirs: Option<String>,
    xdg_config_home: Option<String>,
    fontconfig_file: Option<String>,
    fontconfig_path: Option<String>,
    flatpak: bool,
    windir: Option<String>,
    local_app_data: Option<String>,
}

impl EnvInput {
    fn env(&self) -> Result<crate::env::FontEnv, String> {
        let os = match &self.os {
            Some(name) => crate::env::Os::from_name(name)
                .ok_or_else(|| format!("unknown platform: {name}"))?,
            None => crate::env::Os::current(),
        };
        let path = |value: &Option<String>| value.as_ref().map(std::path::PathBuf::from);
        Ok(crate::env::FontEnv {
            os,
            root: path(&self.root).unwrap_or_else(|| std::path::PathBuf::from("/")),
            home: path(&self.home),
            xdg_data_home: path(&self.xdg_data_home),
            xdg_data_dirs: self.xdg_data_dirs.as_ref().map(std::ffi::OsString::from),
            xdg_config_home: path(&self.xdg_config_home),
            fontconfig_file: path(&self.fontconfig_file),
            fontconfig_path: self.fontconfig_path.as_ref().map(std::ffi::OsString::from),
            flatpak: self.flatpak,
            windir: path(&self.windir),
            local_app_data: path(&self.local_app_data),
        })
    }
}

#[derive(Debug, Serialize)]
struct FontDirsOut {
    font_dirs: Vec<String>,
    office_dirs: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ScopedBase {
    own: Vec<LocatedFont>,
    faces: Vec<LocatedFont>,
}

#[derive(Debug, Deserialize)]
struct GenericFamilyRequest {
    generic: String,
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    service: Vec<String>,
    #[serde(default)]
    sans_service: Vec<String>,
    #[serde(flatten)]
    base: ScopedBase,
}

#[derive(Debug, Deserialize)]
struct ScopedFamilyRequest {
    family: String,
    #[serde(default)]
    style: Option<String>,
    #[serde(flatten)]
    base: ScopedBase,
}

#[derive(Debug, Deserialize)]
struct ScopedLinkedStyleRequest {
    family: String,
    current: String,
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    italic: Option<bool>,
    #[serde(flatten)]
    base: ScopedBase,
}

#[derive(Debug, Deserialize)]
struct ScopedPostscriptRequest {
    name: String,
    #[serde(flatten)]
    base: ScopedBase,
}

#[derive(Debug, Deserialize)]
struct ScopedOnlyRequest {
    #[serde(flatten)]
    base: ScopedBase,
}

#[derive(Debug, Deserialize)]
struct ScopedFallbackRequest {
    c: String,
    #[serde(default)]
    exclude: Option<(String, Option<i64>)>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    prefer_sans: Option<bool>,
    #[serde(default)]
    coverage: CoverageInput,
    #[serde(flatten)]
    base: ScopedBase,
}

/// Host-supplied per-face coverage ranges: `(path, collection_index,
/// [[start, end], ...])`.
type CoverageInput = Vec<(String, Option<i64>, Vec<(u32, u32)>)>;

#[derive(Debug, Deserialize)]
struct ScopedReplacementRequest {
    family: String,
    style: String,
    characters: String,
    #[serde(default)]
    coverage: CoverageInput,
    #[serde(flatten)]
    base: ScopedBase,
}

#[derive(Debug, Deserialize)]
struct FamilyCandidatesRequest {
    family: String,
}

fn single_char(text: &str) -> Result<char, String> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(format!("expected one character, got {text:?}")),
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum FormulaInput {
    Yaml(String),
    Document(Formula),
}

#[derive(Debug, Deserialize)]
struct FormulaMetadataRequest {
    formula: FormulaInput,
}

#[derive(Debug, Deserialize)]
struct CssFaceTokenRequest {
    italic: bool,
    weight: i32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct FormatSpecBuildInput {
    format: Option<String>,
    variable_axes: Option<VariableAxesInput>,
    prefer_variable: bool,
    variable: Option<bool>,
    all_variants: bool,
    prefer_format: Option<String>,
    transcode_path: Option<String>,
    keep_original: Option<bool>,
    collection_index: Option<i64>,
    subset_unicodes: Option<String>,
    subset_text: Option<String>,
    instance: Option<String>,
    weights: Option<Vec<i32>>,
    fallback_to_original: bool,
}

impl FormatSpecBuildInput {
    fn spec(&self) -> FormatSpec {
        FormatSpec {
            format: self.format.clone(),
            variable_axes: FormatSpec::parse_variable_axes(self.variable_axes.clone()),
            prefer_variable: self.prefer_variable,
            variable: self.variable,
            all_variants: self.all_variants,
            prefer_format: self.prefer_format.clone(),
            transcode_path: self.transcode_path.clone(),
            keep_original: self.keep_original.unwrap_or(true),
            collection_index: self.collection_index,
            subset_unicodes: self.subset_unicodes.clone(),
            subset_text: self.subset_text.clone(),
            instance: self.instance.clone(),
            weights: self.weights.clone().unwrap_or_default(),
            fallback_to_original: self.fallback_to_original,
        }
    }
}

#[derive(Debug, Deserialize)]
struct NeedsTranscodeRequest {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    available_formats: Vec<String>,
}

#[derive(Debug, Serialize)]
struct FormatSpecOut {
    spec: FormatSpec,
    flags: FormatSpecFlags,
}

fn parse<T: DeserializeOwned>(input: &[u8]) -> Result<T, String> {
    serde_json::from_slice(input).map_err(|error| format!("invalid request: {error}"))
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|error| format!("encode response: {error}"))
}

fn weight_lookup(rows: &FileWeightRows) -> HashMap<(String, Option<i64>), i32> {
    rows.iter()
        .map(|(path, collection_index, weight)| ((path.clone(), *collection_index), *weight))
        .collect()
}

fn format_spec_out(spec: FormatSpec) -> FormatSpecOut {
    let flags = spec.flags();
    FormatSpecOut { spec, flags }
}

fn dispatch(op: u32, input: &[u8]) -> Result<Vec<u8>, String> {
    match op {
        op::CANONICAL_FOR => {
            let name: Option<String> = parse(input)?;
            encode(&name.and_then(|name| weights::canonical_for(&name)))
        }
        op::PURE_WEIGHT_NAME => {
            let suffix: Option<String> = parse(input)?;
            encode(&suffix.is_some_and(|suffix| weights::pure_weight_name(&suffix)))
        }
        op::RESOLVE_WEIGHT => {
            let (style_name, declared, file): (Option<String>, Option<i32>, Option<i32>) =
                parse(input)?;
            encode(&weights::resolve(
                style_name.as_deref().unwrap_or(""),
                declared,
                file,
            ))
        }
        op::DECLARED_WEIGHTS => {
            let rows: Vec<(String, Option<String>, i32)> = parse(input)?;
            encode(&formulas::normalize_declared_rows(&rows))
        }
        op::DECLARED_WEIGHT_FOR => {
            let request: DeclaredWeightForRequest = parse(input)?;
            let declared = DeclaredWeights::new(request.rows.into_iter().map(
                |(family_name, style_type, weight)| {
                    (family_name, style_type.unwrap_or_default(), weight)
                },
            ));
            let family = request.family_name.unwrap_or_default();
            let style_type = request.style_type.unwrap_or_default();
            encode(&declared.for_style(&family, Some(&style_type)))
        }
        op::STYLE_LABEL => {
            let entry: LocatedFont = parse(input)?;
            encode(&located::style_label(&entry))
        }
        op::WEIGHT_FOLDED_INTO_FAMILY => {
            let entry: LocatedFont = parse(input)?;
            encode(&located::weight_folded_into_family(&entry))
        }
        op::SELECT_STATIC_DEFAULT_CUTS => {
            let located: Vec<LocatedFont> = parse(input)?;
            encode(&manifest::select_static_default_cut_indices(&located))
        }
        op::SELECT_LOCATED => {
            let request: SelectLocatedRequest = parse(input)?;
            let spec = SelectionSpecInput {
                all_variants: request.all_variants,
                variable_requested: request.variable_requested,
            }
            .spec();
            encode(&manifest::select_located_indices(
                &spec,
                &request.located,
                &request.weights,
            ))
        }
        op::GROUP_LOCATED => {
            let request: GroupLocatedRequest = parse(input)?;
            encode(&manifest::group_indices(&request.located, &request.weights))
        }
        op::CUT_WEIGHT => {
            let request: CutWeightRequest = parse(input)?;
            encode(&manifest::cut_weight_with(
                &request.entry,
                request.file_weight,
            ))
        }
        op::ENTRIES_FOR_FAMILY => {
            let request: EntriesForFamilyRequest = parse(input)?;
            encode(&located::entries_for_family(
                &request.located,
                &request.family,
                request.style.as_deref(),
            ))
        }
        op::MANIFEST_SELECT | op::MANIFEST_LOCATE => {
            let request: ManifestRequest = parse(input)?;
            let spec = request.spec.spec();
            let map = weight_lookup(&request.file_weights);
            let lookup = |entry: &LocatedFont| {
                map.get(&(entry.path.clone(), entry.collection_index))
                    .copied()
            };
            if op == op::MANIFEST_SELECT {
                encode(&manifest::select_styles_with(
                    &request.family,
                    &request.styles,
                    &request.located,
                    &spec,
                    lookup,
                ))
            } else {
                encode(&manifest::locate_with(
                    &request.family,
                    &request.styles,
                    &request.located,
                    &spec,
                    lookup,
                ))
            }
        }
        op::WEIGHTS_FOR => {
            let request: WeightsForRequest = parse(input)?;
            let declared = request.declared_rows.map(|rows| {
                DeclaredWeights::new(rows.into_iter().map(|(family_name, style_type, weight)| {
                    (family_name, style_type.unwrap_or_default(), weight)
                }))
            });
            let map = weight_lookup(&request.file_weights);
            let lookup = |entry: &LocatedFont| {
                map.get(&(entry.path.clone(), entry.collection_index))
                    .copied()
            };
            let cuts: Vec<WeightCut> = weights::weights_for_with(
                &request.family,
                &request.located,
                declared.as_ref(),
                lookup,
            );
            encode(&cuts)
        }
        op::PLAN_INSTALL => {
            let request: PlanInstallRequest = parse(input)?;
            encode(&plan::plan_install(
                &request.formula,
                &request.family,
                &request.requested_weights,
                &request.present_weights,
            ))
        }
        op::CSS_STYLE_WEIGHTS => encode(
            &styles::WEIGHTS
                .iter()
                .map(|(name, weight)| ((*name).to_string(), *weight))
                .collect::<Vec<_>>(),
        ),
        op::FACE_FOR => {
            let name: String = parse(input)?;
            encode(&styles::face_for(&name))
        }
        op::CSS_FACES => {
            let names: Vec<String> = parse(input)?;
            let faces: Vec<(i32, bool, usize)> = styles::faces(&names)
                .into_iter()
                .map(|face| (face.weight, face.italic, face.style_index))
                .collect();
            encode(&faces)
        }
        op::CSS_FACE_TOKEN => {
            let request: CssFaceTokenRequest = parse(input)?;
            encode(&styles::token(request.italic, request.weight))
        }
        op::PARSE_VARIABLE_AXES => {
            let value: Option<VariableAxesInput> = parse(input)?;
            encode(&FormatSpec::parse_variable_axes(value))
        }
        op::FORMAT_SPEC_BUILD => {
            let request: FormatSpecBuildInput = parse(input)?;
            encode(&format_spec_out(request.spec()))
        }
        op::FORMAT_SPEC_FROM_OPTIONS => {
            let options: FormatSpecOptions = parse(input)?;
            encode(&format_spec_out(FormatSpec::from_options(&options)))
        }
        op::FORMAT_SPEC_NEEDS_TRANSCODE => {
            let request: NeedsTranscodeRequest = parse(input)?;
            let spec = FormatSpec {
                format: request.format,
                ..FormatSpec::default()
            };
            encode(&spec.needs_transcode(&request.available_formats))
        }
        op::FORMAT_SPEC_INSTANCE_COORDINATES => {
            let instance: Option<String> = parse(input)?;
            let coordinates =
                crate::format_spec::parse_instance_coordinates(instance.as_deref().unwrap_or(""))?;
            encode(&coordinates)
        }
        op::CANONICAL_WEIGHTS => encode(
            &weights::CANONICAL
                .iter()
                .map(|(name, weight)| ((*name).to_string(), *weight))
                .collect::<Vec<_>>(),
        ),
        op::FORMULA_METADATA => {
            let request: FormulaMetadataRequest = parse(input)?;
            let formula = match request.formula {
                FormulaInput::Yaml(yaml) => Formula::from_yaml_str(&yaml)
                    .map_err(|error| format!("invalid formula: {error}"))?,
                FormulaInput::Document(formula) => formula,
            };
            encode(&formula.metadata())
        }
        op::FONT_DIRS => {
            let input: EnvInput = parse(input)?;
            let env = input.env()?;
            let font_dirs = crate::env::font_dirs(&env)
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let office_dirs = crate::env::office_font_dirs(&env)
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            encode(&FontDirsOut {
                font_dirs,
                office_dirs,
            })
        }
        op::GENERIC_FAMILY => {
            let request: GenericFamilyRequest = parse(input)?;
            let generic = crate::generic::Generic::from_css_name(&request.generic)
                .ok_or_else(|| format!("unknown generic family: {}", request.generic))?;
            let os = match &request.os {
                Some(name) => crate::env::Os::from_name(name)
                    .ok_or_else(|| format!("unknown platform: {name}"))?,
                None => crate::env::Os::current(),
            };
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.generic_family(generic, os, &request.service, &request.sans_service))
        }
        op::SCOPED_CANONICAL_FAMILY => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.canonical_family(&request.family))
        }
        op::SCOPED_HAS_STYLE => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.has_style(
                &request.family,
                request.style.as_deref().unwrap_or("Regular"),
            ))
        }
        op::SCOPED_FACE => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.face(
                &request.family,
                request.style.as_deref().unwrap_or("Regular"),
            ))
        }
        op::SCOPED_EXACT_FACE => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.exact_face(
                &request.family,
                request.style.as_deref().unwrap_or("Regular"),
            ))
        }
        op::SCOPED_TRAITS_OF => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.traits_of(
                &request.family,
                request.style.as_deref().unwrap_or("Regular"),
            ))
        }
        op::SCOPED_LINKED_STYLE => {
            let request: ScopedLinkedStyleRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.linked_style(
                &request.family,
                &request.current,
                request.bold,
                request.italic,
            ))
        }
        op::SCOPED_AXES => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.axes(
                &request.family,
                request.style.as_deref().unwrap_or("Regular"),
            ))
        }
        op::SCOPED_SUBSTITUTE_FAMILY => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.substitute_family(&request.family))
        }
        op::SCOPED_REPLACEMENT_FACE => {
            let request: ScopedReplacementRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            let coverage = crate::scoped::RangeCoverage::new(request.coverage);
            let characters: Vec<char> = request.characters.chars().collect();
            encode(&scope.replacement_face(&request.family, &request.style, &characters, &coverage))
        }
        op::SCOPED_FALLBACK => {
            let request: ScopedFallbackRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            let coverage = crate::scoped::RangeCoverage::new(request.coverage);
            let c = single_char(&request.c)?;
            encode(&scope.fallback_for(
                c,
                request.exclude.as_ref(),
                request.language.as_deref(),
                request.prefer_sans,
                &coverage,
            ))
        }
        op::SCOPED_POSTSCRIPT_FACE => {
            let request: ScopedPostscriptRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.postscript_face(&request.name))
        }
        op::SCOPED_FAMILIES => {
            let request: ScopedOnlyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.families())
        }
        op::SCOPED_FAMILY_INFOS => {
            let request: ScopedOnlyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.family_infos())
        }
        op::SCOPED_STYLES => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.styles(&request.family))
        }
        op::SCOPED_HAS_FAMILY => {
            let request: ScopedFamilyRequest = parse(input)?;
            let scope = crate::scoped::ScopedFonts::new(&request.base.own, &request.base.faces);
            encode(&scope.has_family(&request.family))
        }
        op::METRIC_FAMILY_CANDIDATES => {
            let request: FamilyCandidatesRequest = parse(input)?;
            encode(&crate::metric::metric_family_candidates(&request.family))
        }
        other => Err(format!("unknown kernel op {other}")),
    }
}

static RESULT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// ABI version of this module.
#[no_mangle]
pub extern "C" fn fontist_kernel_abi_version() -> u32 {
    ABI_VERSION
}

/// Reserve `len` bytes in the module's linear memory (at least one), or
/// null when the allocator cannot satisfy the request. Release the buffer
/// with [`fontist_kernel_free`].
#[no_mangle]
pub extern "C" fn fontist_kernel_alloc(len: usize) -> *mut u8 {
    let Some(layout) = Layout::from_size_align(len.max(1), 1).ok() else {
        return std::ptr::null_mut();
    };
    // SAFETY: the layout has a non-zero size and alignment 1.
    unsafe { alloc(layout) }
}

/// Release a buffer returned by [`fontist_kernel_alloc`].
///
/// # Safety
/// `ptr` must come from `fontist_kernel_alloc(len)` and not be freed twice.
#[no_mangle]
pub unsafe extern "C" fn fontist_kernel_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len.max(1), 1) {
        // SAFETY: the caller upholds the alloc/free pairing contract.
        unsafe { dealloc(ptr, layout) };
    }
}

/// Run kernel operation `op` over the JSON request at `ptr`/`len`. Returns
/// 0 with the JSON response in the result buffer, or 1 with an error
/// message there.
///
/// # Safety
/// `ptr` must be a readable buffer of `len` bytes in this module's memory.
#[no_mangle]
pub unsafe extern "C" fn fontist_kernel_call(op: u32, ptr: *const u8, len: usize) -> i32 {
    let input: &[u8] = if len == 0 || ptr.is_null() {
        &[]
    } else {
        // SAFETY: the caller provides a live buffer of `len` bytes.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    let (status, bytes) = match dispatch(op, input) {
        Ok(bytes) => (0, bytes),
        Err(message) => (1, message.into_bytes()),
    };
    let mut result = RESULT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *result = bytes;
    status
}

/// Pointer to the last result buffer. Copy the bytes out before the next
/// call; the buffer is module-owned.
#[no_mangle]
pub extern "C" fn fontist_kernel_result_ptr() -> *const u8 {
    RESULT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ptr()
}

/// Length in bytes of the last result buffer.
#[no_mangle]
pub extern "C" fn fontist_kernel_result_len() -> usize {
    RESULT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn call(op: u32, request: &Value) -> Value {
        let input = serde_json::to_vec(request).expect("encode request");
        let bytes = dispatch(op, &input).expect("kernel op");
        serde_json::from_slice(&bytes).expect("decode response")
    }

    fn error(op: u32, request: &Value) -> String {
        let input = serde_json::to_vec(request).expect("encode request");
        dispatch(op, &input).expect_err("op should fail")
    }

    fn located(path: &str, family: &str, style_type: &str) -> Value {
        json!({
            "path": path,
            "full_name": format!("{family} {style_type}"),
            "family_name": family,
            "type": style_type,
            "variable_font": false,
            "variable_axes": [],
        })
    }

    #[test]
    fn canonical_weight_ops_match_the_kernel() {
        let table = call(op::CANONICAL_WEIGHTS, &Value::Null);
        assert!(table
            .as_array()
            .expect("canonical table")
            .contains(&json!(["semibold", 600])));
        assert_eq!(
            call(op::CANONICAL_FOR, &json!("SemiBold Italic")),
            json!(600)
        );
        assert_eq!(call(op::CANONICAL_FOR, &json!("Book")), Value::Null);
        assert_eq!(call(op::CANONICAL_FOR, &Value::Null), Value::Null);
        assert_eq!(call(op::PURE_WEIGHT_NAME, &json!("Light")), json!(true));
        assert_eq!(
            call(op::PURE_WEIGHT_NAME, &json!("Condensed Light")),
            json!(false)
        );
        assert_eq!(
            call(op::RESOLVE_WEIGHT, &json!(["Bold", null, 800])),
            json!(800)
        );
        assert_eq!(
            call(op::RESOLVE_WEIGHT, &json!(["Bold", 400, 800])),
            json!(400)
        );
    }

    #[test]
    fn declared_weight_ops_key_by_family_and_type() {
        let rows = json!([
            ["Nacelle", "Regular", 400],
            ["Nacelle SemiBold", "Regular", 600]
        ]);
        assert_eq!(
            call(op::DECLARED_WEIGHTS, &rows),
            json!([
                ["nacelle", "regular", 400],
                ["nacelle semibold", "regular", 600]
            ])
        );
        assert_eq!(
            call(
                op::DECLARED_WEIGHT_FOR,
                &json!({"rows": rows, "family_name": "Nacelle", "style_type": "Regular"})
            ),
            json!(400)
        );
        assert_eq!(
            call(
                op::DECLARED_WEIGHT_FOR,
                &json!({"rows": rows, "family_name": "Nacelle", "style_type": "Italic"})
            ),
            Value::Null
        );
    }

    #[test]
    fn selection_and_grouping_ops_use_supplied_cut_weights() {
        let entries = json!([
            located("/a/Inter-Regular.ttf", "Inter", "Regular"),
            {
                "path": "/b/Inter-VF.ttf",
                "full_name": "Inter Regular",
                "family_name": "Inter",
                "type": "Regular",
                "variable_font": true,
                "variable_axes": ["wght"],
            }
        ]);
        let selected = call(
            op::SELECT_LOCATED,
            &json!({
                "located": entries,
                "all_variants": false,
                "variable_requested": false,
                "weights": [400, 100]
            }),
        );
        assert_eq!(selected, json!([0]));

        let groups = call(
            op::GROUP_LOCATED,
            &json!({"located": entries, "weights": [400, 100]}),
        );
        assert_eq!(
            groups,
            json!([
                {"label": "Regular", "weight": 400, "indices": [0]},
                {"label": "Regular", "weight": 100, "indices": [1]}
            ])
        );
        assert_eq!(call(op::STYLE_LABEL, &entries[0]), json!("Regular"));
        assert_eq!(
            call(
                op::CUT_WEIGHT,
                &json!({"entry": entries[0], "file_weight": null})
            ),
            json!(400)
        );
    }

    #[test]
    fn manifest_locate_uses_host_file_weights() {
        let entries = json!([
            {
                "path": "/pool/Inter-Regular.ttf",
                "full_name": "Inter Regular",
                "family_name": "Inter",
                "type": "Regular",
                "variable_font": false,
                "variable_axes": []
            },
            {
                "path": "/pool/Inter[opsz,wght].ttf",
                "full_name": "Inter Regular",
                "family_name": "Inter",
                "type": "Regular",
                "variable_font": true,
                "variable_axes": ["wght"]
            }
        ]);
        let cuts = call(
            op::MANIFEST_LOCATE,
            &json!({
                "family": "Inter",
                "styles": [],
                "located": entries,
                "spec": {"all_variants": false, "variable_requested": false},
                "file_weights": [["/pool/Inter-Regular.ttf", null, 400]]
            }),
        );
        assert_eq!(
            cuts,
            json!([{
                "type": "Regular",
                "full_name": "Inter Regular",
                "weight": 400,
                "paths": ["/pool/Inter-Regular.ttf"]
            }])
        );
    }

    #[test]
    fn weights_for_uses_declared_rows_and_host_file_weights() {
        let entries = json!([located(
            "/pool/WorkSans-Regular.ttf",
            "Work Sans",
            "Regular"
        )]);
        let cuts = call(
            op::WEIGHTS_FOR,
            &json!({
                "family": "Work Sans",
                "located": entries,
                "declared_rows": [["Work Sans", "Regular", 450]],
                "file_weights": [["/pool/WorkSans-Regular.ttf", null, 400]]
            }),
        );
        assert_eq!(
            cuts,
            json!([{
                "family": "Work Sans",
                "style": "Regular",
                "path": "/pool/WorkSans-Regular.ttf",
                "weight": 450
            }])
        );
    }

    #[test]
    fn plan_install_returns_styles_instances_and_unreachable_weights() {
        let formula = json!({
            "name": "source_sans_3",
            "fonts": [
                {
                    "name": "Source Sans 3",
                    "styles": [{
                        "family_name": "Source Sans 3",
                        "type": "Regular",
                        "font": "SourceSans3-Regular.ttf",
                        "source_font": "regular.ttf",
                        "weight": 400
                    }]
                },
                {
                    "name": "Source Sans 3 SemiBold",
                    "styles": [{
                        "family_name": "Source Sans 3 SemiBold",
                        "type": "Regular",
                        "font": "SourceSans3-SemiBold.ttf",
                        "source_font": "semibold.ttf",
                        "weight": 600
                    }]
                }
            ]
        });
        let plan = call(
            op::PLAN_INSTALL,
            &json!({
                "formula": formula,
                "family": "Source Sans 3",
                "requested_weights": [400, 600, 650],
                "present_weights": []
            }),
        );
        assert_eq!(
            plan,
            json!({
                "styles": [
                    {
                        "family_name": "Source Sans 3",
                        "type": "Regular",
                        "font": "SourceSans3-Regular.ttf",
                        "source_font": "regular.ttf",
                        "weight": 400
                    },
                    {
                        "family_name": "Source Sans 3 SemiBold",
                        "type": "Regular",
                        "font": "SourceSans3-SemiBold.ttf",
                        "source_font": "semibold.ttf",
                        "weight": 600
                    }
                ],
                "instances": [],
                "unreachable": [650]
            })
        );
    }

    #[test]
    fn css_face_ops_resolve_the_fixed_table() {
        let weights = call(op::CSS_STYLE_WEIGHTS, &Value::Null);
        assert!(weights
            .as_array()
            .expect("weight rows")
            .contains(&json!(["book", 400])));
        assert_eq!(
            call(op::FACE_FOR, &json!("Bold Italic")),
            json!([700, true])
        );
        assert_eq!(call(op::FACE_FOR, &json!("Display")), Value::Null);
        let faces = call(
            op::CSS_FACES,
            &json!(["Regular", "Italic", "Bold", "Regular"]),
        );
        assert_eq!(
            faces,
            json!([[400, false, 0], [700, false, 2], [400, true, 1]])
        );
        assert_eq!(
            call(op::CSS_FACE_TOKEN, &json!({"italic": true, "weight": 600})),
            json!("600i")
        );
    }

    #[test]
    fn format_spec_ops_mirror_the_spec_predicates() {
        assert_eq!(
            call(op::PARSE_VARIABLE_AXES, &json!("wght, wdth")),
            json!(["wght", "wdth"])
        );
        let built = call(
            op::FORMAT_SPEC_BUILD,
            &json!({
                "variable_axes": ["wght"],
                "weights": [400, 600]
            }),
        );
        assert_eq!(built["spec"]["variable_axes"], json!(["wght"]));
        assert_eq!(built["flags"]["has_constraints"], json!(true));
        assert_eq!(built["flags"]["variable_requested"], json!(true));

        let from_options = call(
            op::FORMAT_SPEC_FROM_OPTIONS,
            &json!({"prefer_variable": true, "static_only": true}),
        );
        assert_eq!(from_options["spec"]["variable"], json!(false));
        assert_eq!(from_options["flags"]["static_requested"], json!(true));
        assert_eq!(from_options["flags"]["variable_requested"], json!(false));

        assert_eq!(
            call(
                op::FORMAT_SPEC_NEEDS_TRANSCODE,
                &json!({"format": "woff2", "available_formats": ["ttf"]})
            ),
            json!(true)
        );
        assert_eq!(
            call(
                op::FORMAT_SPEC_INSTANCE_COORDINATES,
                &json!("wght=300,wdth=90.5")
            ),
            json!([["wght", 300.0], ["wdth", 90.5]])
        );
        assert_eq!(
            error(op::FORMAT_SPEC_INSTANCE_COORDINATES, &json!("wght")),
            "Invalid instance 'wght'. Use e.g. wght=300,wdth=90"
        );
    }

    #[test]
    fn formula_metadata_op_projects_v6_metadata() {
        let formula = json!({
            "schema_version": 6,
            "font_collections": [{
                "filename": "Pack.ttc",
                "fonts": [{
                    "name": "Pack",
                    "styles": [{
                        "family_name": "Pack",
                        "type": "Bold",
                        "weight": 700,
                        "unicode": {"total_codepoints": 2, "ranges": ["U+0041-0042"]},
                        "opentype_features": ["kern"],
                        "color_formats": ["svg"],
                        "axes": [{"tag": "wght", "name": "Weight", "min": 100, "default": 400, "max": 900}],
                        "named_instances": [{"name": "Bold", "coordinates": {"wght": 700}}],
                        "fs_type": 0
                    }]
                }]
            }]
        });
        let metadata = call(op::FORMULA_METADATA, &json!({"formula": formula}));
        assert_eq!(metadata["schema_version"], json!(6));
        assert_eq!(metadata["v5_compatible"], json!(true));
        assert_eq!(metadata["has_metadata"], json!(true));
        let style = &metadata["styles"][0];
        assert_eq!(style["family_name"], json!("Pack"));
        assert_eq!(style["type"], json!("Bold"));
        assert_eq!(style["font"], json!("Pack.ttc"));
        assert!(style.get("variable_font").is_none());
        assert_eq!(style["weight"], json!(700));
        assert_eq!(style["unicode"]["ranges"], json!(["U+0041-0042"]));
        assert_eq!(style["opentype_features"], json!(["kern"]));
        assert_eq!(style["color_formats"], json!(["svg"]));
        assert_eq!(style["axes"][0]["default"], json!(400.0));
        assert_eq!(
            style["named_instances"][0]["coordinates"]["wght"],
            json!(700.0)
        );
        assert_eq!(style["fs_type"], json!(0));

        // The op accepts raw formula YAML too, mirroring the Ruby kernel op.
        let yaml = "---\nschema_version: 5\nfonts:\n- name: Plain\n  styles:\n  - family_name: Plain\n    type: Regular\n    font: Plain.ttf\n";
        let empty = call(op::FORMULA_METADATA, &json!({"formula": yaml}));
        assert_eq!(empty["schema_version"], json!(5));
        assert_eq!(empty["v5_compatible"], json!(true));
        assert_eq!(empty["has_metadata"], json!(false));
        assert_eq!(empty["styles"], json!([]));
    }

    #[test]
    fn c_abi_roundtrips_a_request() {
        let request = serde_json::to_vec(&json!("SemiBold")).expect("encode");
        let ptr = fontist_kernel_alloc(request.len());
        assert!(!ptr.is_null());
        let result = unsafe {
            std::slice::from_raw_parts_mut(ptr, request.len()).copy_from_slice(&request);
            fontist_kernel_call(op::CANONICAL_FOR, ptr, request.len())
        };
        assert_eq!(result, 0);
        let response = unsafe {
            let out = std::slice::from_raw_parts(
                fontist_kernel_result_ptr(),
                fontist_kernel_result_len(),
            );
            std::str::from_utf8(out).expect("utf8").to_string()
        };
        assert_eq!(response, "600");
        unsafe { fontist_kernel_free(ptr, request.len()) };
        assert_eq!(fontist_kernel_abi_version(), ABI_VERSION);
    }
}
