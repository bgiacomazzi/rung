# Rung in a browser

The desktop app's page and the same Rust code, built to run in a browser
tab. A file is chosen or dropped, read into memory by the browser, and
opened by the Rust code as WebAssembly. There is no server: the build is a
folder of static files, and nothing is sent anywhere.

It is one interface, not two. The page is `app/ui`, unchanged. What the
desktop app does through Tauri commands, the page here does through
`page/api.js`, which the build puts in place of the desktop's `api.js`. The
commands themselves are `rung-session`, the crate the desktop app answers
from. What a browser tab needs around the page and a desktop window does
not is `page/shell.js`, which the page is handed as `HOST.browser`.

## Build

Needed once:

```
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked    # the version web/Cargo.toml names
```

Then:

```
app/weights/fetch.sh <where the weights are published>       # the tag-role weights; see app/README.md
web/build.sh                                                 # writes dist-web/
```

`dist-web/` is the whole thing: `index.html`, the page's scripts and style
sheets, `rung_web_bg.wasm` with its loader `rung_web.js`,
`roles/tag-roles.safetensors` with `roles/tag-roles.json`, the sample
program, the icons, `manifest.webmanifest` and `sw.js`, and the notices:
`LICENSE` and `licenses/` with the licence texts of the packages
compiled in. A build made without the weights works and points out no tags.

To look at it, serve the folder with any static file server, for one:

```
python3 -m http.server --directory dist-web 8000
```

It does not run from `file://`: a browser loads script modules and workers
over HTTP only.

`cargo test` in this folder checks the scripts against the page and the
commands (`tests/page.rs`). The commands themselves are tested where they
live, in `crates/rung-session`.

## Hosting

Any static file host, under any path: every address in the folder is
relative. Nothing else is needed from the host.

- No header is required. The page does not use `SharedArrayBuffer`, so it
  needs no cross-origin isolation headers.
- The WebAssembly file is compiled from its bytes, so it loads whatever
  type the host serves it under. `application/wasm` is the correct one.
- The weights file is 10.9 MB. It is fetched the first time a file is
  opened, and once for the offline copy where the browser keeps one. A host that
  compresses gets little from it. The WebAssembly file compresses to about
  a third.
- The start card and the workspace link to `../` for the site and
  `../#download` for the desktop app (`SITE` and `DESKTOP` in
  `page/shell.js`): the folder is meant to sit one level below the site.
  `SOURCE` there is empty, and no source link is shown, until the source
  has an address.
- Installing the page as an app and the offline copy need HTTPS, or
  `localhost`. Over plain HTTP the page works without them.
- The page carries its own Content-Security-Policy (`build.sh` writes it
  into `index.html`): scripts, styles, images, workers and connections from
  its own folder only. `frame-ancestors` cannot be set from a page; a host
  that can send headers may add it.

## What is different from the desktop app

- **A start card while nothing is open.** The desktop opens on its
  workbench with a Welcome tab. A browser tab shows one card instead: the
  name and version, the place to drop or choose files, the sample, and
  where the desktop app is. The workbench appears when something is open,
  and `Close` (the ✕ at the left of the status bar, or the palette) goes
  back to the card.
- **Close gives the memory back.** A WebAssembly instance never returns
  memory to the browser, so `Close` ends the core's worker and what was
  open goes with it; the next file starts a new one. A folder listing
  that is closed, or that a file was opened in place of, lets go of the
  folder's files in the core.
- **A splash on the way in.** `index.html` carries the mark, the name and
  a small moving line from its first paint. `shell.js` takes it away when
  the page has drawn what the engine answered and the model is in hand, and
  not before 0.65 s from the start of the load, so that it registers when
  the browser already had both: about 0.9 s in all then. A first visit over
  a slow line waits for the model for 4 s at most; it goes on loading behind
  the card. It is not shown again when a file is closed.
- **It says what was read.** On opening, a note and then the status bar
  give the file, its format and the software that wrote it, what the
  desktop's summary counts (routines, rungs, lines of text, tags) and how
  long the read took: from the file being in the page's hands to the
  answer, as measured, whatever it was.
- **A link to the desktop app.** The row above the editor ends with
  `Get the desktop app`, as the start card does. The version is on the
  start card. The tab's title is the open file's name.
- **No list of recent files.** A browser page cannot open a file again by
  itself. The Welcome screen leaves the list out (`HOST.recent` in
  `api.js`).
- **Files come through the browser.** "Open a file" and "Open a folder" show
  the browser's own dialogs; a file, two files or a folder can be dropped
  on the page. A folder is read into memory whole before it is looked at,
  so it should be the project's folder and not one far above it.
