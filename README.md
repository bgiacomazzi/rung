# Rung

Rung opens industrial controller programs without the vendor's software, on
your own computer. It draws the ladder, lists routines and tags, shows where
a tag is used, and says and draws what changed between two files. It only
reads, and it works offline with no account.

It reads Rockwell Logix (`.ACD`, `.L5X`), Siemens TIA Portal projects and
exports, Beckhoff TwinCAT 3 projects, CODESYS project files and PLCopen XML.

It comes in three forms that share one set of readers:

| Form | What it is | Where |
|---|---|---|
| Command line | `rung`, one program for macOS, Windows and Linux | `crates/rung-cli` |
| Desktop app | A window with the project tree, drawn rungs, cross-reference and comparison | `app/` |
| Browser build | The desktop app's page with the readers as WebAssembly, a folder of static files | `web/` |

Apache-2.0. Maintained by TRACTIAN.

## A first look

Two versions of a small Logix program are in `examples/`.

```
$ rung open examples/motor_before.L5X
Motor_Demo
  Rockwell L5X · Logix Designer 33.00 · 1756-L83E rev 33.11
  Created (in the file)        2026-11-30 14:00
  Last modified (in the file)  2026-11-30 15:19
  Exported (in the file)       2026-11-30 15:20
  Last modified (on disk)      2026-12-07 14:56 UTC
  1 program · 4 routines · 9 rungs · 5 lines of text · 17 tags · 1 Add-On Instruction · 1 task · 1 module
  Logic fingerprint 3ca9ba50aaae2c186c80be2a0f47a08f0528a45c886e0b1db5bd154dfd726198

Tasks
  MainTask  continuous, priority 10  runs MainProgram

Programs
  MainProgram
    MainRoutine    Ladder           2 rungs
    Motor_Control  Ladder           5 rungs
    Motor_Stats    Structured text  5 lines

Add-On Instructions
  FaultLatch
    Logic  Ladder  2 rungs

Next: rung show examples/motor_before.L5X MainRoutine
```

At a terminal with the desktop app installed, `rung open` opens the file in
the app instead; `--no-app` prints the summary.

```
$ rung show examples/motor_before.L5X Motor_Control
MainProgram / Motor_Control  (Ladder)
Motor 1 start/stop with guard interlock
Rung 0
  ┆ Start/stop seal-in. The guard must be closed, or the bypass key turned, and no fault latched.
  │   Start_PB         Stop_PB_OK   Guard_Closed       Motor1_Faulted  Motor1_Run_Cmd  │
  ├─┬───┤ ├──────────┬────┤ ├─────┬─────┤ ├──────────┬──────┤/├─────────────( )────────┤
  │ │ Motor1_Run_Cmd │            │ Guard_Bypass_Key │                                 │
  │ └──────┤ ├───────┘            └───────┤ ├────────┘                                 │

Rung 1
  ┆ Pre-start delay, then run the contactor.
  │  Motor1_Run_Cmd  ┌──────────────────────────┐  │
  ├───────┤ ├────────┤ TON                      ├──┤
  │                  │ Timer  Motor1_StartDelay │  │
  │                  │ Preset              3000 │  │
  │                  │ Accum                  ? │  │
  │                  └──────────────────────────┘  │
...
```

```
$ rung diff examples/motor_before.L5X examples/motor_after.L5X
Two versions of one program: both are named Motor_Demo; created at the same moment; 8 of 13 rungs and lines are in both.
The older file was modified 2026-11-30 15:19, the newer modified 2026-12-01 09:42.

8 changes: 4 added, 3 changed, 1 renamed

~ Tag Motor1_Run_Cmd was renamed to Motor1_Run_Req in 2 rungs.
  Motor1_Run_Req · 2 places · Motor1_Run_Cmd -> Motor1_Run_Req
  ...

+ Rung 1 was added with output OTE Start_Horn.
  MainProgram / Motor_Control / rung 1 · + XIC(Motor1_Run_Req) XIO(Motor1_Run) OTE(Start_Horn)
  ...

~ OTE Motor1_Run was replaced by TON Motor1_RunDelay with a preset of 2000 ms.
  MainProgram / Motor_Control / rung 3 · - OTE Motor1_Run · + TON Motor1_RunDelay
  - Rung 2 (before)
    │  Motor1_StartDelay.DN  - Motor1_Run  │
    ├──────────┤ ├──────────╌╌╌╌╌( )╌╌╌╌╌╌─┤
  + Rung 3 (after)
    │  Motor1_StartDelay.DN  ┌────────────────────────┐  │
    ├──────────┤ ├──────────━┤ + TON                  ├━─┤
    │                        │ Timer  Motor1_RunDelay │  │
    │                        │ Preset            2000 │  │
    │                        │ Accum                ? │  │
    │                        └────────────────────────┘  │

~ XIC Maint_Bypass was added in parallel with XIC Motor1_Run, which is a bypass: power can now pass without XIC Motor1_Run.
  MainProgram / Motor_Control / rung 5 · + XIC Maint_Bypass
  ...
...
5 rungs unchanged.
Left out: 35 tag values, 10 timestamps.

Next: rung diff examples/motor_before.L5X examples/motor_after.L5X --report changes.pdf
```

