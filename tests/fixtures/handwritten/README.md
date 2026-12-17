# Hand-written samples

These files were written by hand from the documented formats. They are **not
vendor exports**: none of them was produced by, or imported into, Logix
Designer, CODESYS, TwinCAT or TIA Portal. They exist so the readers have
something small and redistributable to parse. A reader that handles them has
shown nothing yet about real exports; that needs real files (see
`../third_party/` and `../local/`).

Licence: Apache-2.0, as the rest of the repository.

| File | Format | Content |
|---|---|---|
| `rockwell_minimal.L5X` | Rockwell L5X, written as a v33 full controller export | Controller `Motor_Demo`; one Add-On Instruction `FaultLatch` (2 rungs); 16 controller tags and 1 program tag with L5K and decorated data "as saved from a running controller"; `MainProgram` with `MainRoutine` (2 JSR rungs), `Motor_Control` (5 ladder rungs: seal-in with two branches, a TON, the AOI call, an output-side branch) and `Motor_Stats` (5 structured text lines); one continuous task. No byte order mark (real exports have one). `Speed_Max` is a constant tag. |
| `plcopen_minimal.xml` | PLCopen TC6 XML 2.01, standard dialect | LD program `MotorLadder` (rung 1: `(Start OR Motor) AND NOT Stop -> Motor`; rung 2: `Motor -> TON RunTimer(PT := T#5s).Q -> AtSpeed`), ST function `SpeedScale`, one configuration with a task. Validates against `tc6_xml_v201.xsd`. Not the CODESYS dialect: no network title markers, real coordinates. |
| `plcopen_codesys_dialect.xml` | PLCopen TC6 XML 2.0, CODESYS dialect | Written by hand from notes on one CODESYS V3.5 SP15 export (never opened in CODESYS): network markers, titles, comments, labels, the plain-text declaration, a byte order mark. The same file as `crates/rung-plcopen/tests/fixtures/codesys_dialect.xml`. |
| `twincat_minimal/MAIN.TcPOU` | TwinCAT 3 POU, structured text | Program with an action, a method, a property with a getter, and `LineIds` blocks. Written without a byte order mark and with LF line ends (real files have a mark and usually CRLF). |
| `twincat_minimal/MotorLadder.TcPOU` | TwinCAT 3 POU, new ladder editor (`LADDER` / `ModelJson`, build 4026) | The same two rungs as the PLCopen sample. |
| `twincat_minimal/StopInverted_NWL.TcPOU` | TwinCAT 3 POU, classic network editor (`NWL`) | One network: `NOT Stop -> Healthy`. |
| `siemens_minimal/FC_MotorStart.xml` | Siemens SimaticML (LAD function) | A ladder FC in the shape of a V16 to V18 export. |
| `siemens_minimal/FB_Latch.scl` | Siemens external source text (SCL) | One function block. |