- **What a person chose is kept by the browser.** The theme, whether AI
  labels are shown, the side bar's width, the layout of a comparison and
  the view a file opens in are in the browser's local storage for the
  site, under `rung.` and the name the desktop keeps them by (`kept` in
  `page/api.js`). Where the browser refuses the storage, or it is full,
  the page works and the choices last as long as the tab.
- **Compare two files** asks for both in one dialog and puts the older
  first, as a drop of two files does on the desktop.
- **Everything saved is a download**: the HTML page, the change report,
  a routine as a PDF, the workbooks and the CSV files. They are made in
  the page by the same code as on the desktop.
- **The file's last change** is what the browser says of the file chosen
  (`File.lastModified`), and is labelled so. A folder or an archive has
  none.
- **A file that makes the Rust code stop** cannot be caught the way the
  desktop catches it. The page says the same sentence, and what was open
  has to be opened again.

Everything else is the same code giving the same answers: the tree, the
rungs, hover cards, the cross-reference, search, the palette, a comparison,
the themes.

## The sample

`sample/Reclaim_Line.L5X` is the program the start card opens in a click: a
reclaim conveyor with a start permissive, five latched trips and a bypass
on a key switch, 23 rungs and a few lines of structured text. It was
written by hand for this repository, in the shape of a Logix Designer
export, and is Apache-2.0 like the rest; it was never exported from or
imported into Logix Designer. It opens through the same code as a chosen
file. `tests/page.rs` holds the card to what the file is.

## Installed, and with no connection

`manifest.webmanifest` lets Chrome, Edge and Safari install the page as an
app in a window of its own.

Installed from Chrome or Edge on a desktop, the page is also offered by
the system under "Open with" for the controller program types the desktop
app is offered for (`file_handlers` in the manifest; the list is
`OFFERED_EXTENSIONS` in `rung-formats`). The files chosen come through the
browser's launch queue and open as dropped files do: one to view, two to
compare, in the window that is open when there is one. The browser asks
the person the first time whether the page may open such files. Whether
the page becomes what a double-click opens is the system's and the
browser's doing. Safari and Firefox have no launch queue, and there the
manifest entry and the script do nothing.

`sw.js` keeps a copy of the folder, weights included, so the page opens
with no connection. How it behaves:

- With a connection every file comes from the host, as if `sw.js` were not
  there. A new build shows the first time the page is loaded.
- The copy is read when the host cannot be reached, when it answers with
  a server error (500 and up), and when it has not started to answer in
  5 seconds. A page opened from the copy takes the rest of its files from
  the copy, so it is of one build and does not wait again.
  Opening or reloading the page always asks the host first.
- The copy is of one build, whole. `build.sh` writes the list of files and
  a number made from their content into `sw.js`; a new build is copied in
  the background on the first visit after it is published, and the old
  copy goes when the new one is complete.
- The copy is made after the page has what it needs itself, and asks the
  host whether what the browser already holds is current. Where the host
  answers that (`ETag` or `Last-Modified`, which static hosts send), the
  first visit downloads the folder once, about 14 MB; where it does not,
  the WebAssembly and the weights are downloaded twice.

What a person meets when something goes wrong:

| What happened | What the person sees |
|---|---|
| No connection, after a visit that completed the copy | The page opens and works whole, labels included, from the copy |
| No connection, and the first visit was cut short before the copy was complete | The browser's own "no connection" page. The files already copied are kept, and the next visit with a connection fetches only the rest |
| The host answers with a server error, or does not answer | The copy opens, after at most 5 seconds for a host that says nothing |
| A new build is published and its copy cannot be completed | With a connection, the new build from the host. Without one, the old build from the old copy, whole. The next visit fetches what is missing, and then the old copy goes |
| The host stops part of the way through a file the page itself is fetching | That file fails as it would with no copy: the page says what it could not load, and a reload tries again |

## Tag roles

The model is the desktop's: `rung-roles`, from the same weights file. It
runs in Web Workers, each with its own instance of the WebAssembly and its
own copy of the weights, as many as the computer has processors less one
and at most eight. The core hands out a file's cards, the workers take them
eight at a time, and what the model points out goes back to the core after
each eight; the page asks every second and a half and shows what there is,
under `Reading tags: 1200 of 5142`, as on the desktop.

