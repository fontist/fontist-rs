# Discovery, coverage providers and incremental reload (fontist/fontist-rs#14)

This crate's discovery stack keeps folder discovery as the default and
cross-platform, adds optional platform font-listing sources, and exposes a
file-stamp-based incremental reload over discovered font files. It also wires
fontisan-rs's per-face coverage ranges into the scoped fallback and
replacement policy so callers no longer have to hand-build `Coverage`.

The index format stays **v5 compatible**: `LocatedFont`'s fields and wire
shape are unchanged (no new index fields are added), and `FaceFacts` keeps
its additive `coverage_ranges` / `coverage_ranges_truncated` fields from
0.1.5.

## Coverage-range provider seam

Character coverage is a per-face fact owned by fontisan-rs; the selection
policy is Fontist's. `crate::coverage` owns the seam:

- `Coverage`, `CoverageRanges`, `RangeCoverage` and `NoCoverage` now live in
  `fontist::coverage` and remain re-exported from `fontist::scoped`, so
  existing `use fontist::scoped::RangeCoverage` callers are unchanged.
- `RangeCoverage::from_face_facts(rows)` builds a precomputed table from
  `(path, collection_index, FaceFacts)` rows using each face's
  `coverage_ranges`; `RangeCoverage::from_located_facts(rows)` takes
  `(LocatedFont, FaceFacts)` pairs. The canonical document caps its ranges at
  its entry limit (`coverage_ranges_truncated`); use the live provider when
  untruncated ranges matter.
- `FontisanCoverage` (feature `fontisan-engine`, default) is the lazy default
  provider: on first lookup of a `(path, collection_index)` it reads the face
  through fontisan-rs's best-Unicode-cmap range accessor (`Font::coverage_ranges`,
  format 12 preferred over format 4, untruncated) and caches the result,
  including misses. A missing file, corrupt font, face without a Unicode cmap,
  empty path (the synthetic last-resort face) or out-of-range/negative
  collection index yields no coverage and never panics. Clones share the
  cache; the provider is `Send + Sync`.
- `FontisanCoverage::invalidate`, `invalidate_path`, `invalidate_delta` and
  `clear` drop cached coverage after a file changes or is removed;
  `invalidate_delta` takes a `catalog::FontReload` and forgets every changed
  and removed path. `ranges` / `ranges_for` expose the cached ranges and
  `cached_len` reports the number of cached faces.

Scoped auto paths (additive; existing methods keep their signatures):

```rust
let scope = ScopedFonts::new(&own, &faces);
let fallback = scope.fallback_for_auto('କ', exclude, None, None);
let styled = scope.fallback_for_styled_auto('କ', exclude, Some("en"), Some(false));
let replacement = scope.replacement_face_auto("Calibri", "Regular", &chars);
```

`fallback_for_auto`, `fallback_for_styled_auto` and `replacement_face_auto`
use `FontisanCoverage` with `fontisan-engine`; without the feature (the wasm
and kernel-only builds) they use `NoCoverage`, since no file reading is
available there and the host supplies coverage to the existing methods. A
host making many lookups can construct one `FontisanCoverage` and pass it to
the existing `fallback_for` / `fallback_for_styled` / `replacement_face`
methods to share its cache across calls.

`face_facts` also exposes the bridge helpers the provider uses:
`read_coverage_ranges(bytes, index)`, `read_coverage_ranges_path(path,
collection_index)` and `read_located_file(path)` (one row per face in
collection order; collections carry `Some(0)`, `Some(1)`, ..., single-face
files `None`).

## Optional platform font listing

Folder discovery (`env::font_dirs`, `fontconfig`, `catalog`) stays the default
and cross-platform. `fontist::platform` adds opt-in sources behind
target-gated features; non-host platforms pull in no platform binding:

| feature | target | binding | source |
| --- | --- | --- | --- |
| `platform-macos` | `macos` | `objc2-core-text` 0.3.2, `objc2-core-foundation` 0.3.2 (pure Rust, MSRV 1.71) | CoreText available font collection descriptors (`CTFontCollectionCreateFromAvailableFonts` + `CTFontCollectionCreateMatchingFontDescriptors`: URL, family, style, PostScript/display names) and `CTFontManagerCopyAvailableFontURLs` for URL-only entries |
| `platform-windows` | `windows` | `windows` 0.101, `windows-registry` 0.101 (pure Rust, MSRV 1.85) | DirectWrite system font collection (family, face, PostScript name, weight, slant, file and collection face index), GDI-loaded fonts through `IDWriteGdiInterop::CreateFontFaceFromHdc`, and the machine/per-user font registry keys (`HKLM`/`HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts`) as a file fallback |

