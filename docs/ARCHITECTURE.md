# Architecture

How the code is laid out and how the pieces fit. Where this file and the
code disagree, the code and its doc comments win; please fix this file.

## 1. Shape

```
rung-model     neutral model, canonical text, fingerprints, diagnostics, reader trait
rung-safe      safe XML, bounded decompression, slugs, escaping, bounded file access
   |
   +-- rung-rockwell  rung-acd  rung-plcopen  rung-twincat  rung-siemens  rung-tia     (one reader each)
   |   rung-codesys (uses rung-twincat for declarations and the JSON ladder form)
   |        \            |           |             |            /
   +------------------ rung-formats ------------------------------           registry, detect, open
   |
   +-- rung-diff       two projects -> change list
   +-- rung-xref       project -> cross-reference index
   +-- rung-label      project -> tag cards, model input, token ids (no model runs here)
   +-- rung-roles      cards + a weights file -> the tags that protect or stop equipment, each with a kind (the model runs here, on the processor)
   +-- rung-render     rungs and changes -> SVG, terminal text, HTML   (uses rung-diff types)
   |
   +-- rung-pdf        blocks of text, tables and rung drawings -> a PDF file   (knows nothing of a program; reads rung-render's SVG)
   +-- rung-sheet      a table -> an Excel workbook or a CSV file              (knows nothing of a program)
   |
   rung-session        what a window has open and what its page asks about it, and the files saved from it; no window, no file system
   rung-cli            the `rung` binary: formats + diff + render + xref + roles, and rung-session for the files it saves
      |
      +-- app/         the desktop app: a Tauri window around rung-session   (a workspace of its own)
      +-- web/         the same page in a browser: rung-session as WebAssembly   (a workspace of its own)
```

Rules that keep this shape:

- A format crate depends on `rung-model` and `rung-safe` only, with three
  exceptions: `rung-acd` uses the rung text parser of `rung-rockwell`,
  `rung-tia` hands what a project file stores to `rung-siemens` in the
  export form, and `rung-codesys` uses the declaration and ladder parsers
  of `rung-twincat`.
- `rung-diff`, `rung-xref` and `rung-render` work on the model and never look
  at a vendor file.
- Library crates do not print, do not read the environment, and hold no
  global state. Only `rung-cli` talks to the terminal.
- Nothing opens the network. Nothing writes to disk while reading.

The reader trait, `Source`, `ReadOptions` and `ReadError` are defined in
`rung_model::reader` and re-exported by `rung-formats`, which depends on
every format crate. Format crates import from `rung_model::reader`;
everyone else imports from `rung_formats`.

## 2. The model

Everything is in `rung-model` and re-exported from its root. All types derive
`Debug`, `Clone`, `PartialEq`, `Eq`, `Serialize`, `Deserialize`; structs also
derive `Default`, so `..Default::default()` works everywhere and JSON with
missing fields still loads.

```
Project
  model_version: u32
  source: SourceInfo            format, convention, reader, file_name, software, software_version,
                                schema_version, export (Full | Partial), omitted, properties
  controller: Controller
    name, description, processor, revision, safety_signature, config
    data_types: Vec<DataType>   name, description, kind, base_type, members: Vec<Tag>, declaration, safety, config
    add_ons: Vec<AddOn>         name, description, revision, vendor, safety, protected, signature,
                                parameters: Vec<Tag>, local_tags: Vec<Tag>, routines: Vec<Routine>, config
    tags: Vec<Tag>              name, data_type, dimensions, description, usage, kind, alias_for, address,
                                constant, initial_value, safety, external_access, comments, members, config
    programs: Vec<Program>      name, description, kind, safety, disabled, main_routine, fault_routine,
                                folder, children, declaration, tags, routines, signature, config
      routines: Vec<Routine>    name, kind, language, source_language, safety, description, declaration,
                                signature, pending_edits, folder, body, config
        body: RoutineBody       Empty | Rungs(Vec<Rung>) | Text(Vec<String>) | Opaque(OpaqueBlock)
          Rung                  number, label, title, comment, edit_state, source_id, content
            content: RungContent   Ladder(Node) | Text { language, lines } | Opaque(OpaqueBlock)
    tasks: Vec<Task>            name, description, kind, rate, priority, watchdog, safety, inhibited,
                                programs (names, execution order), config
    modules: Vec<Module>        name, catalog_number, revision, parent, inhibited, description, config
  diagnostics: Vec<Diagnostic>  severity, code, location, message
```

