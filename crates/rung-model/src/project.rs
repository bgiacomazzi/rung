//! The project: source information, controller, programs and tasks.

use crate::canonical;
use crate::{AddOn, Config, DataType, Diagnostic, FileDate, Fingerprint, Routine, Tag};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Version of the model's JSON shape (`rung open --json`). Raised when a field
/// is removed or changes meaning; adding a field does not raise it.
pub const MODEL_VERSION: u32 = 1;

/// The file format a project was read from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    /// Not set.
    #[default]
    Unknown,
    /// Rockwell Logix Designer XML export (`.L5X`).
    RockwellL5x,
    /// Rockwell Logix Designer project file (`.ACD`).
    RockwellAcd,
    /// PLCopen TC6 XML (CODESYS, Beremiz and others).
    PlcopenXml,
    /// TwinCAT 3 files (`.TcPOU` and friends, or a project folder).
    Twincat,
    /// Siemens SimaticML from Openness or a VCI workspace.
    SiemensSimaticMl,
    /// Siemens external source text (`.scl`, `.awl`, `.db`, `.udt`).
    SiemensSource,
    /// Rung's own JSON form of this model.
    RungJson,
    /// Anything else, named by the reader.
    Other(String),
}

impl fmt::Display for SourceFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SourceFormat::Unknown => "unknown format",
            SourceFormat::RockwellL5x => "Rockwell L5X",
            SourceFormat::RockwellAcd => "Rockwell ACD",
            SourceFormat::PlcopenXml => "PLCopen XML",
            SourceFormat::Twincat => "TwinCAT 3",
            SourceFormat::SiemensSimaticMl => "Siemens SimaticML",
            SourceFormat::SiemensSource => "Siemens source text",
            SourceFormat::RungJson => "Rung JSON",
            SourceFormat::Other(name) => name,
        })
    }
}

/// Whose editor the drawing should look like.
///
/// The renderer draws each project in its vendor's convention and never
/// invents a notation: a Rockwell file looks like Logix Designer, a Siemens
/// file like TIA Portal LAD, PLCopen and TwinCAT files like the IEC 61131-3
/// editors (CODESYS, TwinCAT).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Convention {
    /// Logix Designer: rungs numbered from 0, `]/[`, `(L)` and `(U)`, the
    /// Controller Organizer tree (tasks, programs, routines).
    Rockwell,
    /// IEC 61131-3 editors: networks numbered from 1, `|/|`, `(S)` and `(R)`,
    /// POUs with actions and methods.
    #[default]
    Iec,
    /// TIA Portal: networks numbered from 1, `(S)` and `(R)`, the Project
    /// tree (program blocks, PLC data types, PLC tags).
    Siemens,
}

/// Whether the file is a whole project.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportKind {
    /// A whole controller or project.
    #[default]
    Full,
    /// Part of a project (one routine, one block, one POU file). The string
    /// names the part as the file does (`Rung`, `Routine`, `SW.Blocks.FC`).
    /// Declarations that came along as context are not authoritative.
    Partial(String),
}

/// What a reader left out on purpose, counted, so that a comparison can say
/// "left out: 412 tag values, 9 timestamps" instead of hiding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Omitted {
    /// Tag values and other runtime data present in the file and not read.
    pub tag_values: u64,
    /// Timestamps, user names and similar per-export facts not read (or kept
    /// only in [`SourceInfo::properties`]).
    pub timestamps: u64,
}

/// Where the project came from. Nothing here is fingerprinted.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceInfo {
    /// The file format.
    pub format: SourceFormat,
    /// Which vendor's drawing convention applies.
    pub convention: Convention,
    /// Identifier of the reader that produced the project (`rockwell-l5x`).
    pub reader: String,
    /// File or folder name as opened, without its directory.
    pub file_name: Option<String>,
    /// The engineering software that wrote the file (`Logix Designer`,
    /// `CODESYS`, `TIA Portal`), when the file says.
    pub software: Option<String>,
    /// That software's version as written (`33.00`, `V3.5 SP15`, `V16`).
    pub software_version: Option<String>,
    /// The format's own schema or file version as written (`1.0`,
    /// `tc6_0200`, `1.1.0.1`).
    pub schema_version: Option<String>,
    /// Whole project or a part.
    pub export: ExportKind,
    /// Counts of what the reader left out on purpose.
    pub omitted: Omitted,
    /// Other facts about the file worth showing but never comparing: the
    /// export date, the owner, export options. Keys are the file's own names.
    pub properties: Config,
    /// The dates the file states about itself: created, last changed,
    /// exported, saved. Only what the file really holds.
    pub dates: Vec<FileDate>,
}

