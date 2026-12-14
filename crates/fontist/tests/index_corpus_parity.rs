//! Corpus parity: the Rust index build against the Ruby gem's own
//! `Fontist::Index.rebuild` over the real formula corpus.
//!
//! Gated on `FONTIST_REPO` (the fontist gem checkout) and `FONTIST_GEM_HOME`
//! (a directory with the gem's bundle installed). The corpus defaults to
//! `~/.fontist/formulas/Formulas`. The Ruby side writes its three indexes
//! to a temp directory; this test parses them back and compares entry by
//! entry, so a divergence fails with the offending key.

use fontist::index::{build_indexes, FormulaIndexes};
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

/// Walk the corpus the way `Formula.all` does: `Dir[formulas_path.join("**/*.yml")]`,
/// which is every `*.yml` in filesystem enumeration order. Sorted here so the
/// comparison is stable; both sides consume the same explicit ordered list.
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
require "tempfile"

corpus = ENV.fetch("FONTIST_CORPUS")
list = JSON.parse(File.read(ENV.fetch("FONTIST_FILE_LIST")))
out = ENV.fetch("FONTIST_INDEX_OUT")

Fontist.formulas_path = corpus
formulas = list.filter_map { |path| Fontist::Formula.from_file(path, cache: false) }

dump = lambda do |index|
  index.entries_hash.map { |key, paths| [key, paths] }
end

default = Fontist::Indexes::DefaultFamilyFontIndex.new.build_with_formulas(formulas)
preferred = Fontist::Indexes::PreferredFamilyFontIndex.new.build_with_formulas(formulas)
filename = Fontist::Indexes::FilenameIndex.new.build_with_formulas(formulas)

File.write(out, JSON.generate(
  "default_family" => dump.call(default),
  "preferred_family" => dump.call(preferred),
  "filename" => dump.call(filename),
))
"#;

fn ruby_indexes(corpus: &Path, files: &[(String, String)]) -> FormulaIndexes {
    let repo = std::env::var("FONTIST_REPO").expect("FONTIST_REPO");

    let script = tempfile_path("ruby_index_dump.rb");
    fs::write(&script, RUBY_DUMP).expect("write ruby script");
    let out = tempfile_path("ruby_index_out.json");
    let list = tempfile_path("ruby_file_list.json");
    let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
    fs::write(&list, serde_json::to_string(&paths).expect("list json")).expect("write list");

    let status = Command::new("bundle")
        .args(["exec", "ruby", script.to_str().expect("script path")])
        .current_dir(&repo)
        .env("FONTIST_CORPUS", corpus)
        .env("FONTIST_FILE_LIST", &list)
        .env("FONTIST_INDEX_OUT", &out)
        .env("FONTIST_PATH", &std::env::temp_dir().join(format!("fontist-rs-index-home-{}", std::process::id())))
        .status()
        .expect("spawn bundle exec ruby");
    assert!(status.success(), "ruby index dump failed: {status}");

    let parsed: serde_json::Value = serde_json::from_str(&fs::read_to_string(&out).expect("read out"))
        .expect("parse ruby dump");
    FormulaIndexes {
        default_family: entries(&parsed, "default_family"),
        preferred_family: entries(&parsed, "preferred_family"),
        filename: entries(&parsed, "filename"),
    }
}

fn entries(parsed: &serde_json::Value, key: &str) -> Vec<(String, Vec<String>)> {
    parsed[key]
        .as_array()
        .expect("index array")
        .iter()
        .map(|pair| {
            let pair = pair.as_array().expect("pair");
            let paths = pair[1]
                .as_array()
                .expect("paths")
                .iter()
                .map(|path| path.as_str().expect("path").to_string())
                .collect();
            (pair[0].as_str().expect("key").to_string(), paths)
        })
        .collect()
}

fn tempfile_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fontist-rs-index-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn matches_the_ruby_index_build_over_the_formula_corpus() {
    if !gem_available() {
        eprintln!("skipping corpus parity: set FONTIST_REPO to the fontist gem checkout");
        return;
    }
    let corpus = corpus_dir().expect("formula corpus");
    let files = corpus_files(&corpus);
    assert!(files.len() > 100, "corpus looks empty: {} files", files.len());

    let (rust_indexes, unreadable) = build_indexes(&files, &corpus.to_string_lossy());
    let ruby_indexes = ruby_indexes(&corpus, &files);

    assert!(
        unreadable.is_empty(),
        "serde rejected formula files Ruby accepts: {:?}",
        unreadable.iter().map(|u| &u.path).collect::<Vec<_>>()
    );
    assert_eq!(rust_indexes.default_family, ruby_indexes.default_family, "default family index diverges");
    assert_eq!(
        rust_indexes.preferred_family, ruby_indexes.preferred_family,
        "preferred family index diverges"
    );
    assert_eq!(rust_indexes.filename, ruby_indexes.filename, "filename index diverges");
}