Ladder:

```
Node         Series(Vec<Node>) | Parallel(Vec<Node>) | Instruction(Instruction)
Instruction  mnemonic, canonical, role, symbol, instance, operands: Vec<Operand>, attrs
Operand      pin, direction, negated, value, kind, access
OperandValue Empty | Text(String) | Power(Box<Node>)
Role         Condition | Action | Block
Symbol       Contact { negated, edge } | Coil { negated, latch, edge } | Box | Inline | Jump | Label | Return
```

### How each vendor's objects map

| Model | Rockwell | PLCopen / CODESYS | TwinCAT | Siemens |
|---|---|---|---|---|
| `Controller` | `<Controller>` | `project` | PLC project | PLC (the VCI workspace's PLC folder) |
| `Program` | `<Program>` | `pou` (kind says program, function block, function) | `POU`, also `GVL` and `Itf` | block: OB, FB, FC, DB |
| `Routine` | `<Routine>` | the POU `body`; each `action`, `transition` | `Implementation`; each `Action`, `Method`, property `Get`/`Set` | the block's networks, as one routine named after the block |
| `Rung` | `<Rung>` | a network (rung) of the LD body | a network | a `CompileUnit` (network) |
| `Tag` | `<Tag>`, AOI `<Parameter>`, UDT `<Member>` | `variable` | variables parsed from the declaration, when parsed | interface `Member`, tag table entry |
| `DataType` | `<DataType>` | `dataType` | `DUT` | `SW.Types.PlcStruct` |
| `AddOn` | `<AddOnInstructionDefinition>` | not used | not used | not used |
| `Task` | `<Task>` + `ScheduledPrograms` | `task` + `pouInstance` | `Task` + `PouCall` | not used (OBs are programs with `kind: OrganizationBlock`) |

A block whose networks are in several languages (TIA) is one routine with
`RoutineBody::Rungs`; an SCL or STL network is a `Rung` with
`RungContent::Text`.

`crates/rung-model/tests/architecture_example.rs` builds a rung tree the way
a reader does: an instruction table, a series/parallel tree, aliases, a box
with named pins, and an opaque block with its diagnostic.

### Blocks in IEC ladder (PLCopen, TwinCAT)

This convention is fingerprinted, so readers and the drawing follow it. The
mnemonic is the block's type name, `instance` its instance name, and every
pin the file lists is an operand in file order: inputs, in-outs, outputs. A
pin wired to a variable holds that text; a pin left open, and the pin the
rung's power passes through, hold nothing. The power pins are named in the
attributes `power_in` and `power_out` (the TwinCAT reader leaves them out:
there the power pin is the first input, left empty). A second input fed by
contacts holds its own sub-rung (`OperandValue::Power`). Edge and storage
modifiers on a pin are the attributes `edge.<pin>` and `storage.<pin>`. A
jump is the mnemonic `jump` with the label as its operand; a return is
`return`.

### Rules for readers filling the model

1. **Tree shape.** `Series(vec![])` is a plain wire. Branch legs stay in
   file order, top to bottom. Do not reorder, merge or simplify: the diff
   and the drawing depend on the tree being what the editor shows. Never
   build a tree deeper than `MAX_NODE_DEPTH` (64), or tag members nested
   deeper than `MAX_TAG_DEPTH` (64): trees are walked recursively and a
   hostile file must not overflow the stack. Keep a deeper rung as an
   opaque block with a diagnostic. `rung-formats` runs
   `Project::check_depth()` on every project a reader hands back.
2. **What identifies an instruction.** Fingerprints are built from the
   canonical mnemonic, `instance`, `attrs` and the operands' `pin`,
   `direction`, `negated` and `value`. `role`, `symbol`, and the operands'
   `kind` and `access` are drawing and cross-reference hints and are not
   fingerprinted. So a modifier the file states beside the instruction
   rather than in its name (`negated`, `edge`, `storage`) must be in
   `attrs` or on the operand; `Instruction::contact` and
   `Instruction::coil` do this.
3. **Display keeps what the file says.** `mnemonic` is the file's spelling;
   `InstructionSet::alias` maps other spellings of the same instruction to
   one `canonical` (the Logix v36 names are aliases of the earlier ones).
   Once fingerprints exist, which spelling is canonical can never be
   swapped.
4. **Operands are verbatim**, including `?` and empty operands. Do not
   resolve aliases, fold case, or strip spaces inside an expression.
5. **No runtime values.** `Tag::initial_value` is only for values that are
   part of the program: declared initial values, parameter defaults, the
   value of a tag marked constant. Count what is skipped in
   `source.omitted`; the diff prints the totals as its "left out" line.
6. **Nothing volatile in `config`.** Every `config` map is fingerprinted:
   no timestamps, user names, GUIDs, id counters or tool versions. Things
   worth showing but not comparing go in `source.properties`.
7. **Opaque blocks.** `OpaqueBlock::text` must be the same for two exports
   of unchanged logic as far as possible: drop coordinates, generated ids
   and timestamps, sort what has no order. Protected content is never
   decrypted: use `OpaqueReason::Protected`.
8. **Order and numbers.** Keep programs, routines, rungs and tags in the
   order the vendor editor shows them. `Rung::number` is what the editor
   shows (from 0 in Logix, from 1 in TIA and CODESYS) and is never
   fingerprinted.
9. **Source information.** Set `source.format`, `source.convention`,
   `software`, `software_version` and `export` (`Partial` for a single
   routine, rung, POU file or block), and `safety` from the file's own
   marking.

### What is fingerprinted

| Fingerprinted | Not fingerprinted |
|---|---|
| Rung logic, label, `edit_state` | Rung number, title, comment, `source_id` |
| Routine language, `safety`, `pending_edits`, declaration, config, body | Routine name (it is in the project text, not in the routine fingerprint), description, folder, signature, `source_language` |
| Tag name, type, dimensions, usage, kind, alias target, address, `constant`, `initial_value`, `safety`, external access, config, members | Tag description, comments |
| Data type kind, base type, members, declaration, config | Descriptions |
| Add-On Instruction revision, vendor, `safety`, `protected`, parameters, local tags, routines, config | Description, signature |
| Program kind, `safety`, `disabled`, main and fault routine, children, declaration, tags, routines, config | Description, folder, signature |
| Task kind, rate, priority, watchdog, `safety`, `inhibited`, scheduled programs in order, config | Description |
| Controller name, processor, revision, config; modules | Description, safety signature, everything in `SourceInfo`, diagnostics |

## 3. The reader trait

```rust
// rung_model::reader, re-exported by rung_formats

pub enum Source<'a> {
    File { name: &'a str, bytes: &'a [u8] },   // the whole file, already in memory
    Folder { path: &'a Path },                 // a project folder to walk
    Files { name: &'a str, files: &'a [(String, Vec<u8>)] },
                                               // a folder held in memory: an archive's files
}
impl Source<'_> {
    fn name(&self) -> &str;                    // file or folder name, no directory
    fn extension(&self) -> String;             // lower case, no dot; "" for a folder
    fn bytes(&self) -> Option<&[u8]>;
    fn head(&self, max: usize) -> &[u8];       // first bytes, for sniffing
    fn folder(&self) -> Option<&Path>;
}

pub enum Sniff { No, Maybe, Yes }

pub struct ReadOptions {
    pub max_file_bytes: u64,        // 512 MB
    pub max_files: usize,           // 20,000 per folder
    pub max_folder_depth: usize,    // 32
    pub max_expanded_bytes: u64,    // 1 GB of decompressed data in total
}

pub enum ReadError {
    Unrecognised { name }, NotImplemented { format }, Io { path, message },
    TooLarge { message }, Refused { format, message },
    Malformed { format, message }, Unsupported { format, message },
}

pub trait Reader: Send + Sync {
    fn id(&self) -> &'static str;                       // "rockwell-l5x"
    fn name(&self) -> &'static str;                     // "Rockwell L5X"
    fn extensions(&self) -> &'static [&'static str];    // lower case, no dot; for help only
    fn implemented(&self) -> bool { true }              // stubs return false
    fn sniff(&self, source: &Source<'_>) -> Sniff;
    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError>;
}
```

Each format crate exposes `pub fn readers() -> Vec<Box<dyn Reader>>`. The
registry (`rung_formats::readers()`) calls them in this order: Rockwell L5X,
ACD, PLCopen, TIA Portal projects, CODESYS projects, TwinCAT, Siemens, Rung
JSON (a TIA project folder may hold TwinCAT or exported Siemens files below
it, so it is asked before them; the CODESYS reader answers only to its own
signature or to a zip with one of its extensions, so it takes nothing from
the readers after it). `rung_formats::detect` asks every
reader to sniff and takes the firmest answer; on a tie the earlier reader
wins. `rung_formats::open(path, &options)` reads a file (with the size cap) or
hands over a folder; `rung_formats::read_bytes(name, bytes, &options)` does
the same for bytes already in memory and touches no file.

`sniff` looks at the name and at `source.head(4096)`, nothing more. Several
formats share `.xml`, so it decides on content (the root element) and
answers `Yes` only when the content says so, `Maybe` when only the extension
fits. For a folder it looks at which files exist.

`read`:

- Takes XML through `rung_safe::xml::decode` and `rung_safe::xml::parse`,
  decompresses only through `rung_safe::inflate`, and reads folder contents
  only through `rung_safe::fs`, with limits from `options`.
- Returns `Err` only when no project at all can be produced. One unreadable
  routine is a diagnostic, not an error.
- **Never panics.** No `unwrap`, `expect`, indexing or slicing on anything
  derived from the file; no unbounded recursion; arithmetic on sizes and
  offsets from the file is checked. Lengths and counts read from a file are
  limits to verify, never sizes to allocate.

## 4. Diagnostics

```rust
pub struct Diagnostic { pub severity: Severity, pub code: String, pub location: Location, pub message: String }
pub enum Severity { Info, Warning, Error }
pub struct Location { file, program, routine, rung, line, detail }   // all optional

project.diagnose(Diagnostic::warning(
    "opaque-fbd",
    Location::routine("MainProgram", "Loop_Control"),
    "Function block diagrams are not drawn yet. The routine is kept and compared as text.",
));
```

- **Error**: something in the file is missing from the model.
- **Warning**: something is there but best-effort or opaque.
- **Info**: worth knowing, nothing missing.

`code` is a short kebab-case identifier that stays stable so output can be
counted and filtered (`opaque-fbd`, `protected-routine`, `online-edits`).
`message` is one plain sentence for a person who does not know the file
format. "Best-effort" is stated, never hidden: `rung open` prints every
diagnostic and `rung diff` says how many each side has.

## 5. Canonical text, version 1

`rung_model::canonical` turns a model value into the text that fingerprints
are computed over, the form a signature would be made over. It is deterministic: UTF-8,
LF line ends, Unicode NFC, no byte order mark, no trailing spaces, no
timestamps, no runtime values, no generated ids.

**The format is frozen at version 1.** Any change to the bytes produced for
any model value is a new version: raise `CANONICAL_VERSION`, describe the
change in the module's doc comment, and only then update the pinned values
in `crates/rung-model/tests/canonical_golden.rs`.

### Fingerprints

| Fingerprint | SHA-256 over |
|---|---|
| `Rung::fingerprint()` | `rung-canonical/1 rung\n` + the rung line + `\n` |
| `Routine::fingerprint()` | `rung-canonical/1 routine\n` + the routine text |
| `Project::fingerprint()` | the project text, whose first line is `rung-canonical/1 project` |

They are written as 64 lower-case hexadecimal characters and can be checked
with any SHA-256 tool:

```
$ printf 'rung-canonical/1 rung\nXIC(Motor1_Run_Cmd) TON(Motor1_StartDelay,?,?)\n' | shasum -a 256
3e157914155a9f55a997758a292e33034c5ee556e9093b4a63d40ccf1daaad9b  -
```

The grammar (atoms, a rung line, a routine, a project) and the known limits
of version 1 are in the doc comment of `crates/rung-model/src/canonical.rs`.
A complete example with its SHA-256 is the `EXPECTED_TEXT` constant in
`crates/rung-model/tests/canonical_golden.rs`.

## 6. The other crates

Each crate's own doc comments describe its types and functions.

- **`rung-diff`**: `diff(old, new, options) -> ProjectDiff`, a list of
  `Change`s in reading order: a kind, a subject, a category, a location,
  one plain sentence, the exact terms, and the aligned rungs or lines with
  marks. Rungs are aligned on `Rung::canonical_line()`, so an inserted rung
  does not mark later rungs as changed. A mark is placed on a node by its
  path of child indexes from the rung's root. Sentences and terms carry
  names from the file as they are; printers sanitise.
- **`rung-render`**: rungs, routines and changes as terminal text, SVG and
  HTML pages, all drawn from one grid (`layout`). Every function returns a
  `String` that is safe to print or embed as it is: file text goes through
  `rung_safe::escape`, and the HTML carries
  `rung_safe::escape::CSP_NO_SCRIPT` and no script.
- **`rung-xref`**: `build(project) -> Index`. `Index::ask` is what the
  command line and the app's panel call: every tag a typed name can mean,
  each with its references, what writes it and what it is a condition for.
  Opaque content is not indexed; `Index::unread()` counts it.
- **`rung-label`, `rung-roles`**: a project's tags as cards and token ids,
  and the model that reads them from one weights file, on the processor.
  Each crate's README has the details.
- **`rung-session`**: what a window has open and what its page asks about
  it. The four things that leave Rung as files (a change report and a
  routine or program as PDF, the Protection view and the tag list as Excel
  workbook or CSV) are made here by one function,
  `save(shared, what, clock) -> Saved { file_name, bytes }`, which the
  desktop app, the web build and the command line all call. The host hands
  in the clock and puts the bytes somewhere.
- **`rung-pdf`** lays blocks out on pages and writes the file. It does not
  draw rungs: it reads the SVG `rung-render` writes (`drawing.rs`), so a
  rung on paper is the rung on screen. **`rung-sheet`** writes a workbook
  as the zip of XML parts it is, and CSV as RFC 4180; a cell a spreadsheet
  would take for a formula is written with an apostrophe before it.
- **`rung-cli`**: argument parsing (`args.rs`), terminal handling
  (`term.rs`) and the commands (`commands.rs`). Exit codes: 0 done; 1
  `diff` found differences or `xref` found nothing; 2 could not run.
  `--json` writes one JSON object on one line with `"version": 1`; an error
  under `--json` writes `{"version":1,"error":{"kind","message","next"}}`
  and still exits 2. All output goes through `term::Printer`, which strips
  control characters.

## 7. rung-safe

| Function | Use it for |
|---|---|
| `xml::decode(bytes, &limits) -> String` | File bytes to text: UTF-8 with or without a byte order mark, UTF-16 with one |
| `xml::parse(&text, &limits) -> roxmltree::Document` | Every XML parse. Refuses DOCTYPE and entity declarations; caps size, depth, element count |
| `xml::check(&text, &limits) -> XmlStats` | The scan alone |
| `inflate::gunzip / inflate_zlib / inflate_raw (bytes, max_expanded)` | Decompression with a cap, in memory |
| `inflate::Budget::new(max_members, max_total_bytes)` | Archives: `check_member_count`, `admit`, `gunzip` against a running total |
| `fs::read_file(path, max_bytes)` | Reading one file with a cap |
| `fs::walk(root, &limits) -> Vec<WalkEntry>` | Listing a folder: sorted, bounded, symbolic links not followed |
| `fs::Folder::{Disk, Memory}` with `walk`, `read`, `read_relative` | A folder reader that must also read the files of an archive: the same calls for both |
| `bytes::u16_at`, `u32_at`, `u64_at`, `span` | Little-endian numbers and ranges at an offset taken from a binary file: `None` when they do not fit |
| `zip::Archive::open(bytes, &limits)`, `read`, `read_all`, `read_nested` | Zip archives: names and bounded byte buffers in memory, never files on disk. Caps and refusals below |
| `slug::slug(name)`, `slug::SlugSet` | A name from a file as a file name |
| `slug::contained_path(root, &parts)`, `slug::ensure_inside` | Any path built from names in a file |
| `escape::terminal`, `escape::terminal_line` | Anything printed to a terminal |
| `escape::html`, `escape::svg` | Any text placed in HTML or SVG |
| `escape::json_line` | Serialised JSON about to be printed |
| `escape::CSP_NO_SCRIPT` | The Content-Security-Policy for a page with no script |

### Zip archives

`rung_safe::zip` reads the container with its own code and takes only the
deflate stream and the CRC-32 from `flate2`. `Archive::open` checks the
whole directory before anything is expanded; `read` expands one entry and
stops at the size the directory declared, which by then has passed the caps.

| Cap (`ZipLimits`) | Default | Through `ReadOptions` |
|---|---|---|
| Entries, folders included | 20,000 | `max_files` (a CODESYS project file: 400,000, fixed, because a project has two members per object) |
| Expanded size of one entry | 512 MB | `max_file_bytes` |
| Expanded size of everything read, inner archive included, and of what a TIA Portal, TwinCAT or ACD reader puts together from it | 1 GB | `max_expanded_bytes` |
| Expanded size over compressed size, for entries above 1 MB | 200 | |
| Name length; folder depth in a name | 1,024 bytes; 32 | |
| Archive inside archive | 1 level (`MAX_NESTING`), only when the caller asks | |

Refused whole, each with its own `ZipError` and a test in
`crates/rung-safe/tests/zip.rs`: an encrypted entry; an archive split over
disks; a link, device, pipe or socket; a compression method other than
stored or deflate; a name that is not a plain relative path; two entries of
one name; an entry whose own header disagrees with the directory; data that
is longer or shorter than declared or fails its CRC-32; entries that share
bytes; sizes beyond the caps.

A reader of a folder format takes `fs::Folder` and so reads a folder on disk
and the files of an archive through one code path. `rung-formats`
`archive.rs` decides what an archive holds; `native.rs` names vendor project
files that are not read where they are, or that were given without their
data.

## 8. Security list and where each item is tested

| # | Rule | Test |
|---|---|---|
| 1 | XML: DOCTYPE and entity declarations refused; size, depth, element count capped | `rung-safe` `xml::tests` (`doctype_is_refused`, `billion_laughs_is_refused_before_parsing`, `depth_is_capped`, `element_count_is_capped`, `size_is_capped`); `rung-cli` `hostile.rs` (`doctype_and_entity_declarations_are_refused`, `an_oversized_file_is_refused_before_it_is_read`, `deep_nesting_is_refused_or_kept_as_text`) |
| 2 | Compressed data never goes to disk; expanded size and member count capped; zip archives held to the caps and refusals of section 7 | `rung-safe` `inflate::tests` (`a_bomb_stops_at_the_cap`, `budget_caps_members_and_total`), `tests/zip.rs` (one test per cap and refusal), `tests/zip_damage.rs` (cut, flipped and scrambled archives answered without a panic and within a measured memory bound); `rung-twincat` `tests/archives.rs`; `rung-formats` `tests/archives.rs` (`every_cap_holds_on_this_path_and_inside_inner_archives`), `tests/no_panic.rs` (`cut_and_flipped_archives_are_answered_without_a_panic`); `rung-cli` `tests/archives.rs`; `rung-acd` `tests/hostile.rs`; `rung-cli` `hostile.rs` (`a_compressed_bomb_stops_at_the_cap`, `a_truncated_acd_is_refused`, and the full-size `a_bomb_past_the_default_cap_is_refused_by_the_binary`, which needs a gigabyte of memory and runs only with `-- --ignored`) |
| 3 | Names from files become paths only through the slug function and a containment check | `rung-safe` `slug::tests` (`hostile_names_become_harmless`, `windows_reserved_names`, `case_fold_collisions_get_a_suffix`, `contained_paths_stay_inside`, `a_symlink_cannot_lead_out`); `rung-cli` `hostile.rs` (`path_like_names_stay_names`). Today no command builds a path from a name in a file: the only files written are the ones named with `--html`, `--report`, `--pdf`, `--xlsx` and `--csv`. The desktop app proposes a name made from the file's name through the slug function, in the system's save dialog; `rung-session` `tests/save.rs`. |
| 4 | Control characters stripped from terminal output; all text escaped in SVG and HTML; HTML export has a strict CSP and no script from file content | `rung-safe` `escape::tests`; `rung-render` `tests/hostile.rs`; `rung-cli` `cli.rs` (`escape_sequences_from_a_file_are_printed_inert`), `hostile.rs` (`escape_sequences_in_names_and_comments_are_inert_everywhere`), `end_to_end.rs` (`rockwell_story_the_html_page`) |
| 5 | App: no remote content, strict CSP, only the commands it needs, files only through the system dialog, drag and drop or the command line | `app/tests/shell.rs`: the command list, the handler and the capability agree; the CSP allows only the app's own files; the page holds no remote address and writes markup in one place; calls outside the list, and any call from another window, are refused through Tauri's permission check (`nothing_but_rungs_own_commands_can_be_called`, `a_window_that_is_not_the_main_one_can_call_nothing`). `app/README.md` says how each rule is kept |
| 6 | Few dependencies | `docs/dependencies.md` |
| 7 | No network, no telemetry, no auto-update | `crates/rung-cli/tests/offline.rs`: no source file of ours names `std`'s network module, a socket type or a network library; the command line's lock file holds no network crate; the app has no plugin that connects anywhere. `rung doctor` states the rule |
| 8 | Readers never panic on hostile input | `rung-formats` `tests/no_panic.rs` over `tests/fixtures/malformed/`, plus cut and bit-flipped copies of every fixture; each reader's own `tests/hostile.rs` |

If a reader panics on a file, add the file to `tests/fixtures/malformed/` with a README
row, then fix the reader.

## 9. Testing conventions

- While working: `cargo test -p <your-crate>`. Before sending a change:
  `tools/check.sh`.
- Tests are fast and offline. No test needs a vendor tool, the network, or a
  file outside the repository. Anything heavy is `#[ignore]` with the
  reason.
- Unit tests sit in the module they test. Tests of a crate's public
  behaviour on fixture files go in `crates/<crate>/tests/`.
- Fixtures: see `tests/fixtures/README.md`. Hand-written files go in
  `handwritten/`, damaged ones in `malformed/`, real files under MIT or
  Apache-2.0 in `third_party/` with origin and licence recorded, everything
  else in `local/` (git-ignored, never committed). A test that uses `local/`
  must skip quietly when the file is not there.
- Each reader has at least: one test per hand-written sample asserting the
  canonical text of its rungs; a test that a second copy of the sample with
  different runtime values, timestamps and ids gives the same project
  fingerprint; a test that each modifier changes the rung fingerprint; and a
  pass over the malformed files (`rung-formats` `tests/no_panic.rs`).
- Temporary files go under `std::env::temp_dir()` in a folder named for the
  test and the process id, removed at the end.
