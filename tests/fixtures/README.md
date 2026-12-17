# Test fixtures

| Folder | What goes in it | Committed |
|---|---|---|
| `handwritten/` | Files written by hand from the documented formats. Not vendor exports. | yes |
| `malformed/` | Small damaged and hostile files. Every reader must return an error or a project with diagnostics for each of them, and must never panic. | yes |
| `third_party/` | Real files copied from MIT or Apache-2.0 projects, each with its origin and licence recorded in `third_party/README.md`. | yes |
| `xref/` | Files written by hand for the cross-reference tests: one name in several blocks, global variable lists with and without `qualified_only`, block calls with parameters, Siemens statement list. Not vendor exports. They are apart from `handwritten/` because every file there also has an expected tag card under `label_cards/`. | yes |
| `local/` | Anything else you test against on your own machine: files without a clear licence or that you may not share. Git-ignored. | never |

`crates/rung-formats/tests/no_panic.rs` opens every file under `handwritten/`,
`malformed/` and `third_party/` through the registry and fails if a reader
panics. A new fixture is covered by that test as soon as it is added.

Tests find this folder from their crate with:

```rust
let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
```
