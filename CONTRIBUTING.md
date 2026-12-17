# Contributing

Bug reports, files a reader gets wrong, and changes are welcome.

## A file Rung reads wrongly

Open an issue with the output of `rung doctor`, the command you ran and what
it printed. `rung open <file>` lists what the reader could not read; include
that list. Attach the file only if you are free to share it. Do not send a
real plant program you are not free to share; describe it, or cut it down to
a small file that shows the same problem.

A security problem goes to the contact in `SECURITY.md`, not to an issue.

## A change

```
cargo test -p <crate>      # while working
tools/check.sh             # before sending: every test, the format, clippy, and the licence checks
```

`tools/check.sh` says at its top what it needs installed. The workflow in
`.github/workflows/check.yml` runs the same.

The repository is three cargo workspaces (the root, `app/` and `web/`).
Run `cargo fmt` in the one you changed before sending; clippy runs with
every warning an error.

- `docs/ARCHITECTURE.md` says how the crates fit: what a reader must
  return, what is fingerprinted, and the security rules with the test that
  holds each one.
- A reader says what it could not read, as a diagnostic. It never guesses,
  never panics on a damaged file, and never writes.
- A new third-party crate needs a row in `docs/dependencies.md` and has to
  pass `cargo deny`. The files in `licenses/` are then made again
  (`licenses/README.md`).
- Test files: written by hand, or copied from a project under MIT or
  Apache-2.0 with its origin and licence recorded
  (`tests/fixtures/README.md`). Nothing from a vendor's installation and
  nothing without a clear licence is committed.
- No vendor software is needed to build or test, and none may be required
  by a change.
