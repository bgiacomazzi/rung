# Rung desktop app

A window on the same readers, comparison, drawing and cross-reference the
`rung` command line uses. It opens a controller program, shows it in the
vendor's own tree, draws the rungs, and compares two files. It works offline
and has no account.

It is a [Tauri 2](https://v2.tauri.app) app: a Rust program that shows one
page in the system's own web view. The page is plain HTML, CSS and JavaScript
modules in `ui/`. There is no framework, no npm, no bundler and no build step
for the page.

## What is in it

- Explorer: the project tree in the vendor's order (the Controller Organizer
  for Logix; folders, blocks or objects for the others), tabs, a breadcrumb.
- Rungs drawn by `rung-render`, the same SVG the HTML export carries.
- Hover a tag for its type, description, where it is turned on and how many
  times it is used. Hover an instruction for what it does.
- Click a tag for its cross-reference in the bottom panel. Each row jumps to
  the rung.
- Search, and a command palette on Ctrl/Cmd+K.
- Compare two files: the sentences are the navigation, with side by side and
  in place.
- Tag roles: a small model inside the app reads how each tag is used and
  points out the tags that protect or stop equipment. See Tag roles
  below.
- What a file says about itself: controller, firmware, the software that
  wrote it and the dates inside it, in the status bar and under "File" in
  the bottom panel, apart from the file's last change on disk.
- Save as HTML, for a file or a comparison.
- Save a comparison as a change report (PDF), a routine or the whole
  program as a PDF with its cross-reference, and the Protection view and
  the tag list as an Excel workbook or CSV. Each goes through the system's
  save dialog, which comes before the file is made; while a large one is
  made the status bar says `Saving` and its name. The paper is the one the
  reader's region prints on (US Letter or A4).
- Close, in the palette: closes what is open and lets go of its memory.
- Print (Ctrl/Cmd+P): what is on screen, without the app around it.
- A list of everything the reader could not read.
- Dark, light and high-contrast themes; the switch is in the status bar.
- An archive that holds several programs opens as a list of them, as a
  folder does.
- What a person chose is there at the next start: the theme, whether AI
  labels are shown, the side bar's width, the layout of a comparison,
  whether a file opens in the Explorer or the Protection view, and the
  window's size and place.

## Build

Needed once:

```
rustup toolchain install stable          # 1.94 or later
xcode-select --install                   # macOS: the compiler and linker
cargo install tauri-cli --version 2.13.0 --locked
```

Then, from this folder:

```
cargo test                               # command layer and shell tests
cargo tauri build                        # release .app and .dmg
```

The app is its own cargo workspace, so the command line keeps its short
dependency list. It shares the repository's `target/` folder
(`.cargo/config.toml`). The first release build compiles about 420 packages.

`cargo tauri dev` runs the app from source.

A release build carries the tag-role weights and their settings file when
they are in `app/resources/roles/` (see Tag roles):

```
app/weights/fetch.sh <where the weights are published>
```

The weights are not in this repository: they ship inside the app's release
builds. A build made without them works and points out no tags.

### What the build makes (macOS, Apple silicon)

| File | Size |
|---|---|
| `target/release/bundle/macos/Rung.app` | about 18 MB, of which the tag-role weights are 10.9 MB |
| `target/release/bundle/dmg/Rung_0.1.0_aarch64.dmg` | about 13 MB |

The bundle holds the program, `Info.plist`, the icon, the `roles` folder
with the weights, and `LICENSE` and `licenses/` with the licence
texts of the packages compiled in. The page is compiled into the program.
Minimum system: macOS 10.15.

A local build from source carries an ad-hoc signature
(`bundle.macOS.signingIdentity` is `-` in `tauri.conf.json`), which Apple
silicon needs for any program to run and which
`codesign --verify --deep --strict` accepts. Release builds published by
`.github/workflows/release.yml` override this to sign with an Apple Developer
ID certificate and notarize both `Rung.app` and the `.dmg`. See Signing below.

