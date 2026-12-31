//! Parity of the OS/2 weight read and weight resolution against the Ruby
//! gem's `Fontist::Weights` over the gem's real example fonts (including a
//! multi-face TTC, whose faces carry their own `usWeightClass`).
//!
//! Gated on `FONTIST_REPO` (the fontist gem checkout with its bundle
//! installed); the Ruby side reads the same files through fontisan and this
//! test asserts the Rust kernel returns the same values.

use fontist::weights::{file_weight, resolve};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn gem_available() -> bool {
    std::env::var_os("FONTIST_REPO").is_some()
}

const RUBY_DUMP: &str = r#"
require "bundler/setup"
require "fontist"
require "json"

examples = File.join(ENV.fetch("FONTIST_REPO"), "spec", "examples", "fonts")
out = ENV.fetch("FONTIST_WEIGHTS_OUT")
regular = File.join(examples, "overpass-regular.otf")
heavy = File.join(examples, "Lato-Heavy.ttf")
collection = File.join(examples, "NotoSansOriya.ttc")

result = {
  "regular" => Fontist::Weights.file_weight(regular),
  "heavy" => Fontist::Weights.file_weight(heavy),
  "ttc_default" => Fontist::Weights.file_weight(collection),
  "ttc_bold" => Fontist::Weights.file_weight(collection, font_index: 1),
  "missing" => Fontist::Weights.file_weight("/nonexistent.ttf"),
  "resolve_heavy" => Fontist::Weights.resolve("Heavy", nil, heavy),
  "resolve_declared" => Fontist::Weights.resolve("Bold", 400, regular),
  "resolve_regular" => Fontist::Weights.resolve("Bold", nil, regular),
  "resolve_fallback" => Fontist::Weights.resolve("SemiBold", nil, "/nonexistent.ttf"),
  "resolve_book" => Fontist::Weights.resolve("Book", nil, "/nonexistent.ttf"),
}
File.write(out, JSON.generate(result))
"#;

#[test]
fn matches_the_ruby_weights_read_and_resolution_on_real_fonts() {
    if !gem_available() {
        eprintln!("skipping weights parity: set FONTIST_REPO to the fontist gem checkout");
        return;
    }
    let repo = std::env::var("FONTIST_REPO").expect("FONTIST_REPO");
    let dir = PathBuf::from(format!("{repo}/spec/examples/fonts"));
    let regular = dir.join("overpass-regular.otf");
    let heavy = dir.join("Lato-Heavy.ttf");
    let collection = dir.join("NotoSansOriya.ttc");
    for path in [&regular, &heavy, &collection] {
        assert!(path.exists(), "missing example font {}", path.display());
    }

    let temp = std::env::temp_dir().join(format!(
        "fontist-rs-weights-{}-{}.json",
        std::process::id(),
        "parity"
    ));
    let script = std::env::temp_dir().join(format!(
        "fontist-rs-weights-{}-{}.rb",
        std::process::id(),
        "parity"
    ));
    fs::write(&script, RUBY_DUMP).expect("write ruby script");

    let status = Command::new("bundle")
        .args(["exec", "ruby", script.to_str().expect("script path")])
        .current_dir(&repo)
        .env("FONTIST_REPO", &repo)
        .env("FONTIST_WEIGHTS_OUT", &temp)
        .env("FONTIST_PURE_RUBY", "1")
        .env(
            "FONTIST_PATH",
            std::env::temp_dir().join(format!("fontist-rs-weights-home-{}", std::process::id())),
        )
        .status()
        .expect("spawn bundle exec ruby");
    assert!(status.success(), "ruby weights dump failed: {status}");
    let ruby: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&temp).expect("read weights dump"))
            .expect("parse weights dump");

    let regular = regular.to_string_lossy().into_owned();
    let heavy = heavy.to_string_lossy().into_owned();
    let collection = collection.to_string_lossy().into_owned();

    let integer = |key: &str| ruby[key].as_i64().map(|value| value as i32);
    assert_eq!(file_weight(&regular, None), integer("regular"));
    assert_eq!(file_weight(&heavy, None), integer("heavy"));
    assert_eq!(file_weight(&collection, None), integer("ttc_default"));
    assert_eq!(file_weight(&collection, Some(1)), integer("ttc_bold"));
    assert_eq!(file_weight("/nonexistent.ttf", None), integer("missing"));

    assert_eq!(
        resolve("Heavy", None, file_weight(&heavy, None)),
        integer("resolve_heavy")
    );
    assert_eq!(
        resolve("Bold", Some(400), file_weight(&regular, None)),
        integer("resolve_declared")
    );
    assert_eq!(
        resolve("Bold", None, file_weight(&regular, None)),
        integer("resolve_regular")
    );
    assert_eq!(resolve("SemiBold", None, None), integer("resolve_fallback"));
    assert_eq!(resolve("Book", None, None), integer("resolve_book"));
}
