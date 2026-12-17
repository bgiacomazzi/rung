#!/bin/sh
# Every check a change has to pass, in one run:
#
#   tools/check.sh
#
# The repository is three cargo workspaces: the command line with the
# library crates (the root), the desktop app (app/) and the web build
# (web/). `cargo test --workspace` at the root reaches only the first. This
# runs, for each of the three, the tests and clippy with every warning an
# error, and `cargo deny` (licences and advisories) where it is installed.
# Then tools/notices-check.sh: the licence texts in licenses/ cover every
# package a release compiles in.
# All three are also held to rustfmt's defaults, and to one set of lints:
# the root Cargo.toml states it for its crates, and app/ and web/, which
# cannot inherit it, state the same set in their own manifests.
# The root workspace's tests run a second time for a 32-bit target, where
# one is installed that this machine runs: sizes and offsets read from a
# file are as wide as the machine's addresses, the web build's are 32 bits
# wide, and the tests that hold sums of them inside that width pass on a
# 64-bit machine whether or not the sums are checked.
# It stops at the first step that fails and names it.
#
# The app's tests link the system's web view, as the app does: on Linux
# that needs the WebKitGTK development packages Tauri lists. `cargo deny`
# fetches the advisory database, which is the one step here that uses the
# network once the dependencies are on the machine.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)

skipped=""

# step <folder below the root> <command...>
step() {
  folder=$1
  shift
  echo "== ${folder}: $*"
  if ! (cd "$root/$folder" && "$@"); then
    echo "check.sh: FAILED in ${folder}: $*" >&2
    exit 1
  fi
}

step . cargo test --workspace --locked
step app cargo test --locked
step web cargo test --locked

narrow=i686-unknown-linux-musl
if [ "$(uname -sm)" = "Linux x86_64" ] && rustup target list --installed 2>/dev/null | grep -qx "$narrow"; then
  step . cargo test --workspace --locked --target "$narrow"
else
  skipped="the 32-bit tests (on Linux x86_64: rustup target add $narrow)"
fi

if cargo fmt --version >/dev/null 2>&1; then
  step . cargo fmt --all --check
  step app cargo fmt --check
  step web cargo fmt --check
else
  skipped="${skipped:+$skipped; }the format check (rustup component add rustfmt)"
fi

step . cargo clippy --workspace --all-targets --locked -- -D warnings
step app cargo clippy --all-targets --locked -- -D warnings
step web cargo clippy --all-targets --locked -- -D warnings

if cargo deny --version >/dev/null 2>&1; then
  step . cargo deny check licenses advisories
  step . cargo deny --manifest-path app/Cargo.toml check licenses advisories
  # The web build links nothing the command line's list does not allow.
  step . cargo deny --manifest-path web/Cargo.toml --config deny.toml check licenses advisories
else
  skipped="${skipped:+$skipped; }cargo deny (not installed: cargo install cargo-deny --locked)"
fi

# Every package compiled into a released form has its licence text in
# licenses/, and each form takes the notices with it.
step . sh tools/notices-check.sh

if [ -n "$skipped" ]; then
  echo "check.sh: passed; skipped: $skipped"
else
  echo "check.sh: passed"
fi