### Check a build

```
target/release/bundle/macos/Rung.app/Contents/MacOS/rung-app --check examples/motor_before.L5X
```

`--check` opens the file (or compares two), walks through the page the way a
person would (themes, a routine, a hover card, the cross-reference, search,
the palette, the roles, the comparison), prints one line of JSON saying what it saw,
and exits: 0 when something was drawn and nothing went wrong, 1 otherwise, 2
when the file could not be opened. It gives up after 60 seconds, and then
prints what the page had asked for and when, which shows how far it got. It
does not touch the list of recent files or what the app keeps of a
person's choices.

`--check --choose` is the test of the settings themselves. It reads and
writes the person's settings as the app does, and ends its walk by choosing
the dark theme, AI labels off and a comparison in place through the
functions the page's buttons call, and leaves them chosen. Run twice, the
second report's `kept` line says whether they were found. Run it with
`HOME` set to a scratch folder to leave one's own settings alone.

The check runs with nobody looking: behind a locked screen, or in a session
with no desktop. On macOS 14 and later the system suspends the scripts of a
web view that is not visible after a few seconds, so a check of a large file
would stop part way and never report. Under `--check` the window is
created with that turned off (`keep_the_check_running` in `src/lib.rs`); the
app a person uses keeps the system's behaviour.

### Saving without the dialog

A debug build of the app started with the variable `RUNG_SAVE_FOLDER` set to
a folder saves every file into that folder, under the name the save dialog
would have suggested, and shows no dialog. It is for running the app
unattended while testing. The variable is read once when the app starts; the
page cannot set it. A release build does not read it: there every save goes
through the system's dialog.
`tests/shell.rs` saves through the same command with a folder of its own.

### Settings in a folder of one's own

A debug build started with `RUNG_SETTINGS_FOLDER` set to a folder keeps
its two settings files there and not in the system's folder for the app,
under `--check` too. It is how a relaunch is tested without touching a
person's own settings. A release build does not read it.

## Tag roles

