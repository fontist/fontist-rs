//! Rust core for Fontist: formulas, manifests, weights.
//!
//! The kernel the language faces consume: fontist-ruby through magnus,
//! fontist-py through pyo3, fontist-ts/wasm through wasm-bindgen. The
//! semantics mirror the Ruby gem (`fontist/fontist`) module for module;
//! corpus-driven conformance tests keep the faces honest.

pub mod formulas;
pub mod index;
pub mod styles;
pub mod weights;

/// Version of this crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
