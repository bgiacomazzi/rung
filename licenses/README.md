# Licence texts of the third-party packages

A release of Rung carries code from other projects, compiled in. Each file
here is for one thing a release holds: the packages from crates.io that are
compiled into it, each with its version, licence and source, and the licence
and notice files those packages carry, each text printed once.

| File | What it is for | Package | Target |
|---|---|---|---|
| `cli-macos.txt` | The `rung` command line, macOS on Apple silicon | `rung-cli` | `aarch64-apple-darwin` |
| `cli-linux.txt` | The `rung` command line, Linux on x86-64 | `rung-cli` | `x86_64-unknown-linux-gnu` |
| `desktop-macos.txt` | The desktop app, macOS on Apple silicon | `rung-app` | `aarch64-apple-darwin` |
| `web.txt` | The build for a browser | `rung-web` | `wasm32-unknown-unknown` |

There is no file for the desktop app on Windows or Linux, which is not
released; the script below makes one for any target.

What is in a file and what is not:

- The packages are those `cargo tree -e normal` prints for the package and
  the target: normal dependencies, no build scripts' and no tests'. A
  procedural macro is among them though it runs in the compiler and is not
  linked; it and what only it uses are marked `[macro]`.
- The texts are read from each package's own folder in cargo's registry:
  every file at its top whose name starts with `LICENSE`, `LICENCE`,
  `COPYING`, `COPYRIGHT`, `NOTICE`, `UNLICENSE` or `PATENTS`, and the
  file its manifest names as `license-file`. A package that carries none
  says so on its line, and the licence given there is the one its manifest
  states.