A small model inside the app reads how each tag is named and used and
points out the tags that protect or stop equipment. A tag it points out is
shown under one of three kinds, each with a colour: Trip, Interlock (a
permissive, an interlock or a protective device's signal) and Bypass.
Every other tag gets nothing. The kinds and their words are in `rung-roles`
(`Kind`).

The marks are the model's, not the file's. Every tag pointed out, and every
list or count of them, carries the model's mark. A tag is shown when the
model's probability that it is protective is at or above the cut that comes
with the weights. Every format goes through the same model, which reads
Rung's neutral form of the program.

Where they show:

- **On the rungs.** A tag pointed out is tinted, and listed under its rung
  with its kind and badge. The tint is the one mark inside the drawing
  itself.
- **In a tag's hover card.**
- **Protection** (the shield in the activity bar): every tag pointed out,
  with counts, filtered by kind. A row opens the tag's cross-reference.
- **In a comparison.** A change is marked when a rung or line it changed
  names a tag that is pointed out, and a line above the list counts them.
  The mark says the tag is on a changed rung, not that the change is about
  that tag.
- `AI labels` in the status bar turns them off and on: on the rungs, in the
  hover cards, in a comparison and in the status bar's count. The
  Protection view stays, since it shows nothing else.

Opening a file does not wait for the model. The file is on screen first and
everything else works; its tags are labelled on threads of their own, every
processor but one, in the order the file declares them. The marks do not
wait for the last tag: about every second and a half the page takes the
tags pointed out so far, on the rungs, in the Protection view and in a
comparison, and until the last one the Protection view counts the tags read
(`Reading tags: 1200 of 5142`). After the last one the view and the status
bar say how many tags were read of how many the file declares (`5142 of
5705 tags read`): the model reads the tags the cross-reference finds a use
for (`crates/rung-roles/README.md`). A program of several thousand tags
can take the better part of a minute. The release profile builds the
model's two crates for speed and the rest of the app for size.

The model runs in the app's own process, on the processor, through
`rung-roles` (`crates/rung-roles/README.md`). Nothing leaves the computer,
and there is no Python and no other program.

### Where the weights come from

The weights are one file, `tag-roles.safetensors`, 10.9 MB, with a settings
file, `tag-roles.json`, that holds the cut the app shows from. **Neither is
in the repository.** The build takes them from `app/resources/roles/` and
puts them in the bundle (`Contents/Resources/roles/` on macOS). Two things
say which files those are:

- `app/weights/MODEL`: one line, the model's name and the SHA-256 of the
  weights file.
- `app/weights/fetch.sh <source>`: copies both files for that name from
  where the weights are published (a folder, or an scp address) into
  `app/resources/roles/`. It refuses the weights when the checksum differs
  and the settings when they do not name that model and that checksum.
- `app/weights/trim.py`, run by `fetch.sh` (it needs `python3`): the
  settings file as it is made holds more than the app reads, and what goes
  into `app/resources/roles/`, and so into the bundle, is cut down to the
  model's name, the checksum of its weights, the classes in order, the rule
  for "protective" and the two cuts (`display_cut`, which the app shows
  from, and `strict_cut`).

The files are made from a training run by the training code, which prints
the checksum. The training code is not in this repository.

To ship another model: publish it under its name, and write the new name
and checksum in `app/weights/MODEL`. Nothing else changes when the model
answers with the same five classes; the app reads the model's sizes and
vocabulary from the weights file and the cut from the settings file. The
shipped model is `tag-roles-3`, stored as 16-bit numbers.

The weights file records which version of the text `rung-label` writes
about a tag the model was trained on. The shipped model was trained on
version 3, the version this build writes (`CARD_VERSION` in `rung-label`).
A model of another version is not run: no tag is pointed out, and the
Protection view names the two versions.

Both files are read as untrusted input. A missing or damaged one turns the
marks off and the rest of the app works.

## From the command line

`rung open <file>` hands the file to the app when the app is installed and
the command was typed at a terminal, and prints `Opened in the Rung app.`
With `--no-app`, with `--json`, or when output goes to a pipe, it prints its
summary instead. It looks for the app in `RUNG_APP` (a path, or `off`),
beside the `rung` program, then `/Applications/Rung.app` and
`~/Applications/Rung.app`. `rung doctor` says what it found.

The app takes one path to open or two to compare:

```
rung-app plant.ACD
rung-app before.L5X after.L5X
```

## What the page can and cannot do

The page is treated as untrusted, because it shows text from files nobody
has vetted.

- **No remote content.** The page and everything it loads are compiled into
  the program. The Content-Security-Policy is
  `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src ipc: http://ipc.localhost`
  with `base-uri`, `form-action`, `object-src` and `frame-ancestors` all
  `'none'`. No inline script or style, no `eval`.
- **A fixed set of commands.** The page can call the commands listed in
  `src/command_names.rs` and listen for four events. `build.rs` makes Tauri
  write a permission for each command, and `capabilities/main.json` grants
  exactly those to the one window. Nothing else is granted: no file system,
  shell, dialog, window or network permission.
- **The page never names a file.** Files are chosen in the system dialog,
  dropped on the window or given on the command line, and all three are
  handled in Rust. The page refers to what is open by a number. Recent files
  are reopened by their place in the list. The page is told a file's name
  and folder name, not its path.
- **File content reaches the page as text or as `rung-render` SVG.** Text is
  placed with `textContent`. The SVG, already escaped by `rung-render`, is
  the only markup the page parses (`ui/dom.js`, `drawing`). It is parsed
  apart from the page and checked before it is placed: a drawing with any
  element or attribute `rung-render` does not write is not shown. The
  list has no attribute that runs script, points to an address or carries
  style.
- **Large files.** A routine is drawn in pieces as it is scrolled to, at
  most 60 rungs or 2000 lines a request, and each command runs off the main
  thread.
- **No network, no telemetry, no updater.**

`tests/shell.rs` holds these to account: it compares the command list, the
handler and the capability file; reads the CSP; scans `ui/` for remote
addresses and markup-writing calls; and calls commands through Tauri's
permission check on its mock runtime, including ones that must be refused.

The app writes two files without being asked, both in its settings folder
(`~/Library/Application Support/com.tractian.rung/` on macOS):

- `recent.json`, the list of recent files: up to 12 entries of paths, a
  one-line description and a time.
- `preferences.json`, what a person chose: the page's choices (theme, AI
  labels, side bar width, comparison layout, view) and the window's size,
  place and whether it filled the screen.

