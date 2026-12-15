//! Corpus parity: the Rust style matching against the Ruby gem's own
//! `Fontist::Css::Styles` over the real formula corpus.
//!
//! Gated on `FONTIST_REPO` (the fontist gem checkout). The corpus defaults to
//! `~/.fontist/formulas/Formulas`. The Ruby side resolves each formula's
//! faces (weight, italic, style index in `Formula#all_fonts` order); this
//! test runs the same resolution over the same YAML and compares pair by
//! pair, so a divergence fails with the offending formula path.

use fontist::styles::faces_from_yaml;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn corpus_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FONTIST_CORPUS") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")?;
    let dir = PathBuf::from(home).join(".fontist/formulas/Formulas");
    dir.is_dir().then_some(dir)
}

fn gem_available() -> bool {
    std::env::var_os("FONTIST_REPO").is_some()
}

fn corpus_files(dir: &Path) -> Vec<(String, String)> {
    let mut paths = Vec::new();
    walk(dir, &mut paths);
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let yaml = fs::read_to_string(&path).ok()?;
            Some((path.to_string_lossy().into_owned(), yaml))
        })
        .collect()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("yml") {
            out.push(path);
        }
    }
}

const RUBY_DUMP: &str = r#"
require "bundler/setup"
require "fontist"
require "yaml"
require "json"

corpus = ENV.fetch("FONTIST_CORPUS")
list = JSON.parse(File.read(ENV.fetch("FONTIST_FILE_LIST")))
out = ENV.fetch("FONTIST_STYLES_OUT")

Fontist.formulas_path = corpus
result = {}
list.each do |path|
  formula = Fontist::Formula.from_file(path, cache: false)
  next unless formula
  styles = formula.all_fonts.flat_map(&:styles)
  index_by_id = styles.each_with_index.to_h { |s, i| [s.object_id, i] }
  result[path] = Fontist::Css::Styles.faces(formula).map do |face|
    [face.weight, face.italic, index_by_id.fetch(face.style.object_id)]
  end
end
File.write(out, JSON.generate(result))
"#;

type Faces = Vec<(i32, bool, usize)>;

fn ruby_faces(corpus: &Path, files: &[(String, String)]) -> Vec<(String, Faces)> {
    let repo = std::env::var("FONTIST_REPO").expect("FONTIST_REPO");

    let dir = std::env::temp_dir().join(format!("fontist-rs-styles-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    let script = dir.join("ruby_styles_dump.rb");
    let out = dir.join("ruby_styles_out.json");
    let list = dir.join("ruby_styles_file_list.json");
    fs::write(&script, RUBY_DUMP).expect("write ruby script");
    let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    fs::write(&list, serde_json::to_string(&paths).expect("list json")).expect("write list");

    let status = Command::new("bundle")
        .args(["exec", "ruby", script.to_str().expect("script path")])
        .current_dir(&repo)
        .env("FONTIST_CORPUS", corpus)
        .env("FONTIST_FILE_LIST", &list)
        .env("FONTIST_STYLES_OUT", &out)
        .env(
            "FONTIST_PATH",
            std::env::temp_dir().join(format!("fontist-rs-styles-home-{}", std::process::id())),
        )
        .status()
        .expect("spawn bundle exec ruby");
    assert!(status.success(), "ruby styles dump failed: {status}");

    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&out).expect("read out"))
            .expect("parse ruby dump");
    parsed
        .as_object()
        .expect("dump object")
        .iter()
        .map(|(path, faces)| {
            let faces = faces
                .as_array()
                .expect("faces array")
                .iter()
                .map(|face| {
                    let face = face.as_array().expect("face");
                    (
                        face[0].as_i64().expect("weight") as i32,
                        face[1].as_bool().expect("italic"),
                        face[2].as_u64().expect("index") as usize,
                    )
                })
                .collect();
            (path.clone(), faces)
        })
        .collect()
}

#[test]
fn matches_the_ruby_style_matching_over_the_formula_corpus() {
    if !gem_available() {
        eprintln!("skipping corpus parity: set FONTIST_REPO to the fontist gem checkout");
        return;
    }
    let corpus = corpus_dir().expect("formula corpus");
    let files = corpus_files(&corpus);
    assert!(
        files.len() > 100,
        "corpus looks empty: {} files",
        files.len()
    );

    let ruby = ruby_faces(&corpus, &files);
    let yamls: std::collections::HashMap<&str, &str> = files
        .iter()
        .map(|(path, yaml)| (path.as_str(), yaml.as_str()))
        .collect();

    assert!(
        ruby.len() > 100,
        "ruby corpus looks empty: {} formulas",
        ruby.len()
    );
    for (path, expected) in &ruby {
        let yaml = yamls.get(path.as_str()).expect("formula yaml");
        let faces = faces_from_yaml(yaml)
            .unwrap_or_else(|e| panic!("{path}: serde rejected the formula: {e}"));
        let got: Faces = faces
            .iter()
            .map(|f| (f.weight, f.italic, f.style_index))
            .collect();
        assert_eq!(&got, expected, "style faces diverge for {path}");
    }
}
