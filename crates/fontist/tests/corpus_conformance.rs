//! Conformance corpus: the fontist/formulas corpus run through the Ruby
//! gem's own decisions (weights, manifest locate, install planning) and
//! compared against goldens generated from the Ruby tier
//! (`scripts/generate_corpus_goldens.rb`).
//!
//! The goldens are implementation-independent: every expected decision was
//! produced by the Ruby gem with `FONTIST_PURE_RUBY=1`, over synthetic
//! located entries derived from each formula's `all_fonts` (paths prefixed
//! `/nonexistent/` so OS/2 reads are absent and declared/canonical resolution
//! is what is exercised; real-font OS/2 parity is covered by the unit tests
//! and `weights_ruby_parity.rs`).
//!
//! The corpus is resolved from `FONTIST_CORPUS`, then `.corpus/formulas/
//! Formulas`, then `~/.fontist/formulas/Formulas`; when absent the test
//! skips unless `FONTIST_REQUIRE_CORPUS=1` (CI fetches the pinned commit).

use fontist::format_spec::FormatSpec;
use fontist::formulas::{DeclaredWeights, Formula};
use fontist::located::LocatedFont;
use fontist::manifest;
use fontist::plan;
use fontist::weights;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct GoldenCorpus {
    repository: String,
    commit: String,
    formula_count: usize,
}

#[derive(Deserialize)]
struct GoldenFile {
    corpus: GoldenCorpus,
    specs: Vec<String>,
    canonical_for: Vec<(String, Option<i32>)>,
    pure_weight_name: Vec<(String, bool)>,
    samples: HashMap<String, Value>,
    digests: HashMap<String, String>,
    corpus_sha256: String,
}

fn corpus_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FONTIST_CORPUS") {
        let dir = PathBuf::from(dir);
        return dir.is_dir().then_some(dir);
    }
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.corpus/formulas/Formulas");
    if local.is_dir() {
        return Some(local);
    }
    let home = std::env::var_os("HOME")?;
    let home_dir = PathBuf::from(home).join(".fontist/formulas/Formulas");
    home_dir.is_dir().then_some(home_dir)
}

