//! Rust core for Fontist: formulas, manifests, weights, install planning.
//!
//! The kernel the language faces consume: fontist-ruby through magnus,
//! fontist-py through pyo3, fontist-ts through the wasm32 C-ABI surface
//! (`wasm` feature, `src/wasm.rs`). The semantics mirror the Ruby gem
//! (`fontist/fontist`) module for module; corpus-driven conformance tests
//! keep the faces honest.

pub mod catalog;
pub mod coverage;
pub mod env;
pub mod face_facts;
pub mod fallback;
pub mod fontconfig;
pub mod format_spec;
pub mod formulas;
pub mod generic;
pub mod index;
pub mod located;
pub mod manifest;
pub mod metadata;
pub mod metric;
pub mod plan;
pub mod platform;
pub mod scoped;
pub mod styles;
pub mod weights;

#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(all(test, feature = "fontisan-engine"))]
mod test_support;

/// Version of this crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
