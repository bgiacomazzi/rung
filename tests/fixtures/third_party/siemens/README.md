# Siemens third-party fixtures

## practicalseries/

A small part of a real TIA Portal V16 Version Control Interface workspace.

| | |
|---|---|
| Repository | `practicalseries/PS2001-pal-software` on GitHub |
| Commit | `e46b222ed9fb736456ccda40c4aa33af6c143b32` (fetched 30 Nov 2026) |
| Licence | MIT, Copyright (c) 2020 Michael Gledhill. The text is in `practicalseries/LICENCE.md`, copied from the repository. |
| Changes | None. The files are byte for byte as in the repository; only 10 of the workspace's files are copied. |

Files, with the same paths as under the repository's workspace folder
`CON100/`:

- `.vci/workspace.vci.config`
- `Program blocks/OB00001_IntINrmMainProgram.xml`
- `Program blocks/OB00030_IntNCyclic_100ms.xml`
- `Program blocks/18 Std_Subroutines/100 Timing/FC18151_StdSubTimeEventRTC.xml`
- `Program blocks/18 Std_Subroutines/100 Timing/DB38151_Dy_SubTimeEventRTC.xml`
- `Program blocks/System blocks/Program resources/Timer_ms.xml`
- `PLC data types/UT01000_St_SysRevision.xml`
- `PLC data types/18 Std_Subroutines/100 Timing/UT38151_Dy_SubTimeEventRTC.xml`
- `PLC tags/Default tag table.xml`
- `PLC tags/PAL_SystemTags.xml`

What they cover: organisation blocks, a function, a global and an instance
data block, two PLC data types, two tag tables, ladder networks with
contacts, coils, comparisons, moves, timers, system instructions and block
calls, folders with spaces in their names.

## Not copied

`Czarnak/TIA-Portal-Local-Agent` is MIT, but its own
`tests/fixtures/manifest.json` marks its real V21 exports as
`"redistributable": false` (they come from another repository). They are
used only from `tests/fixtures/local/siemens/czarnak/`, which is git-ignored.
