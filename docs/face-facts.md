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

All fields are optional and omitted from serialization when unset, so the
older kernel operations' wire shapes are unchanged.

## fontisan-rs#81 API needs

The published `fontisan` crate is pinned at its latest published version
(0.1.7). Its public sfnt model (`fontisan::sfnt::Font`, `Name`, `Os2`, `Head`,
`Post`, `Fvar`, table directory) lets the interim `face_facts` bridge read:
legacy and typographic names, WWS names (IDs 21/22), localized aliases,
PostScript name, OS/2 weight and italic bits, fvar axes (converted from fixed
16.16 raw values), file format, PANOSE-based class and a name-language /
codepage-based group.

The following per-face facts are **not** exposed by fontisan 0.1.7 and should
be served by fontisan-rs#81 once available:

1. A typed **`FaceFacts` document** per face (`font_index` of a TTC/OTC):
   - names: family/subfamily/typographic/preferred, WWS family/subfamily,
     localized family/style aliases, PostScript name and per-instance
     PostScript name (fvar `postscript_name_id` / STAT, as DesignCraft's
     `psname.rs` computes it);
   - kind: `truetype` / `opentype` / `variable` / `color`, font class and
     PANOSE numbers;
   - group and native family name (from the `meta` table's `dlng`/`slng`
     tags and name languages; the bridge uses name languages and OS/2 code
     pages only);
   - style traits: OS/2 weight, italic/bold, width.
2. **Cmap coverage ranges** per face (`Vec<(u32, u32)>`), so `fallback_for`
   and `replacement_face` can score characters without the caller building
   ranges.
3. **Vertical metrics and ideographic em-box facts** (`vmtx`, `VORG`,
   `BASE`), **horizontal metrics** (`hmtx`), and **OpenType feature tags**
   including stylistic-set names — owned by fontisan-rs for layout and
   feature consumer contracts (not needed by Fontist's selection policy).

The Rust side should expose one call per face index (e.g.
`Font::face_facts(index) -> FaceFacts`) and a batch scan entry
(`scan_face_facts(paths)`) mirroring the existing `scan` rows, so Fontist's
index build consumes it without reading tables itself. Once that exists,
`face_facts.rs` shrinks to a thin adapter; the policy modules in `scoped`,
`generic`, `metric`, `fallback`, `env` and `fontconfig` do not change.

## MSRV and dependencies

- Edition 2021, no `rust-version` floor is raised by this work; the code uses
  only stable features available well below the 1.95 toolchain the CI uses
  and no C or system dependencies (fontconfig is read as XML, not linked).
- `fontisan` is pinned to the published 0.1.7 crate (`Cargo.toml` /
  `Cargo.lock`); `fontisan-engine` remains an optional feature so the wasm
  and no-default-features builds carry the pure decision kernels alone.
