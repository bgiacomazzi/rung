# The `rung` command line

`rung help <command>` describes each command at the terminal. This page has
what does not fit there.

```
rung open <file|folder> [--no-app]          open it in the app, or say what is in it
rung show <file|folder> [routine]           draw the rungs of a routine
rung diff <old> <new> [--report out.pdf] [--html out.html] [--in-place] [--anyway] [--paper a4|letter]
rung xref <file|folder> <tag>               where a tag is used and what writes it
rung tags <file|folder> [--xlsx out.xlsx] [--csv out.csv]
                                            the tag list as an Excel workbook or CSV
rung roles <file|folder> [--xlsx out.xlsx] [--csv out.csv]
                                            the tags a model on this computer points out as protective
rung print <file|folder> --pdf out.pdf [--routine NAME] [--xref] [--paper a4|letter]
                                            a routine, or the whole program, as a PDF
rung export <file|folder> --html out.html   the whole program as one page
rung doctor                                 check this installation
```

`rung open` says what the file says about itself: the dates inside it,
each marked "(in the file)", and apart from them the file's last change on
disk. A date is shown as the file writes it, with a zone only when the file
writes one. A format that carries no date shows none.

Every command takes `--json` (one JSON object on one line, with a `version`
field), `--ascii`, `--no-color` and `--width N`, and honours `NO_COLOR`. Exit
codes: 0 done; 1 `diff` found differences or `xref` found nothing; 2 could
not run. A folder is read as one project when it is one: a TwinCAT project
folder, a TIA Portal project folder (the one with `System/PEData.plf`), or a
TIA Portal version control workspace or other folder of Siemens exports. For any other folder, `rung open` lists the controller programs it
finds in it, with the command that opens each, and a file it knows and
cannot read (a CODESYS project saved with the integrity check) with the
reason; the other commands take one of those files. A zip archive in such a
folder is not listed: name the archive itself.

A zip archive is known by its first bytes, whatever it is called, and opened
by what it holds: a TwinCAT archive (`.tnzip`, `.tszip`, `.tpzip`), or a
TIA Portal project archive (`.zap13` to `.zap21`), or a plain `.zip` of a
project folder, of Siemens exports, or of `.L5X`, `.ACD` or PLCopen files. With one project in it, every command works on the archive
as on that project. With several, `rung open` lists them with the command
that opens each (`rung open plant.zip/line1/Motor.L5X`), and that path works
in every command. An archive inside the archive is looked into, one level
only. A CODESYS project file (`.project`, `.library`, `.projectarchive`) is
a zip of its own kind and is opened as the project it is, also when it is a
`.project` or `.library` inside another archive. A project archive inside
another archive is named and not read. A TIA Portal project file (`.ap*`) opens
the project when `System/PEData.plf` is beside it; given alone it is named,
with where the data is.

## `rung xref`

A tag name gives the tag, every use with whether it reads or writes, what
writes it with the conditions in front, and what it is a condition for. A
member or bit (`Motor1_StartDelay.DN`) gives the uses of that member.

A name that several programs or blocks declare gives each of them with its
own uses, so nothing is left out because another block shares the name.
`Program.Tag` names one alone, in every format:

```
$ rung xref tests/fixtures/xref/siemens Start
3 tags are named Start: FC_MotorStart, FC_Stl, FC_StlMore.
Each is shown below. Name a program's own as Program.Start.

Start
  Bool · declared in FC_MotorStart
  Start pushbutton

0 uses

What writes it
  Nothing in this file writes it.

Start
  BOOL · declared in FC_Stl

1 use
  FC_Stl / FC_Stl / rung 1 / line 1  A reads #Start

What writes it
  FC_StlMore / FC_StlMore / rung 4 / line 2  bound by caller: Start := #Start

What it is a condition for
  FC_Stl / FC_Stl / rung 1  = #Motor

...
```

- **A block input or output** lists the calls that connect something to it:
  `bound by caller: bEnable := bEstopOk` under what writes an input, and
  `read by caller: bOpened => bOpen` for an output. This is read from calls
  in structured text and SCL, from the parameter lines of a statement list
  `CALL`, from the pins of a ladder or function block diagram box, and from
  an Add-On Instruction call. A call is only listed when the called block
  is in the file and declares the parameter with that direction.
- **A CODESYS or TwinCAT global variable** used without the name of its
  list is the list's variable, unless the block declares a variable of the
  same name (the local one wins) or the list carries the attribute
  `qualified_only` (its variables are only reached as `List.x`). A name
  that two lists declare is not guessed: the bare use stays "not declared"
  and both lists' variables are shown beside it.
- **The name of a data block, a global variable list, a block, a program
  or an Add-On Instruction** says what it is and lists what it declares,
  with how often each variable is used.
- **Siemens statement list**: a statement reads or writes its operand by
  its operation (`A`, `AN`, `O`, `ON`, `X`, `XN`, `L` read; `=`, `S`, `R`,
  `T` write; an edge flag, a timer start and a counter are read and
  written). A write that ends a run of plain bit checks lists those checks
  as its conditions. Any other operation leaves its operand listed as
  "uses", with nothing claimed.

Limits. Structured text statements are not analysed for the `IF` that
guards them. A statement list logic string with brackets, an edge, a
compare or a jump label in it gets no conditions. A structured text call
that goes on over several lines shows, for each parameter, the part of the
connected expression on that parameter's own line. Instruction list in
PLCopen, CODESYS and TwinCAT files is searched for names only. A CODESYS
variable list in one device or application is not kept apart from a list
of another device in the same file, and the global namespace operator
(`.x`) is read as plain `x`. Function block diagrams and
sequential function charts kept as text are not searched; the answer says
how many places that is.

## `rung doctor`

```
$ rung doctor
rung 0.1.0
  canonical text version 1, model version 1

Formats
  Rockwell L5X         reads          .l5x
  Rockwell ACD         reads          .acd
  PLCopen XML          reads          .xml
  TIA Portal project   reads          .plf
  CODESYS project      reads          .project .library .projectarchive
  TwinCAT 3            reads          .tcpou .tcdut .tcgvl .tcio .tctto .plcproj .tsproj .tnzip .tszip .tpzip
  Siemens TIA Portal   reads          .xml .scl .awl .stl .db .udt .s7dcl
  Rung JSON            reads          .json

Parts
  comparison           ready
  drawing              ready
  cross-reference      ready

Terminal
  output goes to a pipe or file
  colour off (NO_COLOR is set)
  drawing characters Unicode

Desktop app
  not installed; rung open prints its summary here

Tag roles
  no weights found; they come with the desktop app, or RUNG_ROLES names the file

Rung does not use the network, does not send telemetry and does not update itself.

Next: rung open <file>
```
