# Fixtures of the Siemens reader

Hand-written files for this crate's own tests. **None of them was produced by
or imported into TIA Portal.**

Licence: Apache-2.0, as the rest of the repository.

| File | What it is |
|---|---|
| `sd_minimal/PLC_1/FB_Valve.s7dcl`, `.s7res` | A function block in SIMATIC SD text: a ladder network with a parallel branch, and an SCL network. The grammar follows the Siemens documentation page on LAD in SIMATIC SD and public samples. |
| `sd_minimal/PLC_1/UT_Valve.s7dcl` | A PLC data type in SIMATIC SD text. |
| `source_minimal/Blocks.scl` | Three blocks in one generated-source file: a function, a data block and a PLC data type. Written with LF line ends and no byte order mark; TIA Portal writes CRLF and a mark. |
| `source_minimal/OldStyle.awl` | A function in statement list source text. The statements are illustrative: no generated STL source was available to copy the layout from. It also has a start value over two lines, which the variable listing does not take apart. |

Real exports under the MIT licence are in
`tests/fixtures/third_party/siemens/` at the repository root.
