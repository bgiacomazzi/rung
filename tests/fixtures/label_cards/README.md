# Expected tag cards

One `.cards` file for every file under `handwritten/`, `malformed/` and
`third_party/` that a reader opens: the cards of all its tags, separated by
a line of five dashes. `crates/rung-label/tests/card_parity.rs` compares
them with what `rung-label` builds, character for character.

These files are written by that test when `RUNG_LABEL_WRITE_EXPECTED` is
set (see `crates/rung-label/README.md`) and reviewed as a diff. Do not edit
them by hand.

Each file is derived from the fixture of the same path and carries text from
it: tag names, comments, rung text. It is under the same licence as that
fixture; for `third_party/`, see the table in `third_party/README.md`.
Nothing from `local/` is ever written here.