No C build scripts and no compiled C are added. Features are off by default;
`cargo build --features platform-macos` on macOS and
`--features platform-windows` on Windows opt in.

- `platform::is_available()` reports whether the compiled target has a native
  listing source.
- `platform::list_fonts()` returns `Vec<LocatedFont>` rows (path, collection
  index where the platform exposes one, family/style names, PostScript name,
  weight/italic where available), deterministically sorted and deduplicated.
  CoreText rows carry no collection index; Windows rows carry the DirectWrite
  face index (for `.ttc`/`.otc` files or non-zero indices).
- `platform::list_files()` returns the sorted unique file paths.
- Platform sources are best-effort: a failing platform API leaves the listing
  empty (or leaves the source out) rather than failing the caller. Fontist's
  folder-based face facts and coverage come from `face_facts` /
  `FontisanCoverage` as usual; `FontCatalog::with_platform_listing()` reads
  the listed files each refresh and reads full facts from them with
  `fontisan-engine`.

On other targets, or without the features, `list_fonts` and `list_files`
return empty and `is_available` is false.

## Incremental reload

`fontist::catalog::FontCatalog` is the host-independent discovery/reload seam
over directories and files:

- Sources: `new`, `from_dirs`, `from_env(&FontEnv)` (the platform font folders),
  `add_dir` (recursive; `.ttf`, `.otf`, `.ttc`, `.otc` in any case), `add_file`
  (explicit file, any extension — for font services and platform listings),
  and `with_platform_listing` / `set_platform_listing` (include
  `platform::list_files()` on every refresh).
- Each tracked file carries a `FileStamp { len, modified }` and its located
  faces (`FontFile`). With `fontisan-engine` a file yields one row per
  readable face (collections `Some(0)`, `Some(1)`, ...; single files `None`)
  with its face traits; without the feature it yields one path-only row and
  the host supplies per-face facts. A file with a font extension that cannot
  be parsed is tracked with no faces and is re-read when its stamp changes.
- `refresh(&mut self) -> FontReload` rescans all sources and returns the
  delta: `added` (new files), `changed` (stamp or discovered path changed,
  faces re-read), `removed` (gone or unreadable, with last-known faces).
  Unchanged files are not re-read. The `generation` increments only when the
  delta is non-empty; an empty delta means the snapshot is unchanged. The
  first refresh reports every discovered file as added.
- `files()` and `entries()` return the tracked files / located rows in
  deterministic source order: directories in the order added (each
  directory's files sorted), then explicit files in order, then platform
  files sorted; collection faces follow collection index. A file reachable
  through more than one source is tracked once at its first occurrence
  (canonical-path identity, case-folded on Windows). Duplicate folders,
  loops through links and a top-level `.staging` folder are skipped.
- `FontCatalog` holds no global state and is `Send + Sync`; `refresh` takes
  `&mut self`, so a shared catalog is wrapped by the host (for example
  `Arc<Mutex<FontCatalog>>`). `FontisanCoverage` is independently `Send +
  Sync` and clone-shared.

Reload and coverage together:

```rust
let mut catalog = FontCatalog::from_env(&FontEnv::from_process())
    .with_platform_listing();
let coverage = FontisanCoverage::new();
let _ = catalog.refresh(); // initial snapshot: every file is added
// ... later, in a long-lived process:
let delta = catalog.refresh();
coverage.invalidate_delta(&delta);
let rows = catalog.entries(); // feed ScopedFonts::new(&own, &rows)
```

A document's own font folder remains **host policy**: Fontist does not impose
a file-count or size cap on document fonts. A host that confines them applies
its own caps (for example 200 files / 256 MB / 512 MB) and passes the admitted
files or folder as explicit sources.

## Adaptations and attribution

The platform listing mirrors DesignCraft (`storytold/designcraft` main
`f141dd47`, `crates/fonts/src/mac_fonts.rs`,
`crates/fonts/src/fontdb/system.rs`) and craft-libs (`storytold/craft-libs`
rev `80903f65e3bde87b7fceca75753fa21a24e124ee`,
`crates/font-catalog/src/system.rs`, `crates/font-os-windows/src/gdi.rs`);
the reload delta follows DesignCraft's `FontDb::reload_fonts` file-stamp
approach. MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the
DesignCraft/Craft contributors.
