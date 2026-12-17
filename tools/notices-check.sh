#!/bin/sh
# Checks that what a release carries has its notices:
#
#   tools/notices-check.sh
#
# 1. Every package from crates.io that is compiled into a released form is
#    listed in that form's file in licenses/, and the file lists no package
#    the form no longer holds. The packages are the ones `cargo tree -e
#    normal` prints for the form's package and target from its lock file,
#    which is how licenses/README.md makes the files.
# 2. A package that is listed as carrying no licence file of its own has
#    the text of a licence it offers in the same file, from another package.
# 3. A form that compiles in rung-pdf lists the fonts that crate carries,
#    with their copyright lines and the statement that the files were
#    changed, and the folder of the fonts keeps that statement beside the
#    licence text.
# 4. Each released form takes LICENSE and licenses/*.txt with it:
#    the desktop bundle (app/tauri.conf.json), the web folder (web/build.sh)
#    and the command line's archive (tools/cli-archive.sh).
#
# It names every finding and fails when there is one. `cargo tree` reads
# the manifests of the packages for the target asked about; the ones not on
# this machine yet are downloaded.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
found="$work/found"
: > "$found"

# form <file in licenses/> <workspace folder> <package> <target> [<system it is built on>]
#
# A procedural macro is built for the machine that compiles, not for the
# target, and so is what only it uses: `cargo tree` on Linux leaves out the
# packages a macro needs on macOS alone. A form that names the system it is
# built on (as `uname -s` prints it) is held to its file exactly there; on
# another system a package the file lists and this machine's tree lacks is
# not a finding.
form() {
  file=$1 folder=$2 package=$3 target=$4 built_on=${5:-}
  if [ ! -s "$root/licenses/$file" ]; then
    echo "licenses/$file is missing" >> "$found"
    return
  fi
  if ! (cd "$root/$folder" && cargo tree --locked -e normal --target "$target" -p "$package" --prefix none --format '{p}') > "$work/tree" 2> "$work/tree.err"; then
    echo "licenses/$file: cargo tree failed for $package and $target: $(head -3 "$work/tree.err" | tr '\n' ' ')" >> "$found"
    return
  fi
  # A package of this repository is printed with its folder after it.
  awk '$3 !~ /^\((\/|[A-Za-z]:)/ { print $1 " " substr($2, 2) }' "$work/tree" | LC_ALL=C sort -u > "$work/built"
  if [ ! -s "$work/built" ]; then
    echo "licenses/$file: cargo tree printed no package for $package and $target" >> "$found"
    return
  fi
  # The fonts go wherever rung-pdf goes.
  if grep -q '^rung-pdf ' "$work/tree"; then
    for text in 'font: Roboto 2.138 | Apache-2.0 | ' 'font: Roboto Mono 2.002 | Apache-2.0 | ' 'Copyright 2011 Google Inc.' 'Copyright 2015 Google Inc.' 'changed from the originals' 'Roboto and Roboto Mono (crates/rung-pdf/fonts/LICENSE)'; do
      grep -qF -e "$text" "$root/licenses/$file" || echo "licenses/$file: the fonts of rung-pdf are compiled in, and the file does not hold: $text" >> "$found"
    done
  fi
  # A package's line: name, version, an optional [macro], then " | ".
  awk -F' [|] ' 'NF >= 4 && $1 ~ /^[^ ]+ [^ ]+( \[macro\])?$/ { split($1, part, " "); print part[1] " " part[2] }' "$root/licenses/$file" | LC_ALL=C sort -u > "$work/listed"
  LC_ALL=C comm -23 "$work/built" "$work/listed" | sed "s|^|licenses/$file: compiled in, with no licence text: |" >> "$found"
  if [ -z "$built_on" ] || [ "$(uname -s)" = "$built_on" ]; then
    LC_ALL=C comm -13 "$work/built" "$work/listed" | sed "s|^|licenses/$file: listed, and no longer compiled in: |" >> "$found"
  fi
  # A package with no file of its own: the text of a licence it offers has
  # to be in the file all the same. Each licence is known by a line of it.
  awk -F' [|] ' -v file="licenses/$file" '
    function has(id) {
      if (id == "MIT") return seen["Permission is hereby granted, free of charge"]
      if (id == "Apache-2.0") return seen["Apache License"]
      if (id == "BSD-3-Clause") return seen["Neither the name"]
      if (id == "MPL-2.0") return seen["Mozilla Public License Version 2.0"]
      if (id == "Zlib") return seen["as-is"]
      if (id == "Unicode-3.0") return seen["UNICODE LICENSE V3"]
      if (id == "Unlicense") return seen["This is free and unencumbered"]
      if (id == "0BSD") return seen["Permission to use, copy, modify, and/or distribute"]
      return 0
    }
    NF >= 4 && $NF == "no licence file in the package" { bare[$1] = $2; next }
    {
      if (index($0, "Permission is hereby granted, free of charge")) seen["Permission is hereby granted, free of charge"] = 1
      if (index($0, "Apache License")) seen["Apache License"] = 1
      if (index($0, "Neither the name")) seen["Neither the name"] = 1
      if (index($0, "Mozilla Public License Version 2.0")) seen["Mozilla Public License Version 2.0"] = 1
      if (index($0, "as-is")) seen["as-is"] = 1
      if (index($0, "UNICODE LICENSE V3")) seen["UNICODE LICENSE V3"] = 1
      if (index($0, "This is free and unencumbered")) seen["This is free and unencumbered"] = 1
      if (index($0, "Permission to use, copy, modify, and/or distribute")) seen["Permission to use, copy, modify, and/or distribute"] = 1
    }
    END {
      for (package in bare) {
        expression = bare[package]
        gsub(/[()]/, "", expression)
        gsub(/ *\/ */, " OR ", expression)
        every = split(expression, all, " AND ")
        for (a = 1; a <= every; a++) {
          any = split(all[a], one, " OR ")
          ok = 0
          for (o = 1; o <= any; o++) if (has(one[o])) ok = 1
          if (!ok) print file ": " package " carries no licence file, and no text of " all[a] " is in the file"
        }
      }
    }' "$root/licenses/$file" >> "$found"
}

