# fontist-rs

Rust core for Fontist: formulas, manifests, weights, install planning.
The kernel the language faces consume:

- [`fontist/fontist`](https://github.com/fontist/fontist) (Ruby) through magnus — the `:native` product tier
- [`fontist/fontist-py`](https://github.com/fontist/fontist-py) (Python) through pyo3
- [`fontist/fontist-ts`](https://github.com/fontist/fontist-ts) (TypeScript/WASM) through the wasm32 C-ABI surface (`wasm` feature)

## Modules

`crates/fontist` mirrors the Ruby gem module-for-module:

- `formulas` — the formula model across schema versions (`fonts`,
  `font_collections`), `all_fonts` with collection `filename`/`source_filename`
  substitution, and `DeclaredWeights` keyed by `[family_name, type]`
  (fontist/formulas#327, fontist/fontist#603). Schema v4/v5 formulas parse
  unchanged; v6 is a backward-compatible extension of v5, so
  `Formula::v5_compatible` is true for 5 and 6 and `effective_schema_version`
  reports the declared version (4 when absent).
- `metadata` — formula v6 per-style metadata (`fontist/formulas#364`,
  `schema/formula-v6.schema.json`): `UnicodeCoverage` (`total_codepoints`,
  CSS `ranges`, optional `blocks`/`scripts`), `opentype_features`,
  `color_formats`, fvar `VariationAxis` (`tag`, optional `name`,
  `min`/`default`/`max`) and `NamedInstance` (`name`, optional
  `postscript_name`, `coordinates`), raw `fs_type`, and decoded `embedding`.
  `Style::metadata()` returns the typed `StyleMetadata`; `Formula::metadata()`
  projects the catalog view (`FormulaMetadata`: schema flags plus
  metadata-bearing styles in `all_fonts` order) with the same snake_case keys
  and omission rules as the public `formula-metadata.json` contract.
- `weights` — `canonical_for`, `pure_weight_name`, OS/2 `usWeightClass`
  reading through [`fontisan-rs`](https://github.com/fontist/fontisan-rs)
  (`file_weight`, per collection face), `resolve` (declared → OS/2 →
  canonical name), and `weights_for` (family + typographic + pure-weight
  sibling cuts, variable files skipped, folded named-instance labels)
- `index` — the formula index build (`build_indexes`: default-family,
  preferred-family and filename indexes)
- `styles` — `Css::Styles` face resolution, `parse`/`token`, and
  `faces_from_yaml`
- `format_spec` — `FormatSpec` (`from_options`, format/variable/axes
  predicates, weights request, instance coordinates)
- `manifest` — `locate`: per-label static default, variable-only fallback,
  `variable:` preference, `all_variants`, and per-`[style label, weight]` cut
  grouping (fontist/fontist#601)
- `plan` — install planning for a weights request: named-instance and
  sibling weight-family selection and variable instancing requests
  (fontist/fontist#591, #607)
- `wasm` (feature `wasm`) — the JSON-in/JSON-out C-ABI surface over
  linear memory (`fontist_kernel_abi_version`, `fontist_kernel_alloc`,
  `fontist_kernel_free`, `fontist_kernel_call`,
  `fontist_kernel_result_ptr`, `fontist_kernel_result_len`) exporting the
  weight, manifest locate, install plan, CSS face, format spec and formula
  metadata (`FORMULA_METADATA`, op 27) ops, plus the discovery, generic
  family and scoped resolution/fallback ops (ops 28-45)
- `env` / `fontconfig` — platform font-folder discovery from a `FontEnv`
  value (macOS Apple font assets, Windows, XDG, Flatpak, Haiku, fontconfig
  `<dir>`/`<remap-dir>`/`<include>` reader) and Office font folders. No
  process state: every path is derived from the passed environment
- `generic` — CSS generic family lists (`sans-serif`, `serif`, `monospace`,
  `system-ui`) per platform and service, resolved through a catalog lookup
- `metric` — metric-compatible candidates and the DesignCraft substitute
  family table
- `fallback` — CJK/Korean/Malayalam fallback chains and `sans_by_name`
- `scoped` — the scoped view (`ScopedFonts`): `own` document-local faces over
  the shared catalog (`faces`, fontist → user → system order),
  `canonical_family`, `has_family`, `has_style`, `face` (resolution with
  substitution/fallback flags), `exact_face`, `traits_of`, `linked_style`,
  `axes`, `substitute_family`, `replacement_face`, `fallback_for`,
  `postscript_face`, `families`, `family_infos`, `styles` and
  `generic_family` (fontist/fontist#706)
- `face_facts` — the bridge from `fontisan` 0.1.9's canonical face-facts
  document (`Font::face_facts_json`, `Font::traits`, `Font::codepoint_count`,
  `Font::coverage_ranges`, fontist/fontisan-rs#81) to the index face traits
  (names incl. WWS/localized aliases, PostScript name, weight/italic,
  kind/class/group, fvar axis facts, best-Unicode-cmap coverage count,
  coverage ranges and truncation flag) and `LocatedFont` rows; see
  `docs/face-facts.md` for the split with fontisan-rs and remaining API
  needs

## Features

- `fontisan-engine` (default) — OS/2 weight reading and the face-fact bridge
  through `fontisan-rs` (pinned to the latest published crate,
  `fontisan` 0.1.9).
- `wasm` — the wasm32 C-ABI surface. Build the artifact for the TypeScript
  port without the font engine; the host reads each face's OS/2 weight and
  supplies the `(path, collection_index, weight)` rows to the kernel:

  ```sh
  cargo build --release --target wasm32-unknown-unknown \
    -p fontist --no-default-features --features wasm
  ```

## Conformance

- Unit tests cover each module, including OS/2 reads over minimal sfnt/TTC
  fixtures.
- `tests/corpus_conformance.rs` runs the
  [`fontist/formulas`](https://github.com/fontist/formulas) corpus through
  the kernels and compares every decision with goldens generated from the
  Ruby tier by `scripts/generate_corpus_goldens.rb`
  (`tests/goldens/corpus_goldens.json`). The corpus is resolved from
  `FONTIST_CORPUS`, `.corpus/formulas/Formulas`, or
  `~/.fontist/formulas/Formulas`; CI fetches the pinned commit.
- `tests/index_corpus_parity.rs`, `tests/styles_corpus_parity.rs` and
  `tests/weights_ruby_parity.rs` are gated on `FONTIST_REPO` and compare
  directly against the Ruby gem.
- The scoped resolution/fallback policy and discovery tables are pinned to
  the Ruby reference tier by the Ruby gem's product-kernel conformance
  goldens (`spec/fixtures/conformance/goldens.json`), which every tier
  (ruby, native magnus, ffi cdylib) must reproduce; the Rust unit tests
  cover the same policy cases directly.

## Conventions

- Semantics mirror the Ruby gem module-for-module; divergence is a bug.
- No font-binary parsing here — that is `fontisan-rs`'s job; this crate
  consumes its documents (`face_facts` reads `fontisan`'s canonical
  face-facts document, fontist/fontisan-rs#81).
- Font discovery, the catalog/index, scoped views, resolution and fallback
  policy are Fontist's; pure per-face facts (names, kinds, metrics,
  vertical metrics, features, shaping) are fontisan-rs's.
