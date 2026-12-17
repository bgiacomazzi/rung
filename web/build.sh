#!/bin/sh
# Builds Rung for a browser: one folder of static files that any static
# file host serves, from any path.
#
#   web/build.sh [out]        (out is dist-web/ at the top of the repository)
#
# Needs the Rust target wasm32-unknown-unknown and the wasm-bindgen program
# of the version web/Cargo.toml names:
#
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version <that version> --locked
#
# The folder holds the desktop app's page (app/ui), the scripts that stand
# in for the desktop's commands and what a browser tab has around the page
# (web/page), the sample program (web/sample), the Rust code as
# WebAssembly, and the tag-role weights with their settings when they are in
# app/resources/roles/ (app/weights/fetch.sh). Without the weights the page
# works and points out no tags.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
out=${1:-$root/dist-web}
# Where cargo puts what it builds: the repository's target/ unless the
# CARGO_TARGET_DIR variable names another folder.
target=${CARGO_TARGET_DIR:-$root/target}

want=$(sed -n 's/^wasm-bindgen = "=\(.*\)"$/\1/p' "$here/Cargo.toml")
have=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2)
if [ "$have" != "$want" ]; then
  echo "build.sh: wasm-bindgen $want is needed: cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

(cd "$here" && cargo build --release --target wasm32-unknown-unknown)

rm -rf "$out"
mkdir -p "$out/roles"
cp "$root"/app/ui/* "$out"/
# The desktop's self-check has no part in a browser.
rm "$out/check.js"
# api.js here takes the place of the desktop's.
cp "$here"/page/* "$out"/
mkdir "$out/sample"
cp "$here"/sample/*.L5X "$out/sample/"
cp "$root/app/icons/32x32.png" "$out/icon.png"
cp "$root/app/icons/icon.png" "$out/icon-512.png"
cp "$root/app/icons/icon.svg" "$out/icon.svg"
# The licence goes where the code goes, with the licence texts of the
# packages compiled in.
mkdir "$out/licenses"
cp "$root/LICENSE" "$out"/
cp "$root"/licenses/*.txt "$out/licenses/"
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir "$out" "$target/wasm32-unknown-unknown/release/rung_web.wasm"

# The desktop gets its Content-Security-Policy from the app's configuration.
# A static page carries its own: nothing but this folder's own files.
policy="default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'"
awk -v policy="$policy" '
  { print }
  /<meta charset="utf-8">/ {
    print "<meta http-equiv=\"Content-Security-Policy\" content=\"" policy "\">"
    print "<link rel=\"icon\" href=\"icon.svg\" type=\"image/svg+xml\">"
    print "<link rel=\"icon\" href=\"icon.png\" sizes=\"32x32\">"
    print "<link rel=\"apple-touch-icon\" href=\"icon-192.png\">"
    print "<link rel=\"manifest\" href=\"manifest.webmanifest\">"
  }
  /<link rel="stylesheet" href="app.css">/ { print "<link rel=\"stylesheet\" href=\"web.css\">" }
  # First in the body, before anything is painted: the theme
  # (page/early.js), and the splash, which is there from the first paint
  # until the page takes it away (page/shell.js).
  /^<body/ {
    print "<script src=\"early.js\"></script>"
    print "<div id=\"splash\"><img src=\"icon.svg\" alt=\"\" width=\"56\" height=\"56\"><b>Rung</b><i></i></div>"
  }' "$root/app/ui/index.html" > "$out/index.html"
if ! grep -q 'Content-Security-Policy' "$out/index.html" || ! grep -q 'web.css' "$out/index.html" || ! grep -q 'id="splash"' "$out/index.html"; then
  echo "build.sh: app/ui/index.html has no <meta charset>, app.css or <body> line to add to" >&2
  exit 1
fi

weights=$root/app/resources/roles
if [ -f "$weights/tag-roles.safetensors" ] && [ -f "$weights/tag-roles.json" ]; then
  cp "$weights/tag-roles.safetensors" "$weights/tag-roles.json" "$out/roles/"
else
  echo "build.sh: no weights in app/resources/roles/: this build points out no tags" >&2
fi

# The offline copy (page/sw.js) is of this build: every file in the folder,
# under a name that changes when any of them does.
files=$(cd "$out" && find . -type f ! -name sw.js | LC_ALL=C sort | sed 's|^\./||')
# The names go into a script as they are, a line each: one with a character
# that would end the text it is written in, or the line, stops the build.
if printf '%s\n' "$files" | LC_ALL=C grep -q "[^A-Za-z0-9._/ -]"; then
  echo "build.sh: a file name in $out has a character other than letters, digits, space, . _ - and /:" >&2
  printf '%s\n' "$files" | LC_ALL=C grep "[^A-Za-z0-9._/ -]" >&2
  exit 1
fi
build=$(cd "$out" && printf '%s\n' "$files" | while IFS= read -r file; do cat "$file" || exit 1; done | cksum | cut -d' ' -f1)
list=$(printf "'./'"; printf '%s\n' "$files" | while IFS= read -r file; do printf ", '%s'" "$file"; done)
sed -e "s|__BUILD__|$build|" -e "s|\[__FILES__\]|[$list]|" "$here/page/sw.js" > "$out/sw.js"

echo "$out:"
ls -l "$out" "$out/roles" | awk 'NF > 8 { printf "  %10d  %s\n", $5, $9 }'
