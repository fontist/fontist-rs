# Fontist / fontisan-rs face-fact split (fontist/fontist#706)

## The split

Fontist owns **discovery, the catalog/index, scoped views, resolution and
fallback policy**. fontisan-rs owns **pure per-face facts**: names (including
WWS and localized aliases), kinds/classification, metrics, vertical metrics,
OpenType features, character coverage and shaping.

This crate implements Fontist's side:

- `env` / `fontconfig`: platform font folders (`FontEnv` value, not the
  process environment): macOS system/user folders and Apple font assets
  (`/System/Library/AssetsV2/com_apple_MobileAsset_Font*`), Windows system and
  per-user folders, Linux/BSD XDG folders, Flatpak host folders, Haiku
  folders, and the fontconfig `<dir>` / `<remap-dir>` / `<include>` reader
  (bounded depth, file count, file size and directory entries). Office font
  folders are exposed separately.
- `generic`: CSS generic family lists (`sans-serif`, `serif`, `monospace`,
  `system-ui`) per platform plus caller-supplied service names, resolved
  through a catalog lookup.
- `metric`: metric-compatible candidates and the substitute family table.
- `fallback`: CJK (Japanese, Simplified/Traditional Chinese, Korean,
  Korean-sans) and Malayalam fallback chains, `sans_by_name`.
- `scoped`: `ScopedFonts { own, faces }` with `canonical_family`,
  `has_family`, `has_style`, `face` (resolution), `exact_face`, `find`,
  `traits_of`, `linked_style`, `axes`, `substitute_family`,
  `replacement_face`, `fallback_for` / `fallback_for_styled`,
  `postscript_face`, `families`, `family_infos`, `styles`, `generic_family`.

Everything is a pure function of its arguments (a `FontEnv`, located index
rows, and caller-supplied character coverage). There is no process-global
state, so a caller such as Arrolio selects fonts deterministically for any
environment.

Two invariants carry through `scoped`:

- **A substitute is still missing original**: `substitute_family` returns a
  stand-in without changing `has_family`; `Substitute::original_missing` says
  whether the requested family is installed; a `Resolution` reports
  `original_missing`, `substituted`, `fallback`, `exact_family` and
  `exact_style`.
- **No silent substitution**: `face` reports the substitution flags and
  `exact_face` returns `None` rather than another style or family.

## Policy sources and attribution

The policy semantics and the pure tables are adapted from:

- DesignCraft (`storytold/designcraft`, main `f141dd47`): `scoped.rs`
  (`crates/fonts/src/fontdb/scoped.rs`), `names.rs`, `fallback.rs`, `kind.rs`,
  `group.rs`. MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the
  DesignCraft contributors.
- craft-font-catalog (`storytold/craft-libs`, rev
  `80903f65e3bde87b7fceca75753fa21a24e124ee`): `env.rs`, `fontconfig.rs`,
  `generic.rs`, `metric.rs`. MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft
  Team and the Craft contributors.

The adaptation expresses the policy over Fontist's index rows (`LocatedFont`)
instead of loaded font bytes. DesignCraft's bundled fonts and Craft's font
store are not part of Fontist; Fontist's own installed-font directory joins
the catalog as explicit rows in precedence order (fontist → user → system).

## Index format v5 traits

`LocatedFont` (and the Ruby `Fontist::SystemIndexFont`, index generation
`INDEX_FORMAT_VERSION = 5`, stale v4 indexes rebuild once) carries optional
face traits:

| field | meaning |
| --- | --- |
| `wws_family_name`, `wws_subfamily_name` | WWS names (name IDs 21/22) |
| `family_aliases`, `style_aliases` | other (localized/legacy) family/style names |
| `postscript_name` | PostScript name (name ID 6) |
| `kind` | `truetype`, `opentype`, `variable`, `color` |
| `font_class` | `serif`, `slab-serif`, `sans-serif`, `script`, `monospaced`, `decorative`, `symbol`, `other` |
| `group`, `native_name` | font-menu group (`western`, `japanese`, `chinese-simplified`, `chinese-traditional`, `korean`) and a CJK family's own-language name |
| `weight`, `italic` | style traits |
| `axis_facts` | variable-font axes (`tag`, `name`, `min`, `default`, `max`) |

`FaceFacts` (the bridge document) also carries:

- `codepoint_count` — the number of mapped codepoints in the face's chosen
  (best Unicode) cmap subtable;
- `coverage_ranges` — sorted inclusive `(start, end)` pairs from the
  canonical document's `coverage.ranges` (the same chosen cmap subtable);