/// Task scheduling type.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    /// Runs all the time.
    #[default]
    Continuous,
    /// Runs on a fixed period.
    Periodic,
    /// Runs on an event.
    Event,
    /// Anything else, as the file names it.
    Other(String),
}

/// A task and the programs it runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    /// Name as written.
    pub name: String,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Continuous, periodic or event.
    pub kind: TaskKind,
    /// Period or cycle time exactly as written, unit included where the file
    /// has one (`10`, `T#10ms`).
    pub rate: Option<String>,
    /// Priority as written.
    pub priority: Option<String>,
    /// Watchdog time as written.
    pub watchdog: Option<String>,
    /// Safety task.
    pub safety: bool,
    /// Inhibited (does not run).
    pub inhibited: bool,
    /// Names of the programs the task runs, in execution order.
    pub programs: Vec<String>,
    /// Other settings that change behaviour. Fingerprinted.
    pub config: Config,
}

/// What kind of code container a [`Program`] is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramKind {
    /// A program (Rockwell program, IEC `PROGRAM`).
    #[default]
    Program,
    /// A function block (IEC `FUNCTION_BLOCK`, TIA FB).
    FunctionBlock,
    /// A function (IEC `FUNCTION`, TIA FC).
    Function,
    /// A TIA organization block.
    OrganizationBlock,
    /// A TIA data block or an IEC global variable list: declarations only.
    DataBlock,
    /// A Rockwell equipment phase.
    EquipmentPhase,
    /// A Rockwell equipment sequence.
    Sequence,
    /// An IEC interface.
    Interface,
    /// Anything else, as the file names it.
    Other(String),
}

/// A container of routines and tags: a Rockwell program, an IEC POU, a TIA block.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Program {
    /// Name as written.
    pub name: String,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Program, function block, function and so on.
    pub kind: ProgramKind,
    /// Safety program or block.
    pub safety: bool,
    /// Disabled (Rockwell `Disabled="true"`).
    pub disabled: bool,
    /// Name of the routine that runs first (Rockwell `MainRoutineName`).
    pub main_routine: Option<String>,
    /// Name of the fault routine (Rockwell).
    pub fault_routine: Option<String>,
    /// Folder path shown in the vendor's tree (a VCI group, a TwinCAT
    /// folder, a Rockwell parent program). Organisational; not fingerprinted.
    pub folder: Option<String>,
    /// Child program names, in order (Rockwell `ChildPrograms`).
    pub children: Vec<String>,
    /// The declaration part as text, where the format stores it as text
    /// (TwinCAT `Declaration`, CODESYS `InterfaceAsPlainText`). Fingerprinted.
    pub declaration: Option<String>,
    /// Program-scope tags, or the POU or block interface, in file order.
    pub tags: Vec<Tag>,
    /// Routines in the order the vendor editor shows them.
    pub routines: Vec<Routine>,
    /// The vendor's own signature of the program, without its timestamp. Not fingerprinted.
    pub signature: Option<String>,
    /// Other settings that change behaviour. Fingerprinted.
    pub config: Config,
    /// Hint for the cross-reference: a global variable list whose variables
    /// may only be named with the list in front (`GVL.x`), as the CODESYS
    /// and TwinCAT attribute `qualified_only` asks. Not part of the canonical
    /// text: where a format keeps the declaration as text, the pragma is
    /// already in [`Program::declaration`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub qualified_only: bool,
}

impl Program {
    /// A program with a name; everything else default.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// The routine with this name, if there is one.
    pub fn routine(&self, name: &str) -> Option<&Routine> {
        self.routines.iter().find(|r| r.name == name)
    }
}

/// A hardware module in the I/O configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Module {
    /// Name as written.
    pub name: String,
    /// Catalog or order number.
    pub catalog_number: Option<String>,
    /// Firmware revision as written.
    pub revision: Option<String>,
    /// Name of the parent module.
    pub parent: Option<String>,
    /// Inhibited.
    pub inhibited: bool,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Other settings that change behaviour. Fingerprinted.
    pub config: Config,
}

