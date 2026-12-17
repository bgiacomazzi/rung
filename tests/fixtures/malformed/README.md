# Malformed and hostile files

Small files that are damaged or built to attack a parser. None is a real
export. Every reader must answer each of them with an error or with a project
that carries diagnostics, and must never panic, hang or use unbounded memory.
`crates/rung-formats/tests/no_panic.rs` runs them all through the registry.

| File | What is wrong with it |
|---|---|
| `doctype_external_entity.L5X` | DOCTYPE with an external entity pointing at a local file. |
| `billion_laughs.xml` | Nested entity expansion ("billion laughs") in a PLCopen wrapper. |
| `deep_nesting.xml` | 5,000 nested elements. |
| `deep_branches.L5X` | Well-formed L5X whose rung text opens 4,000 nested branches, plus two rungs of unbalanced brackets. |
| `truncated.L5X` | Cut off in the middle of a rung. |
| `not_utf8.L5X` | Invalid UTF-8 bytes in an attribute. |
| `empty.L5X`, `empty.TcPOU` | Zero bytes. |
| `garbage.ACD` | 4 KB of noise with an ACD extension. |
| `acd_header_only.ACD` | The ACD first line, then a footer claiming 4,294,967,295 members. |
| `bad_gzip_member.ACD` | The ACD first line followed by a gzip header and damaged data. |
| `ladder_bad_json.TcPOU` | TwinCAT new-ladder POU whose `ModelJson` nests 600 branches and is never closed. |
| `simaticml_dangling_wire.xml` | SimaticML ladder network with a wire to a part that does not exist, a part wired to itself, and an empty wire. |
| `plcopen_cycle.xml` | PLCopen LD with a connection cycle, a reference to a missing element, and ids that are out of range or negative. |
| `plcopen_hostile_graph.xml` | Well-formed PLCopen LD whose wiring is wrong in many ways at once. The same file as `crates/rung-plcopen/tests/fixtures/hostile_graph.xml`. |
| `control_characters.json` | Rung JSON with terminal escape sequences, a bidirectional override and markup in names and comments. Reads fine; printers and renderers must show it inert. |

Add a file here whenever a reader bug is found by a damaged input, with a row
saying what it is.