form cli-macos.txt . rung-cli aarch64-apple-darwin
form cli-linux.txt . rung-cli x86_64-unknown-linux-gnu
form desktop-macos.txt app rung-app aarch64-apple-darwin Darwin
form web.txt web rung-web wasm32-unknown-unknown

# A file in licenses/ that no form above is checked against is carried by
# every release without anything saying what it is for.
for path in "$root"/licenses/*.txt; do
  case "$(basename "$path")" in
    cli-macos.txt | cli-linux.txt | desktop-macos.txt | web.txt) ;;
    *) echo "licenses/$(basename "$path") is for no released form this check knows" >> "$found" ;;
  esac
done

[ -s "$root/LICENSE" ] || echo "LICENSE is missing" >> "$found"
[ -s "$root/crates/rung-pdf/fonts/LICENSE" ] || echo "crates/rung-pdf/fonts/LICENSE is missing" >> "$found"
grep -qF -e 'These files are changed from the originals.' "$root/crates/rung-pdf/fonts/README.md" 2>/dev/null ||
  echo "crates/rung-pdf/fonts/README.md does not say that the fonts were changed" >> "$found"

# carries <file> <what it is> <text it must hold>...
carries() {
  file=$1 what=$2
  shift 2
  for text in "$@"; do
    grep -qF -e "$text" "$root/$file" || echo "$file: $what does not take $text" >> "$found"
  done
}
carries app/tauri.conf.json "the desktop bundle" '"../LICENSE": "LICENSE"' '"../licenses/*.txt": "licenses/"'
carries web/build.sh "the web folder" 'cp "$root/LICENSE" "$out"/' 'cp "$root"/licenses/*.txt "$out/licenses/"'
carries tools/cli-archive.sh "the command line's archive" 'cp "$root/LICENSE" "$work/$name/"' 'cp "$root"/licenses/*.txt "$work/$name/licenses/"'

if [ -s "$found" ]; then
  echo "notices-check.sh: $(wc -l < "$found" | tr -d ' ') findings:" >&2
  cat "$found" >&2
  exit 1
fi
echo "notices-check.sh: every released form has its notices"