/// The controller (or, for IEC formats, the PLC project) and everything in it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Controller {
    /// Controller or project name.
    pub name: String,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Processor type or catalog number (`1756-L83E`).
    pub processor: Option<String>,
    /// Firmware revision as written (`33.11`).
    pub revision: Option<String>,
    /// The vendor's own safety signature of the whole project, without its
    /// timestamp. Not fingerprinted.
    pub safety_signature: Option<String>,
    /// Settings that change behaviour (`MajorFaultProgram`,
    /// `ChangesToDetect`, SFC execution settings). Fingerprinted.
    pub config: Config,
    /// User-defined data types, in file order.
    pub data_types: Vec<DataType>,
    /// Add-On Instruction definitions, in file order.
    pub add_ons: Vec<AddOn>,
    /// Controller-scope tags and global variables, in file order.
    pub tags: Vec<Tag>,
    /// Programs, POUs and blocks, in the order the vendor editor shows them.
    pub programs: Vec<Program>,
    /// Tasks, in file order.
    pub tasks: Vec<Task>,
    /// Hardware modules, in file order.
    pub modules: Vec<Module>,
}

/// A routine together with where it sits.
#[derive(Debug, Clone, Copy)]
pub struct RoutineRef<'a> {
    /// Name of the program, POU, block or Add-On Instruction that owns it.
    pub owner: &'a str,
    /// True when the owner is an Add-On Instruction.
    pub in_add_on: bool,
    /// The routine.
    pub routine: &'a Routine,
}

/// A controller program read from a file, with what the reader had to say about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// [`MODEL_VERSION`] of the code that wrote this value.
    pub model_version: u32,
    /// Where it came from.
    pub source: SourceInfo,
    /// The content.
    pub controller: Controller,
    /// Everything the reader could not read or read best-effort.
    pub diagnostics: Vec<Diagnostic>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            model_version: MODEL_VERSION,
            source: SourceInfo::default(),
            controller: Controller::default(),
            diagnostics: Vec::new(),
        }
    }
}

impl Project {
    /// An empty project for a reader to fill in.
    pub fn new(format: SourceFormat, convention: Convention, reader: &str) -> Self {
        Self {
            source: SourceInfo {
                format,
                convention,
                reader: reader.to_string(),
                ..SourceInfo::default()
            },
            ..Self::default()
        }
    }

    /// Adds a diagnostic.
    pub fn diagnose(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }

    /// Every routine: Add-On Instruction routines first, then program
    /// routines, each in model order.
    pub fn routines(&self) -> Vec<RoutineRef<'_>> {
        let mut out = Vec::new();
        for add_on in &self.controller.add_ons {
            for routine in &add_on.routines {
                out.push(RoutineRef {
                    owner: &add_on.name,
                    in_add_on: true,
                    routine,
                });
            }
        }
        for program in &self.controller.programs {
            for routine in &program.routines {
                out.push(RoutineRef {
                    owner: &program.name,
                    in_add_on: false,
                    routine,
                });
            }
        }
        out
    }

    /// Routines matching a name the user typed: either `Routine` or
    /// `Program/Routine` (also `Program.Routine`). Matching is exact first,
    /// then without regard to case.
    pub fn find_routines(&self, query: &str) -> Vec<RoutineRef<'_>> {
        let all = self.routines();
        let matches = |r: &RoutineRef<'_>, fold: bool| {
            let eq = |a: &str, b: &str| {
                if fold {
                    a.eq_ignore_ascii_case(b)
                } else {
                    a == b
                }
            };
            if eq(r.routine.name.as_str(), query) {
                return true;
            }
            ['/', '.'].iter().any(|sep| {
                query
                    .split_once(*sep)
                    .is_some_and(|(owner, name)| eq(r.owner, owner) && eq(&r.routine.name, name))
            })
        };
        let exact: Vec<RoutineRef<'_>> =
            all.iter().copied().filter(|r| matches(r, false)).collect();
        if !exact.is_empty() {
            return exact;
        }
        all.into_iter().filter(|r| matches(r, true)).collect()
    }

    /// Number of rungs and networks in the whole project.
    pub fn rung_count(&self) -> usize {
        self.routines()
            .iter()
            .map(|r| r.routine.rungs().len())
            .sum()
    }

    /// The whole project as canonical text; see [`canonical::project_text`].
    pub fn canonical_text(&self) -> String {
        canonical::project_text(self)
    }

    /// SHA-256 over the canonical text of the whole project.
    pub fn fingerprint(&self) -> Fingerprint {
        canonical::project_fingerprint(self)
    }
}