The page's choices are not in the web view's local storage. That storage
belongs to the web view's own data folder, which the system keys to the
program that runs it: a copy of the app under another identifier, or the
bare binary, starts with none of it. A file beside `recent.json` is where
a person would look, and is the only place the window's size could go.

The page is handed its choices before its first script runs
(`window.__RUNG_KEPT__`, written by `Preferences::script`) and keeps one
through the `keep_preference` command, which takes a name from a fixed
list (`preferences::NAMES`) and a short word of letters and digits, and
nothing else. `ui/prefs.js` is the one module of the page that reads or
keeps a choice; the web build keeps the same names in the browser's local
storage (`web/page/api.js`).

The window is made by `src/window.rs`, not by the configuration
(`"create": false`), so that it opens at the kept size and place. A place
is used only if its top edge is on a screen that is connected now. The
size and place are written 0.4 s after the window was last moved or
resized, and again when it is closed and when the app ends, so they are
in the file however the app is ended: the menu's Quit, the system asking
it to quit, the last window closed, or the process stopped.

## Opening a program file from the system

An installed Rung offers itself for the file types that belong to
controller programs and that it reads: `.ACD`, `.L5X`; TIA Portal project
files and archives (`.ap13` to `.ap21`, `.zap13` to `.zap21`, `.ap15_1`,
`.zap15_1`); TwinCAT 3 (`.tsproj`, `.plcproj`, `.tnzip`, `.tszip`,
`.tpzip`, `.TcPOU`, `.TcDUT`, `.TcGVL`, `.TcIO`, `.TcTTO`); CODESYS
(`.project`, `.projectarchive`). The list is `OFFERED_EXTENSIONS` in
`rung-formats`. Types that many programs use (`.xml`, `.zip`, `.json`, text
sources such as `.scl` and `.awl`) are read but not offered for.

Rung is a guest on these types: it does not take a double-click away from
the vendor's software.

| | With the vendor's software installed | With nothing that opens the type |
|---|---|---|
| macOS | A double-click opens the vendor's program. Rung is under Open With. | A double-click opens Rung. |
| Windows | A double-click opens the vendor's program. Rung is under Open with. | Windows asks what to open the file with, and Rung is in its list; ticking Always keeps the choice. |

How each is done:

- **macOS** (`tauri.macos.conf.json`): the bundle's `Info.plist` lists the
  types under `CFBundleDocumentTypes` with the role Viewer and the rank
  Alternate. Apple's order of precedence is Owner, Default, Alternate, so
  any program that claims a type as its own comes first, and a choice the
  person made in Finder comes before all of them. Moving the app to the
  Trash removes the offer.
- **Windows** (`windows/hooks.nsh`, run by the NSIS installer): the app is
  registered under `Software\Classes\Applications\rung-app.exe` with its
  `SupportedTypes`, for the person who installs it. Nothing is written
  under a type's own key (`Software\Classes\.acd`), because that key names
  the program a double-click starts, and one written for a person stands in
  front of the one the vendor's installer wrote for the computer. That is
  also why Tauri's own `bundle.fileAssociations` is not used on Windows:
  its installer makes the app the default for every type listed. The
  uninstaller deletes the one key it wrote. An MSI built from this
  configuration registers nothing.
