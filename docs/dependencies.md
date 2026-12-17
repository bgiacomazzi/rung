# Dependencies

Rung keeps its dependency list short because it parses files nobody has
vetted. Versions are pinned by the three lock files (`Cargo.lock`,
`app/Cargo.lock`, `web/Cargo.lock`), which are committed. `licenses/`
holds the notices and licence texts a release carries.

## Checking licences and advisories

The check is [`cargo deny`](https://github.com/EmbarkStudios/cargo-deny),
with `deny.toml` at the root for the command line, the library crates and
the web build, and `app/deny.toml` for the desktop app:

```
cargo deny check licenses advisories
cargo deny --manifest-path app/Cargo.toml check licenses advisories
cargo deny --manifest-path web/Cargo.toml --config deny.toml check licenses advisories
```

`tools/check.sh` runs all three where `cargo deny` is installed, and
`tools/notices-check.sh`, which holds the files in `licenses/` to what each
released form compiles in. The advisory check fetches the RustSec database,
so it needs the network on the machine that runs it; nothing in Rung does.

When you add a dependency: add it to `[workspace.dependencies]` in the root
`Cargo.toml`, add it to the tables below, and make the files in `licenses/`
again (the README there says how).

## What each crate is for

| Crate | Used by | Why |
|---|---|---|
| `serde` (with `derive`), `serde_json` | most crates | The model, the change list and the cross-reference serialise to JSON for `--json` and for the app. `serde_json` also reads Rung's own JSON form, the TwinCAT ladder editor's JSON and the header of the tag-role weights. |
| `sha2` | `rung-model`, `rung-safe`, `rung-tia` | SHA-256 for fingerprints, for file-name slugs and for the hashes of the TIA Portal container. |
| `unicode-normalization` | `rung-model` | Canonical text is in Unicode NFC. |
| `roxmltree` | `rung-safe` | Read-only XML tree. Rung adds its own scan in front of it (`rung_safe::xml::check`). |
| `flate2` (feature `rust_backend` only) | `rung-safe`, `rung-pdf`, `rung-sheet` | gzip, zlib and deflate in pure Rust, every use behind a size cap. The zip reader in `rung-safe` is Rung's own code and takes only the deflate stream and the CRC-32 from it. |
| `matrixmultiply` | `rung-roles` | The matrix product of the tag-role model, on the processor. |
| `pdf-writer`, `ttf-parser` (feature `std` only), `subsetter` | `rung-pdf` | The objects of a PDF file; glyph numbers and widths of the four fonts carried in the crate; each font cut down to the glyphs a document uses. `subsetter` is pinned to 0.1.1. |
| `tauri`, `tauri-build`, `tauri-plugin-dialog`, `tauri-plugin-single-instance` (Windows and Linux only) | `app/` | The window, the system web view, the checked channel between the page and Rust, the system's open and save dialogs, and handing a second copy's file to the window that is open. |
| `wasm-bindgen` | `web/` | The bridge between Rust built as WebAssembly and the page's JavaScript. |

`ttf-parser` is marked unmaintained (RUSTSEC-2026-0192, with no fixed
version). It reads only the four font files carried in `rung-pdf` and the
cut-down copies made of them, never a file a person opens. The root
`deny.toml` names the advisory with that reason.

The app's page is hand-written HTML, CSS and JavaScript modules, loaded as
they are: no npm, no bundler, no front-end framework.

## The command line

Every third-party package the command line links, with its licence:

| Package | Version | Licence | Pulled in by |
|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | miniz_oxide |
| autocfg | 1.5.1 | Apache-2.0 OR MIT | matrixmultiply (build time) |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | pdf-writer |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 | digest |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | sha2, crc32fast |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | digest |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | sha2 |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | flate2 |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | digest |
| digest | 0.11.3 | MIT OR Apache-2.0 | sha2 |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | rung-safe, rung-pdf, rung-sheet |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 | crypto-common, block-buffer |
| itoa | 1.0.19 | MIT OR Apache-2.0 | serde_json, pdf-writer |
| libc | 0.2.191 | MIT OR Apache-2.0 | cpufeatures (not on x86-64) |
| matrixmultiply | 0.3.11 | MIT/Apache-2.0 | rung-roles |
| memchr | 2.8.3 | Unlicense OR MIT | roxmltree, serde_json, pdf-writer |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | flate2 |
| pdf-writer | 0.15.0 | MIT OR Apache-2.0 | rung-pdf |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | serde_derive (build time) |
| quote | 1.0.47 | MIT OR Apache-2.0 | serde_derive (build time) |
| rawpointer | 0.2.1 | MIT/Apache-2.0 | matrixmultiply |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | rung-safe |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 | pdf-writer |
| serde | 1.0.230 | MIT OR Apache-2.0 | rung-model and others |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | serde |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | serde (build time) |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | rung-formats, rung-cli and others |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | rung-model, rung-safe, rung-tia |
| simd-adler32 | 0.3.10 | MIT | miniz_oxide |
| subsetter | 0.1.1 | MIT OR Apache-2.0 | rung-pdf |
| syn | 3.0.10 | MIT OR Apache-2.0 | serde_derive (build time) |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | unicode-normalization |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | rung-pdf |
| typenum | 1.20.1 | MIT OR Apache-2.0 | hybrid-array |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | proc-macro2 (build time) |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | rung-model |
| zmij | 1.0.23 | MIT | serde_json |


## The desktop app

The desktop app is a cargo workspace of its own (`app/Cargo.toml`, with its
own `Cargo.lock`), so nothing below is compiled into the `rung` command line
or the library crates. Most of what its lock file lists is the web view
bindings, for all three systems, and Tauri's build-time tooling.

- **`tauri-plugin-fs`** is compiled in because `tauri-plugin-dialog` depends
  on it. Rung never registers it, so it has no commands in the app, and the
  capability grants no file system permission.
- **Network code** (`http`, `url`, `percent-encoding` and similar) is in the
  tree because Tauri serves the page to the web view through a custom
  scheme. Rung enables no Tauri feature that opens a connection (no
  updater, no HTTP plugin, no remote capability), and the page's policy
  allows no remote source. `app/Cargo.lock` also lists `reqwest` and `hyper`:
  Tauri depends on them on Android and iOS only, so no desktop build
  compiles them.

All packages but the ones below are under MIT, Apache-2.0 or Unicode-3.0,
alone or as a choice. These fall outside the root list, so `app/deny.toml`
names their licences on purpose:

| Package | Licence | Pulled in by | Note |
|---|---|---|---|
| `cssparser` 0.38.0, `cssparser-macros` 0.7.1 | MPL-2.0 | `tauri-utils` (through `dom_query`) | File-level copyleft. Used unmodified; source named in `licenses/desktop-macos.txt`. |
| `selectors` 0.41.0 | MPL-2.0 | `tauri-utils` (through `dom_query`) | As above. |
| `dtoa-short` 0.3.5 | MPL-2.0 | `cssparser` | As above. |
| `option-ext` 0.2.0 | MPL-2.0 | `dirs` | As above. |
| `brotli` 9.1.3 | BSD-3-Clause AND MIT | `tauri-codegen`, `tauri-utils` | |
| `alloc-no-stdlib` 3.0.0, `alloc-stdlib` 0.3.0 | BSD-3-Clause | `brotli`, `brotli-decompressor` | |
| `foldhash` 0.2.0 | Zlib | `dom_query` | |
| `zlib-rs` 0.6.9 | Zlib | in the lock file only | An optional part of `flate2` that nothing turns on: `cargo tree --target all -i zlib-rs` prints nothing. |
| `libloading` 0.9.1 | ISC | in the lock file only | `cargo tree --target all -i libloading` prints nothing: no build compiles it. |
| `target-lexicon` 0.13.5 | Apache-2.0 WITH LLVM-exception | `system-deps`, a build script helper of the Linux web view bindings | Build time, Linux only. |


`brotli-decompressor` 6.4.1 offers BSD-3-Clause or MIT. Three more offer
MIT or Apache-2.0 beside a licence that is on neither list (`r-efi`:
LGPL-2.1-or-later; `dunce`: CC0-1.0, MIT-0; `ryu`: BSL-1.0); the listed
one is taken.

## The web build

The web build is a cargo workspace of its own (`web/Cargo.toml`, with its
own `Cargo.lock`). `wasm-bindgen` brings `wasm-bindgen-macro`,
`wasm-bindgen-macro-support`, `wasm-bindgen-shared`, `bumpalo` and
`rustversion`; all MIT OR Apache-2.0. It is held to the root `deny.toml`.