- `coverage_ranges_truncated` — true when the canonical document capped
  `coverage.ranges` at its 8,192-entry limit (`codepoint_count` still counts
  every mapped codepoint).

Both coverage fields are additive: older documents without `coverage.ranges`
deserialize to an empty list and `false`. The `LocatedFont` index traits stay
as they were.

All index-trait fields are optional and omitted from serialization when
unset, so the older kernel operations' wire shapes are unchanged.

## fontisan-rs#81 face facts

This crate pins the published `fontisan` crate at **0.1.9**, which ships the
canonical per-face facts document from fontist/fontisan-rs#81:

- `fontisan::sfnt::facts::face_facts_json(&Font)` / `Font::face_facts_json()`:
  the canonical schema (names including WWS and localized aliases, traits,
  kind/PANOSE, menu group + native name, line and vertical metrics, feature
  inventory, variation axes with raw 16.16 values, named instance count,
  coverage count and `coverage.ranges`), shared with the C ABI's
  `OP_FACE_FACTS` (17).
- `Font::traits()` (`FaceTraits { weight, italic }`), `Font::face_index()`,
  `Font::codepoint_count()`, `Font::coverage_ranges()`, and the shaping entry
  points.

fontisan 0.1.9 selects the best Unicode cmap subtable (format 12 `(3,10)` /
`(0,4)` preferred over format 4 `(3,1)`) for `codepoint_count` and
`coverage_ranges`, so a supplementary-plane cmap font can report a larger
coverage count and ranges than fontisan 0.1.8 did. Shaping, `glyph_for` and
the other quick wins in 0.1.9 (complex-script shaping, `ShapeLimits` scaling,
HVAR/VVAR variations) do not change the kernel's wire operations.

`face_facts.rs` consumes that boundary: `read_face_facts` loads the face with
`fontisan::sfnt::Font`, renders `face_facts_json()` and maps its JSON schema
to [`FaceFacts`](crate::face_facts::FaceFacts), taking weight/italic from
`Font::traits()` and the codepoint count from `Font::codepoint_count()`; the
coverage ranges and truncation flag come from the document's `coverage`
object; axis display names resolve through the face's `name` table by
`name_id`. The earlier interim classification code (PANOSE/IBM class,
name-language and code-page groups) is gone — kind, class and group are
fontisan-rs facts.

Still open beyond the current canonical document (none blocks Fontist's
selection policy):

1. **Per-instance PostScript names** (`psname` helpers) when a variable
   font's named instances need distinct PostScript names; the index stores
   the file face's PostScript name.
2. Vertical metrics, line metrics and OpenType feature tags are in the
   canonical document (and typed accessors) but are not projected into the
   index: Fontist's discovery/resolution/fallback policy does not use them.

The policy modules in `scoped`, `generic`, `metric`, `fallback`, `env` and
`fontconfig` do not parse font bytes; they consume only `LocatedFont` rows and
caller inputs. The optional lazy coverage provider
(`coverage::FontisanCoverage`) is the `fontisan-engine` bridge for the
`ScopedFonts::fallback_for_auto` / `replacement_face_auto` paths and reads
fontisan's authoritative `Font::coverage_ranges()` per face, cached by
`(path, collection_index)`; without the feature those paths use `NoCoverage`.
See `docs/discovery.md` for the coverage seam, optional platform font
listing and incremental reload (fontist/fontist-rs#14).

`face_facts` also exposes the bridge helpers these pieces use:
`read_coverage_ranges(bytes, font_index)`, `read_coverage_ranges_path(path,
collection_index)` (untruncated best-Unicode-cmap ranges) and
`read_located_file(path)` (one `LocatedFont` row per face in collection order;
collections `Some(0)`, `Some(1)`, ..., single-face files `None`).

## MSRV and dependencies

- Edition 2021, no `rust-version` floor is raised by this work; the code uses
  only stable features available well below the 1.95 toolchain the CI uses
  and no C or system dependencies (fontconfig is read as XML, not linked).
- `fontisan` is pinned to the published 0.1.9 crate (`Cargo.toml` /
  `Cargo.lock`); `fontisan-engine` remains an optional feature so the wasm
  and no-default-features builds carry the pure decision kernels alone.
- The opt-in platform-listing features add only pure-Rust, target-gated
  bindings: `platform-macos` uses `objc2-core-text` / `objc2-core-foundation`
  0.3.2 (MSRV 1.71), `platform-windows` uses `windows` /
  `windows-registry` 0.101 (MSRV 1.85). Both stay within the 1.85 MSRV floor,
  have no C build scripts and compile no C; non-host targets and the default
  features pull in neither. The wasm32 build enables neither feature.