- **Linux**: not done. A desktop entry can name MIME types, but these
  types have none, and declaring them needs files the bundler does not
  write.

The file reaches the app as a path. Started by the system, the app opens
it; already running, it opens it in the window that is open, in place of
what was there, as a drop does. Two files selected and opened together are
compared. On macOS the system keeps to one copy of the app and sends it the
files (`RunEvent::Opened`). On Windows and Linux the system starts a second
copy, which hands its command line to the first and exits
(`tauri-plugin-single-instance`); Windows starts one copy for each selected
file, so files that arrive within a quarter of a second of each other are
taken together. `rung-app --check` always runs on its own. So on Windows
and Linux `rung open` and a second start of the app use the window that is
open.

The types keep the icon the system gives them: Tauri writes no document
icon.

## Windows

Signed Windows installers (`-setup.exe` and `.msi`) are published with each
release by `.github/workflows/release.yml`. To make the installers locally on a
Windows machine:

1. Install Rust with the MSVC toolchain and the Visual Studio C++ build
   tools.
2. `cargo install tauri-cli --version 2.13.0 --locked`
3. In `app/`, run `cargo test`, then `cargo tauri build`. This makes an NSIS
   setup program and an MSI under `target\release\bundle\`.
4. For computers with no connection, also run
   `cargo tauri build --config tauri.offline.conf.json`. It writes installers
   of the same names to the same place, so move the first ones away before
   it runs, and give these a name that says what they are.

Three things to know first:

- **The bundler downloads its tools.** On first use it fetches NSIS and the
  WiX toolset from GitHub, and from Microsoft the WebView2 setup program
  that goes into the installer (the whole runtime, for the offline one).
  That is the build machine, not the app, but it is a network fetch and
  should be done on purpose.
- **WebView2.** The app needs Microsoft's WebView2 runtime and does not
  start without it. Windows 11 has it, and nearly every Windows 10
  computer has it too; an LTSC or Server edition, or a plant computer that
  was never online, may well be without. There are two installers for that
  reason
  (`bundle.windows.webviewInstallMode`):

  | Installer | Carries | Larger by |
  |---|---|---|
  | The normal one (`tauri.conf.json`, `embedBootstrapper`) | Microsoft's setup program for the runtime | about 1.8 MB |
  | The offline one (`tauri.offline.conf.json`, `offlineInstaller`) | The runtime itself | about 127 MB |

  What each does:

  | The computer | The normal installer | The offline installer |
  |---|---|---|
  | Has the runtime | Installs Rung. Uses no network. | Installs Rung. Uses no network. |
  | No runtime, a connection | Runs Microsoft's setup program, which downloads the runtime from Microsoft, then installs Rung. | Installs the runtime it carries, then Rung. Uses no network. |
  | No runtime, no connection | Microsoft's setup program fails. The installer stops with "Failed to install WebView2! The app can't run without it. Try restarting the installer." Rung is not installed. | Installs the runtime it carries, then Rung. |

  So the one time an installer uses the network is the normal one on a
  computer without the runtime, and it is Microsoft's program fetching
  Microsoft's runtime. Rung itself never does. The MSI does the same and,
  where the setup program fails, ends with Windows Installer's own message.

  A third way is to carry one fixed version of the runtime beside the app
  (`fixedRuntime` with a `path`): it adds some 180 to 250 MB, is never
  updated, and does not run from a network share. It is not set up here.

  Should the runtime be removed after Rung is installed, the app shows
  "Could not find the WebView2 Runtime" with the address to get it from,
  and closes.
- **Where `rung open` looks for the app.**
  `%LOCALAPPDATA%\Rung\rung-app.exe` and `%ProgramFiles%\Rung\rung-app.exe`,
  the installers' defaults.

There is no Linux release of the app either: `cargo tauri build` on a Linux
machine with WebKitGTK makes a `.deb`, an `.rpm` and an AppImage.

## Signing

Release builds are signed in CI by `.github/workflows/release.yml` (triggered
on `v*` tags or `workflow_dispatch`):

- **macOS**: signed with an Apple Developer ID Application certificate and
  notarized and stapled via the App Store Connect API (`APPLE_CERTIFICATE`,
  `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_API_KEY`,
  `APPLE_API_ISSUER`, `APPLE_API_KEY_P8`). Both the desktop bundle
  (`Rung.app` and `.dmg`) and the `rung` CLI binary are signed and notarized.
- **Windows**: Authenticode-signed with Azure Artifact Signing via OIDC
  (`AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` secrets and
  `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`,
  `AZURE_SIGNING_CERT_PROFILE` variables). The NSIS installer, MSI installer
  and `rung.exe` are all signed and verified with `Get-AuthenticodeSignature`.

To sign locally on **macOS** with a Developer ID Application certificate in the
keychain, override `bundle.macOS.signingIdentity` (which defaults to `-` in
`tauri.conf.json`) and set the App Store Connect API variables:

```
export APPLE_SIGNING_IDENTITY="Developer ID Application: <name> (<team id>)"
export APPLE_API_ISSUER=<issuer id>
export APPLE_API_KEY=<key id>
export APPLE_API_KEY_PATH=<path to the .p8 key>
cargo tauri build --config '{"bundle":{"macOS":{"signingIdentity":"'"$APPLE_SIGNING_IDENTITY"'"}}}'
```

The bundler signs with the hardened runtime, sends the app to Apple's notary
service and staples the ticket. `APPLE_ID`, `APPLE_PASSWORD` and
`APPLE_TEAM_ID` work in place of the three API variables. Notarization is a
network step on the build machine.

To sign locally on **Windows**, pass a `--config` overlay with
`bundle.windows.certificateThumbprint`, `digestAlgorithm` (`sha256`) and
`timestampUrl`, or `signCommand` for a signing service (as `release.yml` does
for Azure Artifact Signing) or hardware token; the bundler then signs the
program and both installers.

## Look

The workbench is rounded panels with a gap between them on a tinted page,
with a status bar that is part of the page. That is one layer at the end of
`ui/app.css`, switched on by the `soft` class on `<body>` in
`ui/index.html`. Take the class out and the panels are square and edge to
edge, with a status bar in the accent colour. The web build uses the same
page and so the same switch.

The side bar is 270 px wide until its edge is dragged (`ui/split.js`):
between 180 and 640 px, and never so wide that the rest of the window has
less than 420 px. The arrow keys move it by 16 px when the edge has the
focus, Home and End go to the limits, and a double-click or Enter puts it
back. The width is kept as the theme is.

## Layout

| Path | What |
|---|---|
| `src/command_names.rs` | The commands, named once for the build, the handler and the tests |
| `src/commands.rs` | The commands: thin, each calls `rung-session` |
| `src/session.rs` | Reading and comparing files from disk |
| `src/roles.rs` | Tag roles: finding the weights, and labelling on background threads |
| `resources/roles/`, `weights/` | Where the weights file goes, and which file it is |
| `src/recent.rs`, `src/launch.rs` | Recent files, command-line arguments |
| `src/settings.rs`, `src/preferences.rs` | The settings folder and its two files; what a person chose |
| `src/window.rs` | The window: opened where it was left, remembered when it closes |
| `../crates/rung-session/` | What is open and every question the page asks about it: the tree, routines, hover cards, cross-reference, search, a comparison, the export page, what a view may show of the tag roles. Shared with the web build (`../web/`) |
| `ui/` | The page |
| `capabilities/main.json` | What the window may call |
| `tests/command_layer.rs` | Every fixture through the command layer; hostile input; a 6000-rung routine |
| `tests/shell.rs` | The security rules above |
