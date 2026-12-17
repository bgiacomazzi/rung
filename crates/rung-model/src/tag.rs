//! Declarations: tags, data types and Add-On Instructions.

use crate::{Config, Routine};
use serde::{Deserialize, Serialize};

/// Where a declaration sits and what it is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagUsage {
    /// The file does not say.
    #[default]
    Unspecified,
    /// Controller scope or a global variable list.
    Global,
    /// Program scope or a `VAR` block.
    Local,
    /// Input parameter.
    Input,
    /// Output parameter.
    Output,
    /// In-out parameter.
    InOut,
    /// Static variable of a function block (TIA `Static`).
    Static,
    /// Temporary variable.
    Temp,
    /// Declared in a constant section.
    Constant,
    /// Function return value.
    Return,
    /// `VAR_EXTERNAL`.
    External,
    /// A member of a data type or of a structured tag.
    Member,
    /// Anything else, as the file names it.
    Other(String),
}

/// Rockwell's tag kinds; other formats use [`TagKind::Base`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagKind {
    /// An ordinary tag.
    #[default]
    Base,
    /// Another name for a tag or part of one; see [`Tag::alias_for`].
    Alias,
    /// Produced for other controllers.
    Produced,
    /// Consumed from another controller.
    Consumed,
    /// Anything else, as the file names it.
    Other(String),
}

/// A tag or variable declaration. Also used for data type members, Add-On
/// Instruction parameters and block interface members.
///
/// The model holds declarations only. The value a tag had when the file was
/// saved from a running controller is runtime data and is never read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tag {
    /// Name as written.
    pub name: String,
    /// Data type as written (`BOOL`, `TIMER`, `"UT_Valve"`, `ARRAY[0..9] OF INT`).
    pub data_type: String,
    /// Array dimensions as written, where the format keeps them apart from
    /// the type (Rockwell `Dimensions="2,3"`).
    pub dimensions: Option<String>,
    /// Description or comment shown beside the tag. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Scope or interface section.
    pub usage: TagUsage,
    /// Base, alias, produced or consumed.
    pub kind: TagKind,
    /// What an alias tag points at.
    pub alias_for: Option<String>,
    /// Hardware address as written (`%IX0.0`, `%I0.0`).
    pub address: Option<String>,
    /// Declared constant.
    pub constant: bool,
    /// A value that is part of the program: an IEC or TIA declared initial
    /// value, an Add-On Instruction parameter default, or the value of a
    /// Rockwell tag marked `Constant`. Never a value captured from a running
    /// controller.
    pub initial_value: Option<String>,
    /// Safety tag (GuardLogix `Class="Safety"`).
    pub safety: bool,
    /// External (HMI, OPC UA) access as written.
    pub external_access: Option<String>,
    /// Comments on parts of the tag (Rockwell bit and member comments), as
    /// `(operand suffix, text)`. Documentation; not fingerprinted.
    pub comments: Vec<(String, String)>,
    /// Members declared in line (a TIA struct inside an interface), in order.
    pub members: Vec<Tag>,
    /// Other declaration settings that change behaviour (`Radix`, `Required`,
    /// `Retain`). Fingerprinted.
    pub config: Config,
}

impl Tag {
    /// A declaration with a name and a type; everything else default.
    pub fn new(name: impl Into<String>, data_type: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            data_type: data_type.into(),
            ..Self::default()
        }
    }

    /// Sets the usage.
    pub fn with_usage(mut self, usage: TagUsage) -> Self {
        self.usage = usage;
        self
    }

    /// Sets the description.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// What a data type is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataTypeKind {
    /// A structure (Rockwell UDT, IEC `STRUCT`, TIA PLC data type).
    #[default]
    Struct,
    /// An enumeration; members are the values.
    Enum,
    /// A new name for another type; `base_type` says which.
    Alias,
    /// A union.
    Union,
    /// A string type with a fixed length (Rockwell `StringFamily`).
    String,
    /// Anything else, as the file names it.
    Other(String),
}

/// A user-defined data type.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DataType {
    /// Name as written.
    pub name: String,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Structure, enumeration, alias and so on.
    pub kind: DataTypeKind,
    /// The underlying type of an alias, enumeration or sub-range.
    pub base_type: Option<String>,
    /// Members in declaration order. For an enumeration each member is one
    /// value: its name, and its number in `initial_value` when the file gives one.
    pub members: Vec<Tag>,
    /// The declaration as text, where the format stores it as text (TwinCAT
    /// `.TcDUT`, a TIA `.udt` source).
    pub declaration: Option<String>,
    /// Safety-compliant type.
    pub safety: bool,
    /// Other settings that change behaviour. Fingerprinted.
    pub config: Config,
}

/// A Rockwell Add-On Instruction definition.
///
/// IEC function blocks and TIA FBs are [`Program`](crate::Program)s with
/// [`ProgramKind::FunctionBlock`](crate::ProgramKind::FunctionBlock); this
/// type is for Logix, where an AOI is a separate kind of object.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AddOn {
    /// Name; also the mnemonic used to call it on a rung.
    pub name: String,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// Revision as written (`1.0`).
    pub revision: Option<String>,
    /// Vendor field.
    pub vendor: Option<String>,
    /// Safety Add-On Instruction.
    pub safety: bool,
    /// True when the definition is source-protected and its logic is not readable.
    pub protected: bool,
    /// Rockwell's own signature of a sealed instruction, without its timestamp.
    /// Kept for display and for reporting; not fingerprinted.
    pub signature: Option<String>,
    /// Parameters in definition order. The order is the call's operand order.
    pub parameters: Vec<Tag>,
    /// Local tags.
    pub local_tags: Vec<Tag>,
    /// Routines (`Logic`, `Prescan`, ...).
    pub routines: Vec<Routine>,
    /// Other settings that change behaviour (`ExecutePrescan`). Fingerprinted.
    pub config: Config,
}