The outputs above are cut where they say `...`. `diff` exits with 1 when
the files differ and 0 when the logic is the same. `--report changes.pdf`
writes the comparison as a change report to print or pass on, and
`--html changes.html` writes it as one page with no script in it.

```
$ rung xref examples/motor_after.L5X Motor1_Run
Motor1_Run
  BOOL · controller scope
  Motor 1 contactor output

4 uses
  MainProgram / Motor_Control / rung 1  XIO reads Motor1_Run
  MainProgram / Motor_Control / rung 5  XIC reads Motor1_Run
  MainProgram / Motor_Stats / line 2     reads Motor1_Run
  MainProgram / Motor_Stats / line 5     reads Motor1_Run

What writes it
  Nothing in this file writes it.

What it is a condition for
  MainProgram / Motor_Control / rung 1  OTE(Start_Horn)
  MainProgram / Motor_Control / rung 5  MOV(Speed_SP,Speed_Ref), OTE(Speed_High_Alarm)

Next: rung show examples/motor_after.L5X Motor_Control
```

## Install

Download a release from [GitHub Releases](https://github.com/tractian/rung/releases).
A release comes with six files, each with its `.sha256` checksum and a combined
`SHA256SUMS.txt`:

| File | For |
|---|---|
| `Rung_0.1.0_aarch64.dmg` | The desktop app, macOS on Apple silicon (macOS 10.15 or later) |
| `Rung_0.1.0_x64-setup.exe` | The desktop app installer (NSIS), Windows on x86-64 |
| `Rung_0.1.0_x64_en-US.msi` | The desktop app installer (MSI), Windows on x86-64 |
| `rung-0.1.0-aarch64-apple-darwin.tar.gz` | The `rung` command line, macOS on Apple silicon |
| `rung-0.1.0-x86_64-pc-windows-msvc.zip` | The `rung` command line, Windows on x86-64 |
| `rung-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | The `rung` command line, Linux on x86-64. Built on Ubuntu 24.04; it needs glibc 2.39 or later. On an older system, build from source. |

There is no desktop app release for Linux or for Intel Macs. The browser build
is not hosted anywhere yet; build it from source.

**Release builds are signed.** The macOS desktop app (`.dmg` and `Rung.app`)
and `rung` binary are signed with an Apple Developer ID certificate and
notarized by Apple. The Windows installers (`.exe`, `.msi`) and `rung.exe` are
Authenticode-signed via Azure Artifact Signing. You can verify any download
against its checksum file (`shasum -a 256 -c Rung_0.1.0_aarch64.dmg.sha256` on
macOS, `sha256sum -c` on Linux, or `Get-FileHash` on Windows).

Once installed, the app is offered for controller program files (`.ACD`,
`.L5X`, TIA Portal, TwinCAT 3 and CODESYS project files): a double-click
opens one in Rung where no other program opens the type, and Rung is under
"Open with" where the vendor's software does. It never takes a type from
the vendor's software. `app/README.md` says how.

The command line's archive holds the program (`rung` or `rung.exe`) and the
notices (`LICENSE`, `licenses/`); unpack it and put the binary somewhere on
your `PATH`.

## Build from source

Rust stable, through `rustup`. The command line and the browser build need
1.82 or newer; the desktop app needs 1.94 or newer, because the Tauri
packages it is built on do. The repository is three cargo workspaces (the
root, `app/` and `web/`) that share one `target/` folder.

```
git clone https://github.com/tractian/rung.git
cd rung
```

**The command line.**

```
cargo install --path crates/rung-cli --locked   # puts `rung` in ~/.cargo/bin
```

To try it without installing, `cargo build --release -p rung-cli` leaves the
program at `target/release/rung`.

**The desktop app** (macOS; `app/README.md` has the rest).

```
cargo install tauri-cli --version 2.13.0 --locked
cd app
cargo tauri build          # target/release/bundle/macos/Rung.app and a .dmg
```

**The browser build** (`web/README.md` has the rest).

```
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
web/build.sh               # writes dist-web/
python3 -m http.server --directory dist-web 8000
```

**The checks.**

```
cargo test --workspace     # the command line and the library crates
tools/check.sh             # everything: the tests and clippy of all three workspaces, and the licence check
```

`tools/check.sh` says at its top what it needs.

## Commands

`open`, `show`, `diff`, `xref`, `tags`, `roles`, `print`, `export` and
`doctor`. Every command takes `--json`, `--ascii`, `--no-color` and
`--width N`, and honours `NO_COLOR`. Exit codes: 0 done; 1 `diff` found
differences or `xref` found nothing; 2 could not run. `rung help <command>`
describes each, and `docs/commands.md` has the rest: how folders and zip
archives are opened, what `rung xref` answers and where it stops.

## Formats

| Format | Files | State |
|---|---|---|
| Rockwell L5X | `.L5X` | Ladder drawn, structured text, tags, data types, Add-On Instructions, tasks, modules |
| Rockwell ACD | `.ACD` | Best-effort; the format has no public description. Versions 21.03 to 24 store their logic encrypted and are listed, not read |
| Siemens TIA Portal project | The project folder with `System/PEData.plf`, `.zap13` to `.zap21` | Best-effort; the format has no public specification. V14 to V21 |
| Siemens TIA Portal exports | SimaticML `.xml`, `.scl`, `.awl`, `.db`, `.udt`, `.s7dcl`, version control workspaces | LAD drawn, SCL and STL as text |
| TwinCAT 3 | `.TcPOU` and the other object files, project folders, `.tnzip` `.tszip` `.tpzip` | Structured text; ladder drawn for the build-4026 editor and for some shapes of the classic editor |
| CODESYS project | `.project`, `.library`, `.projectarchive` | Best-effort; the format has no public description. Only projects saved without the "integrity check" setting |
| PLCopen XML | `.xml` | Both namespaces; ladder drawn when a network is a series/parallel circuit |
| Zip archive | Any name | Opened by what it holds; never unpacked to disk |

Function block diagrams, sequential function charts and Siemens GRAPH are
kept as text or named, not drawn, except function block diagrams in CODESYS
project files. `docs/formats.md` has the whole table: what each reader
reads and what it keeps as text. Whatever a reader could not read in a
file, `rung open` lists for that file.

Two files in different formats can be compared (an ACD and an L5X of the
same project, say). `docs/compare.md` says what the comparison's answers
mean.

## Tag roles

`rung roles` and the desktop app point out the tags that protect or stop
equipment: a Trip, an Interlock or a Bypass, each marked `AI`. A small model
that runs on this computer reads how each tag is named and used in the
logic. Its weights (about 11 MB) are not in this repository: they ship
inside the released desktop app. A build from source has no weights:
everything else works, the app points out no tags, and `rung roles` says
the weights were not found. `crates/rung-roles/README.md` has the rest.

## Security

Rung is meant to open files you do not trust.

- It does not use the network, send telemetry or update itself.
- Reading never writes. The only files written are the ones you name
  (`--html`, `--report`, `--pdf`, `--xlsx`, `--csv`), and the desktop app's
  two settings files: its list of recent files and what a person chose
  (theme, window size and the like).
- XML with a DOCTYPE or an entity declaration is refused. File size, nesting
  depth and element count are capped.
- Compressed data is unpacked in memory with a cap on the total (1 GB by
  default) and on the number of members.
- A zip archive is never unpacked to disk. Entry count, the size of each
  entry, the total and the compression ratio are capped. An archive with an
  encrypted entry, a symbolic link, a name that is not a plain relative path
  (absolute, a drive letter, `..`), two entries of one name, or an entry
  whose own header disagrees with the archive's directory is refused whole.
- Protected routines are never decoded.
- Control characters and escape sequences from a file are stripped from
  terminal output and escaped in `--json` output. HTML pages carry a content
  security policy that allows no script, and contain none.
- Readers return an error on a broken or hostile file; they do not panic.

`docs/ARCHITECTURE.md` has the list with the test for each item. To report
a problem, see `SECURITY.md`.

## More

| Document | What |
|---|---|
| `docs/commands.md` | The command line in full |
| `docs/formats.md` | What each reader reads and what it keeps as text |
| `docs/compare.md` | What the comparison's answers mean |
| `docs/ARCHITECTURE.md` | How the code is laid out and how the pieces fit |
| `docs/dependencies.md` | The third-party crates and their licences |
| `app/README.md`, `web/README.md` | The desktop app and the browser build |
| `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md` | How to send a change, how to report a security problem, what each release holds |

## Trademarks

Rockwell, Logix, Studio 5000, Siemens, TIA Portal, CODESYS, TwinCAT and
Beckhoff are trademarks of their owners. Rung is not affiliated with or
endorsed by any of them.

## Licence

Apache-2.0. See `LICENSE`; `licenses/` has the notices of the third-party
packages. Maintained by TRACTIAN.