fn collect(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, root, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("yml") {
            out.push(
                path.strip_prefix(root)
                    .expect("corpus path")
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

fn families(formula: &Formula) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for family in formula.all_fonts() {
        if seen.insert(family.name.clone()) {
            out.push(family.name);
        }
    }
    out
}

fn located_entries(formula: &Formula) -> Vec<LocatedFont> {
    formula
        .all_fonts()
        .into_iter()
        .flat_map(|family| family.styles)
        .map(|style| {
            let variable_font = style.variable_font();
            LocatedFont {
                path: format!("/nonexistent/{}", style.font.unwrap_or_default()),
                full_name: style.full_name.unwrap_or_default(),
                family_name: style.family_name,
                style_type: style.style_type,
                preferred_family_name: style.preferred_family_name,
                preferred_subfamily_name: style.preferred_type,
                collection_index: None,
                variable_font,
                variable_axes: style.variable_axes,
                format: style.formats.into_iter().next(),
                ..LocatedFont::default()
            }
        })
        .collect()
}

fn spec_for_key(key: &str) -> FormatSpec {
    match key {
        "default" => FormatSpec::default(),
        "variable" => FormatSpec {
            variable: Some(true),
            ..FormatSpec::default()
        },
        "all_variants" => FormatSpec {
            all_variants: true,
            ..FormatSpec::default()
        },
        "prefer_variable" => FormatSpec {
            prefer_variable: true,
            ..FormatSpec::default()
        },
        other => panic!("unknown golden spec key {other}"),
    }
}

fn requested_weights(formula: &Formula, family: &str) -> Vec<i32> {
    let base = family.to_lowercase();
    let mut weights: Vec<i32> = Vec::new();
    for style in formula.all_styles() {
        if let Some(weight) = style.weight {
            weights.push(weight);
        }
    }
    for style in formula.all_styles() {
        if style.weight.is_some() || style.variable_font() {
            continue;
        }
        let suffix = plan::instance_suffix(&style.family_name, &base);
        if weights::pure_weight_name(&suffix) {
            if let Some(weight) = weights::canonical_for(&suffix) {
                weights.push(weight);
            }
        }
    }
    weights.push(650);
    weights.sort_unstable();
    weights.dedup();
    weights
}

fn decision_for(formula: &Formula, golden_specs: &[String]) -> Value {
    let located = located_entries(formula);
    let declared = DeclaredWeights::from_formula(formula);
    let declared_value: Vec<Value> = declared
        .entries()
        .iter()
        .map(|(family, style, weight)| json!([family, style, weight]))
        .collect();
    let families = families(formula);

    let weights_for_value: Vec<Value> = families
        .iter()
        .map(|family| {
            let cuts = weights::weights_for(family, &located, Some(&declared));
            let cuts_json: Vec<Value> = cuts
                .iter()
                .map(|cut| json!([cut.family, cut.style, cut.path, cut.weight]))
                .collect();
            json!([family, cuts_json])
        })
        .collect();

    let manifest_value: Vec<Value> = families
        .iter()
        .map(|family| {
            let specs: Vec<Value> = golden_specs
                .iter()
                .map(|key| {
                    let spec = spec_for_key(key);
                    let cuts = manifest::locate(family, &[], &located, &spec);
                    let groups: Vec<Value> = cuts
                        .iter()
                        .map(|cut| {
                            json!([cut.style_type, cut.weight, cut.full_name, cut.paths])
                        })
                        .collect();
                    json!([key, groups])
                })
                .collect();
            json!([family, specs])
        })
        .collect();

    let plan_value: Vec<Value> = families
        .iter()
        .map(|family| {
            let requested = requested_weights(formula, family);
            let plan = plan::plan_install(formula, family, &requested, &[]);
            let styles: Vec<Value> = plan
                .styles
                .iter()
                .map(|style| {
                    json!([
                        style.family_name,
                        style.style_type,
                        style.font,
                        style.source_font,
                        style.weight
                    ])
                })
                .collect();
            let instances: Vec<Value> = plan
                .instances
                .iter()
                .map(|instance| {
                    json!([
                        instance.family_name,
                        instance.style_type,
                        instance.font,
                        instance.source_font,
                        instance.weight
                    ])
                })
                .collect();
            let unreachable: Vec<Value> =
                plan.unreachable.iter().map(|weight| json!(weight)).collect();
            json!([family, requested, [styles, instances, unreachable]])
        })
        .collect();

    json!([declared_value, weights_for_value, manifest_value, plan_value])
}

/// Canonical byte encoding shared with the generator: values only, no JSON
/// formatting or escaping so the digest is stable across serializers.
fn canon(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push('n'),
        Value::Bool(true) => out.push('t'),
        Value::Bool(false) => out.push('f'),
        Value::Number(number) => {
            out.push('i');
            out.push_str(&number.as_i64().expect("integer decision value").to_string());
            out.push(';');
        }
        Value::String(text) => {
            out.push('s');
            out.push_str(&text.len().to_string());
            out.push(':');
            out.push_str(text);
        }
        Value::Array(items) => {
            out.push('a');
            out.push_str(&items.len().to_string());
            out.push_str(":[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canon(item, out);
            }
            out.push(']');
        }
        Value::Object(_) => panic!("decision canonical form uses arrays only"),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn matches_the_ruby_tier_decisions_over_the_formula_corpus() {
    let golden_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/corpus_goldens.json");
    let text = fs::read_to_string(&golden_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", golden_path.display()));
    let golden: GoldenFile = serde_json::from_str(&text).expect("parse golden");
    eprintln!(
        "golden corpus: {} @ {} ({} formulas)",
        golden.corpus.repository, golden.corpus.commit, golden.corpus.formula_count
    );
    assert_eq!(golden.corpus.repository, "fontist/formulas");

    let require = std::env::var_os("FONTIST_REQUIRE_CORPUS").is_some();
    let Some(corpus) = corpus_dir() else {
        if require {
            panic!("FONTIST_REQUIRE_CORPUS is set but no corpus directory was found");
        }
        eprintln!(
            "skipping corpus conformance: set FONTIST_CORPUS to the fontist/formulas checkout"
        );
        return;
    };
    let mut paths = Vec::new();
    collect(&corpus, &corpus, &mut paths);
    paths.sort();
    if paths.len() != golden.corpus.formula_count {
        if require {
            panic!(
                "corpus {} has {} formulas, golden holds {}",
                corpus.display(),
                paths.len(),
                golden.corpus.formula_count
            );
        }
        eprintln!(
            "skipping corpus conformance: corpus has {} formulas, golden holds {} (pin {})",
            paths.len(),
            golden.corpus.formula_count,
            golden.corpus.commit
        );
        return;
    }

    for (name, expected) in &golden.canonical_for {
        assert_eq!(
            weights::canonical_for(name),
            *expected,
            "canonical_for({name:?})"
        );
    }
    for (suffix, expected) in &golden.pure_weight_name {
        assert_eq!(
            weights::pure_weight_name(suffix),
            *expected,
            "pure_weight_name({suffix:?})"
        );
    }

    let mut digest_lines = String::new();
    for relative in &paths {
        let path = corpus.join(relative);
        let yaml = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {relative}: {e}"));
        let formula = Formula::from_yaml_str(&yaml)
            .unwrap_or_else(|e| panic!("parse {relative}: {e}"));
        let decision = decision_for(&formula, &golden.specs);
        let mut canonical = String::new();
        canon(&decision, &mut canonical);
        let digest = sha256_hex(canonical.as_bytes());
        let expected = golden
            .digests
            .get(relative)
            .unwrap_or_else(|| panic!("golden has no digest for {relative}"));
        assert_eq!(&digest, expected, "decision divergence for {relative}");
        if let Some(sample) = golden.samples.get(relative) {
            assert_eq!(&decision, sample, "sample divergence for {relative}");
        }
        digest_lines.push_str(relative);
        digest_lines.push('\n');
        digest_lines.push_str(&digest);
        digest_lines.push('\n');
    }
    assert_eq!(paths.len(), golden.digests.len(), "golden digest count");
    assert_eq!(
        sha256_hex(digest_lines.as_bytes()),
        golden.corpus_sha256,
        "aggregate corpus digest"
    );
}