A file opens and reads the same with the weights still loading, missing or
damaged. A build without weights says `No model in this build.` Weights
that do not arrive, or workers that stop, give the file `AI labels
stopped` in the status bar and the Protection view, with no tag pointed
out; the next file opened fetches and starts afresh. A worker that
reports a problem, breaks, or has not answered in a minute is ended and
another takes its cards, up to three times for one file. Workers nobody
has used for 30 seconds are ended, and the memory they hold with them.

The core is watched the same way: if it says nothing for ten minutes
while something is asked of it, its worker is ended and the page says so.

## How it is put together

| Path | What |
|---|---|
| `src/lib.rs` | `Core`: what is open, and the page's commands by name. `Labeller`: the model in one worker |
| `page/api.js` | The page's `call` and `listen`, as the desktop's `api.js` gives them |
| `page/core.js`, `page/core-worker.js` | The core in a worker of its own, and the page's side of it |
| `page/files.js` | The files a person chooses or drops, read into memory |
| `page/shell.js`, `page/web.css`, `page/early.js` | The splash, the start card, the line that says what the page is, the tab's title; the chosen theme before the first paint |
| `page/manifest.webmanifest`, `page/sw.js` | Installing the page as an app; the offline copy |
| `sample/` | The program the start card offers |
| `page/labels.js`, `page/label-worker.js` | The labelling workers and the dealing of cards to them |
| `build.sh` | Makes `dist-web/` |
| `tests/page.rs` | Every command the page calls is answered or hidden; nothing is loaded from outside the folder; the sample and the manifest are what the page says |
| `tests/held.rs` | A listed folder's files are held as long as the listing is open, and no longer |
| `tests/browser/` | The built folder in headless Chrome: see below |

The page talks to one worker, the core, by messages. A request is a
command's name and its arguments; an answer is the JSON the desktop's
command gives. Files are handed over as buffers, not copied.

## Checked in a browser

`cargo test` does not start a browser. What needs one is in
`tests/browser/`, run against a built folder:

```
node web/tests/browser/run.mjs dist-web --files <folder>
```

It needs Node 22 or later and Chrome (`$CHROME`, or Google Chrome where
macOS keeps it; `$CHROME_ARGS` for flags a machine needs), and installs
nothing. It starts one headless Chrome,
serves the folder from this computer through a small host that can be
made to fail, and prints a line a run:

- the sample opens and is labelled; `Close` ends the core's worker at
  once and the labelling workers once idle; opened again, the sample is
  labelled again;
- labelling workers that break, or go silent, part of the way through a
  file are replaced, and the file ends with the labels it gets
  undisturbed; workers that keep breaking, or weights that do not arrive,
  give `AI labels stopped`, and the next file is labelled;
- a large file opened and closed six times, with the browser's memory
  after each `Close`;
- drawings with an event handler, a script, a link, a style, an outside
  reference or any other element or attribute `rung-render` does not
  write are not placed, and how long real drawings take to place;
- a theme, AI labels off, a wider side bar, a comparison in place and the
  Protection view are chosen, Chrome is quit and started again on the same
  profile, and the page is as it was left;
- a file with no tag to read says `No tags read`; `Close` puts the bottom
  panel away; a tree row that opens nothing does not answer the pointer;
  at 800 px the path and the open tab are in sight; an archive of several
  programs is a list to choose from;
- a tag's uses asked for just before `Close`, or while another file is on
  its way in, are not shown in what comes next; a file opened and closed
  twelve times while its tags are being read leaves nothing behind;
- the Tab key goes round the page in the order it is laid out and passes
  over a closed panel; a program is chosen from an archive's list with
  Enter;
- a page given no storage (reading it throws, as in a browser set to
  block a site's data), and one whose storage is full, open and label the
  sample, and a choice holds while the page is open;
- the offline copy: a first visit, then no connection, a host that
  answers 503, a host that says nothing, an update whose copy fails, and
  a first visit cut short.

`--files` names a folder holding `mid.L5X` (a program whose tags take the
model the better part of a minute), `large.L5X` (tens of megabytes) and
`line-backups.zip` (an archive of several programs). None is in the
repository; without them the runs that need them are left out.

## Sizes

| What | Size |
|---|---|
| `rung_web_bg.wasm` | 3.02 MB; 1.01 MB gzip; 0.75 MB brotli |
| The page: HTML, style sheets, scripts | 134 kB |
| `roles/tag-roles.safetensors` | 10.9 MB |
| The whole folder | 14 MB |

The build turns on WebAssembly SIMD (`.cargo/config.toml`), which every
current browser has. It is what makes the model usable: without it
labelling takes several times as long. It makes no difference to the size.
