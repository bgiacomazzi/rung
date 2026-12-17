#!/bin/sh
# Packs the `rung` command line as a release carries it: the program,
# LICENSE and the licence texts of the packages compiled in.
#
#   tools/cli-archive.sh <target> [out folder]     (out is dist-cli/ at the top of the repository)
#
# <target> is the Rust target the program was built for, as in the
# archive's name: rung-<version>-<target>.tar.gz. The program is taken from
# target/<target>/release/rung, or from target/release/rung when that is
# not there (a build with no --target, on the machine of that target);
# the CARGO_TARGET_DIR variable names another folder than target/.
# Nothing is built here:
#
#   cargo build --release --locked -p rung-cli
#   tools/cli-archive.sh x86_64-unknown-linux-gnu
#
# Beside the archive goes its SHA-256 checksum.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
if [ $# -lt 1 ] || [ $# -gt 2 ]; then
  echo "usage: tools/cli-archive.sh <target> [out folder]" >&2
  exit 2
fi
target=$1
out=${2:-$root/dist-cli}

built=${CARGO_TARGET_DIR:-$root/target}
program=$built/$target/release/rung
[ -f "$program" ] || program=$built/release/rung
if [ ! -f "$program" ]; then
  echo "cli-archive.sh: no program at target/$target/release/rung or target/release/rung: cargo build --release --locked -p rung-cli" >&2
  exit 1
fi
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")
if [ -z "$version" ]; then
  echo "cli-archive.sh: no version in Cargo.toml" >&2
  exit 1
fi
if [ ! -s "$root/LICENSE" ]; then
  echo "cli-archive.sh: LICENSE is missing" >&2
  exit 1
fi
if ! ls "$root"/licenses/*.txt >/dev/null 2>&1; then
  echo "cli-archive.sh: no licence texts in licenses/" >&2
  exit 1
fi

name=rung-$version-$target
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/$name/licenses" "$out"
cp "$program" "$work/$name/rung"
chmod 755 "$work/$name/rung"
cp "$root/LICENSE" "$work/$name/"
cp "$root"/licenses/*.txt "$work/$name/licenses/"
(cd "$work" && tar -czf "$name.tar.gz" "$name")
mv "$work/$name.tar.gz" "$out/"
(cd "$out" && if command -v sha256sum >/dev/null 2>&1; then sha256sum "$name.tar.gz"; else shasum -a 256 "$name.tar.gz"; fi > "$name.tar.gz.sha256")
echo "$out/$name.tar.gz"
tar -tzf "$out/$name.tar.gz" | sed 's|^|  |'