- The Rust standard library is linked into every build and is not in these
  files. Its notices come with the Rust toolchain
  (`share/doc/rust/COPYRIGHT-library.html` in the toolchain's folder).
- The fonts `rung-pdf` carries (Roboto and Roboto Mono) are listed after
  the packages, with their copyright lines, the statement that the files
  were changed, and their licence text from `crates/rung-pdf/fonts/`.
- A package that carries no licence file and comes from the same source,
  under the same licence, as one that does is given that one's texts.
- Rung's own licence is `LICENSE` at the top of the repository. The test
  files copied from other projects are not in a release; each is beside its
  licence under `tests/fixtures/third_party/`.

## Making them again

The files follow the three lock files. When `Cargo.lock`, `app/Cargo.lock`
or `web/Cargo.lock` changes, make them again and commit what changed. It
needs `cargo` and `python3`, and the packages in cargo's registry, where a
build or `cargo fetch --locked` in each of the three folders puts them. The
Rust targets need not be installed. Make `desktop-macos.txt` on a Mac: the
app's procedural macros are built for the machine that compiles, and on
macOS they use two packages more than `cargo tree` lists on Linux.

`tools/notices-check.sh`, which `tools/check.sh` runs, fails when a file
here lists other packages than its form compiles in.

Save the script below as `notices.py` outside the repository, then, from
the top of the repository:

```
python3 -I notices.py . rung-cli aarch64-apple-darwin "the rung command line, macOS on Apple silicon" > licenses/cli-macos.txt
python3 -I notices.py . rung-cli x86_64-unknown-linux-gnu "the rung command line, Linux on x86-64" > licenses/cli-linux.txt
python3 -I notices.py app rung-app aarch64-apple-darwin "the Rung desktop app, macOS on Apple silicon" > licenses/desktop-macos.txt
python3 -I notices.py web rung-web wasm32-unknown-unknown "Rung for a browser" > licenses/web.txt
```

The arguments are the folder of the workspace, the package, the target, and
the words for the first line.

```python
import json, os, re, subprocess, sys
folder, package, target, title = sys.argv[1:5]
run = lambda *a: subprocess.run(["cargo", *a], cwd=folder, check=True, capture_output=True, text=True).stdout
# What the build of this package for this target compiles in: normal dependencies only.
edges, stack, macros, names = {}, [], set(), set()
for line in run("tree", "--locked", "-e", "normal", "--target", target, "-p", package, "--prefix", "depth", "--format", "{p}").splitlines():
    depth, name, version, rest = re.match(r"(\d+)(\S+) v(\S+)(.*)", line).groups()
    key = (name, version)
    names.add(key)
    if "(proc-macro)" in rest: macros.add(key)
    del stack[int(depth):]
    if stack: edges.setdefault(stack[-1], set()).add(key)
    stack.append(key)
linked, todo = set(), [(package, next(v for n, v in names if n == package))]
while todo:   # a procedural macro runs in the compiler: it and what only it uses are not linked
    key = todo.pop()
    if key in linked or key in macros: continue
    linked.add(key)
    todo += edges.get(key, ())
meta = json.loads(run("metadata", "--locked", "--format-version", "1", "--filter-platform", target))
crates = sorted((p for p in meta["packages"] if p["source"] and (p["name"], p["version"]) in names), key=lambda p: (p["name"].lower(), p["version"]))
is_text = re.compile(r"(licen[sc]e|copying|copyright|notice|unlicense|patents)", re.I)
texts, order = {}, []          # text -> the crates and files it came from
for p in crates:
    home = os.path.dirname(p["manifest_path"])
    found = sorted(f for f in os.listdir(home) if is_text.match(f) and os.path.isfile(os.path.join(home, f)))
    if p["license_file"] and p["license_file"] not in found: found.append(p["license_file"])
    p["texts"] = []
    for f in found:
        body = open(os.path.join(home, f), encoding="utf-8", errors="replace").read().replace("\r\n", "\n")
        body = "\n".join(l.rstrip() for l in body.strip("\n").split("\n"))
        if body not in texts: texts[body] = []; order.append(body)
        texts[body].append(f"{p['name']} {p['version']} ({f})")
        p["texts"].append(order.index(body) + 1)
# The fonts compiled into rung-pdf go wherever that crate goes.
fonts = []
if any(n == "rung-pdf" for n, v in names):
    body = open("crates/rung-pdf/fonts/LICENSE", encoding="utf-8").read().replace("\r\n", "\n")
    body = "\n".join(l.rstrip() for l in body.strip("\n").split("\n"))
    if body not in texts: texts[body] = []; order.append(body)
    texts[body].append("Roboto and Roboto Mono (crates/rung-pdf/fonts/LICENSE)")
    changed = "changed from the originals: cut down to Latin, Greek, Cyrillic and common symbols, without hinting and layout tables"
    fonts = [f"font: {name} | Apache-2.0 | {where} | {owner} | {changed} | texts {order.index(body) + 1}" for name, where, owner in (
        ("Roboto 2.138", "https://github.com/googlefonts/roboto", "Copyright 2011 Google Inc. All Rights Reserved."),
        ("Roboto Mono 2.002", "https://github.com/googlefonts/RobotoMono", "Copyright 2015 Google Inc. All Rights Reserved."))]
# A package that carries no licence file: the texts of another from the same source under the same licence, where there is one.
by_source = {}
for p in crates:
    if p["texts"] and p["repository"]: by_source.setdefault((p["repository"], p["license"]), p)
third = {(p["name"], p["version"]) for p in crates}
print(f"Third-party packages in {title}\n")
print(f"Made by the script in licenses/README.md for the package {package} and the target {target}.")
print(f"{len(crates)} packages from crates.io are compiled in as normal dependencies. {len(third & linked)} of them are linked")
print("into the program; the others, marked [macro], are procedural macros and what only they use,")
print("which run in the compiler. Each line gives name, version, licence, source, and the numbers of")
print("the texts below that the package carries. The texts are the packages' own files, each printed")
print("once. The Rust standard library (Apache-2.0 OR MIT, https://github.com/rust-lang/rust) is linked")
print("in as well and is not listed here: its notices come with the Rust toolchain. Rung itself is")
print("under the Apache License 2.0: see LICENSE.\n")
for p in crates:
    where = p["repository"] or f"https://crates.io/crates/{p['name']}"
    mark = "" if (p["name"], p["version"]) in linked else " [macro]"
    carried = "texts " + ", ".join(map(str, p["texts"])) if p["texts"] else "no licence file in the package"
    same = by_source.get((p["repository"], p["license"])) if not p["texts"] else None
    if same: carried = f"from the same source as {same['name']} {same['version']}: texts " + ", ".join(map(str, same["texts"])) + " | " + carried
    print(f"{p['name']} {p['version']}{mark} | {p['license'] or 'see its licence file'} | {where} | {carried}")
if fonts:
    print("\nThe fonts carried in every PDF Rung writes are compiled in as well:\n")
    print("\n".join(fonts))
for n, body in enumerate(order, 1):
    print(f"\n{'=' * 78}\nText {n}. Carried by: {', '.join(texts[body])}\n{'=' * 78}\n\n{body}")
```
