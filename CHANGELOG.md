# Changelog

Every release is listed here, newest first, with what was added, changed,
fixed and removed. Versions follow [Semantic Versioning](https://semver.org).

## 0.1.0 (2026-12-15)

The first release.

### Added

- **Readers** for Rockwell L5X and ACD, Siemens TIA Portal projects (V14 to
  V21) and exports, TwinCAT 3 projects and archives, CODESYS project files
  saved without the integrity check, and PLCopen XML. A zip archive is
  opened by what it holds. What each reader reads and what it keeps as
  text is in `docs/formats.md`.
- **The command line**, `rung`, for macOS (Apple silicon), Windows (x86-64)
  and Linux (x86-64): `open`, `show`, `diff`, `xref`, `tags`, `roles`,
  `print`, `export` and `doctor`. Every command takes `--json`.
- **The desktop app** for macOS on Apple silicon (Developer ID signed and
  notarized) and Windows on x86-64 (NSIS and MSI installers, Authenticode
  signed via Azure Artifact Signing): the project tree, drawn rungs, hover
  cards, cross-reference, search, comparison, and themes. It is offered by
  the system for controller program files without taking a file type from the
  vendor's software.
- **The browser build**: the desktop app's page with the same Rust code as
  WebAssembly, in one folder of static files. Files are read in the
  browser's memory and sent nowhere. It can be installed as an app and
  opens with no connection once visited.
- **Comparison.** It starts by saying what two files are to each other (two
  versions of one program, related programs, two different programs, files
  for two kinds of controller) and which is the older, from the files' own
  stamps. Each change is a sentence, the exact terms, and the rungs drawn
  side by side or in place. An inserted rung does not mark the rungs after
  it, a rename is reported once, and tag values and timestamps are left out
  and counted. Files in two different formats can be compared.
  `docs/compare.md` says what the answers mean.
- **Cross-reference.** Every use of a tag with whether it reads or writes,
  what writes it with the conditions in front, and what it is a condition
  for, in every format.
- **Tag roles.** A small model that runs on the processor of this computer
  points out the tags that protect or stop equipment, each as a Trip, an
  Interlock or a Bypass, marked `AI`. Its weights ship inside the desktop
  app and the browser build, not in the source repository.
- **What a file says about itself**: the controller and its firmware, the
  software that wrote it and the dates inside it, shown apart from the
  file's last change on disk.
- **Saved output**, all written by Rung itself: a comparison as a change
  report (PDF) or as one HTML page with no script; a routine or the whole
  program as a PDF, with or without its cross-reference; the whole program
  as one HTML page; the tag list and the Protection view as an Excel
  workbook or CSV.
- **Hardening** for files nobody has vetted: no network, nothing written
  while reading, XML with a DOCTYPE refused, sizes, depth and decompression
  capped, archives never unpacked to disk, output sanitised, protected
  content never decoded. `docs/ARCHITECTURE.md` lists each rule with its
  test.

### Not in this release

- A desktop app release for Linux or Intel Macs, and a bundled offline
  WebView2 Windows installer (build from source with
  `app/tauri.offline.conf.json` if needed).
- CODESYS projects saved with the integrity check, or encrypted.
- Drawing CFC and SFC, Siemens GRAPH, and function block diagrams other
  than those of CODESYS project files. They are kept as text or named, so
  a change still shows up.
- The logic of TIA Portal V13 projects, and V11 and V12 projects at all.
- Tag values, a connection to a controller, or writing any vendor file.

### Known limits

- Cross-reference: structured text is not analysed for the `IF` that
  guards a statement; a statement list logic string with brackets, an
  edge, a compare or a label gets no conditions; instruction list in
  PLCopen, CODESYS and TwinCAT files is searched for names only.
- `rung open <folder>` does not list a zip archive that sits in the
  folder; name the archive itself.
- The Linux command line is built on Ubuntu 24.04 and needs glibc 2.39 or
  later.
