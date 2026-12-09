# fontist-rs

Rust core for Fontist: formulas, manifests, weights. The kernel the
language faces consume:

- [`fontist/fontist`](https://github.com/fontist/fontist) (Ruby) through magnus — the `:native` product tier
- [`fontist/fontist-py`](https://github.com/fontist/fontist-py) (Python) through pyo3
- [`fontist/fontist-ts`](https://github.com/fontist/fontist-ts) (TypeScript/WASM) through wasm-bindgen

## Status

Bootstrap. `crates/fontist` carries the first two kernels, mirrored
module-for-module from the Ruby gem:

- `weights` — the canonical CSS name mapping (`Weights.canonical_for`)
- `formulas` — the v5 formula model and the `[family_name, type]`-keyed
  declared-weight map (fontist/formulas#327, fontist/fontist#603)

## Scope of the port

Tracked in the issues; the order follows the Ruby gem's weight machinery:

1. formula model (v5 schema) — done
2. weights resolution (canonical map; OS/2 reading moves to
   [`fontisan-rs`](https://github.com/fontist/fontisan-rs), which already
   parses SFNT tables)
3. manifest format spec and the static/variable selection contract
   (fontist/fontist#601)
4. install planning (named-instance selection, fontist/fontist#591)
5. conformance corpus: the faces run the
   [`fontist/formulas`](https://github.com/fontist/formulas) corpus
   through the same decisions the Ruby gem makes

## Conventions

- Semantics mirror the Ruby gem module-for-module; divergence is a bug.
- No font-binary parsing here — that is `fontisan-rs`'s job; this crate
  consumes its documents.
