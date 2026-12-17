//! Builds small CODESYS project files in memory, in the form the reader
//! reads: a zip of `.meta` and `.object` members with a shared string table
//! and schema table. Nothing here comes from a real project.
#![allow(dead_code)]

#[path = "../../../rung-safe/tests/support/zip_writer.rs"]
pub(crate) mod zip_writer;

use std::collections::HashMap;

pub(crate) const META: &str = "81297157-7ec9-45ce-845e-84cab2b88ade";
pub(crate) const POU: &str = "6f9dac99-8de1-4efc-8465-68ac443b7d08";
pub(crate) const METHOD: &str = "f8a58466-d7f6-439f-bbb8-d4600e41d099";
pub(crate) const DUT: &str = "2db5746d-d284-4425-9f7f-2663a34b0ebc";
pub(crate) const GVL: &str = "ffbfa93a-b94d-45fc-a329-229860183b1d";
pub(crate) const DEVICE: &str = "225bfe47-7336-4dbc-9419-4105a7c831fa";
pub(crate) const APPLICATION: &str = "639b491f-5557-464c-af91-1471bac9f549";
pub(crate) const TASK: &str = "98a2708a-9b18-4f31-82ed-a1465b24fa2d";
pub(crate) const LIBRARIES: &str = "adb5cb65-8e1d-4a00-b70a-375ea27582f3";
pub(crate) const TEXT_EDITOR: &str = "3b83b776-fb25-43b8-99f2-3c507c9143fc";
pub(crate) const NETWORK_EDITOR: &str = "25e509de-33d4-4447-93f8-c9e4ea381c8b";
pub(crate) const CHART_EDITOR: &str = "32d3375e-c010-41e2-9e43-b2fbf4f2b374";
pub(crate) const NO_PARENT: &str = "00000000-0000-0000-0000-000000000000";

/// A value as a test writes it.
#[derive(Debug, Clone)]
pub(crate) enum V {
    Null,
    Bool(bool),
    Int(i32),
    Long(i64),
    Text(String),
    /// A value of a named type stored as text: `("System.Guid", guid)`.
    Named(String, String),
    List(Vec<V>),
    Obj(String, Vec<(String, V)>),
}

pub(crate) fn text(value: &str) -> V {
    V::Text(value.to_string())
}

pub(crate) fn guid(value: &str) -> V {
    V::Named("System.Guid".to_string(), value.to_string())
}

pub(crate) fn named(value: &str) -> V {
    V::Named(
        "{bffb3c53-f105-4e85-aba2-e30df579d75f}".to_string(),
        value.to_string(),
    )
}

pub(crate) fn obj(type_id: &str, fields: Vec<(&str, V)>) -> V {
    V::Obj(
        type_id.to_string(),
        fields
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    )
}

pub(crate) fn varint(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Collects the strings and schemas of a project while its members are written.
#[derive(Default)]
pub(crate) struct Tables {
    strings: Vec<String>,
    string_index: HashMap<String, u32>,
    schemas: Vec<(u32, Vec<u32>)>,
    schema_index: HashMap<(u32, Vec<u32>), u32>,
}

impl Tables {
    pub(crate) fn string(&mut self, value: &str) -> u32 {
        if let Some(index) = self.string_index.get(value) {
            return *index;
        }
        let index = self.strings.len() as u32;
        self.strings.push(value.to_string());
        self.string_index.insert(value.to_string(), index);
        index
    }

    fn schema(&mut self, type_id: &str, fields: &[(String, V)]) -> u32 {
        let key = (
            self.string(type_id),
            fields
                .iter()
                .map(|(name, _)| self.string(name))
                .collect::<Vec<_>>(),
        );
        if let Some(number) = self.schema_index.get(&key) {
            return *number;
        }
        let number = self.schemas.len() as u32 + 1;
        self.schemas.push(key.clone());
        self.schema_index.insert(key, number);
        number
    }

    /// A value with its storage code in front, as a field declared "any" holds it.
    fn any(&mut self, value: &V, out: &mut Vec<u8>) {
        match value {
            V::Null => out.push(0x00),
            V::Bool(flag) => out.extend([0x01, u8::from(*flag)]),
            V::Int(number) => {
                out.push(0x08);
                out.extend(number.to_le_bytes());
            }
            V::Long(number) => {
                out.push(0x0a);
                out.extend(number.to_le_bytes());
            }
            V::Text(text) => {
                out.push(0x0e);
                varint(self.string(text), out);
            }
            V::Named(of, text) => {
                out.push(0x80);
                varint(self.string(of), out);
                varint(self.string(text), out);
            }
            V::List(items) => {
                out.push(0x41);
                varint(items.len() as u32, out);
                for item in items {
                    // A null element is "any" holding nothing.
                    if matches!(item, V::Null) {
                        out.push(0x00);
                    }
                    self.any(item, out);
                }
            }
            V::Obj(type_id, fields) => {
                out.push(0x0f);
                varint(self.schema(type_id, fields), out);
                for (_, field) in fields {
                    self.any(field, out);
                }
            }
        }
    }

    /// The bytes of one member holding `root`, which must be an object.
    pub(crate) fn member(&mut self, root: &V) -> Vec<u8> {
        let mut data = Vec::new();
        self.any(root, &mut data);
        let mut out = vec![0x02, 0x20, 0x09, 0x28];
        out.extend(0u32.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    pub(crate) fn string_table(&self) -> Vec<u8> {
        let mut out = Vec::new();
        varint(self.strings.len() as u32, &mut out);
        for (index, text) in self.strings.iter().enumerate() {
            varint(index as u32, &mut out);
            varint(text.len() as u32, &mut out);
            out.extend(text.as_bytes());
        }
        out
    }

    pub(crate) fn schema_table(&self) -> Vec<u8> {
        let mut out = Vec::new();
        varint(self.schemas.len() as u32, &mut out);
        for (number, (type_id, fields)) in self.schemas.iter().enumerate() {
            varint(number as u32 + 1, &mut out);
            varint(*type_id, &mut out);
            varint(fields.len() as u32, &mut out);
            for field in fields {
                varint(*field, &mut out);
                out.push(0x00);
            }
        }
        out
    }
}

/// A project being put together: objects, then the zip.
#[derive(Default)]
pub(crate) struct Builder {
    pub tables: Tables,
    pub members: Vec<(String, Vec<u8>)>,
    next: u32,
}

impl Builder {
    /// Adds an object under `parent` and returns its GUID.
    pub(crate) fn add(&mut self, parent: &str, name: &str, type_id: &str, object: V) -> String {
        self.next += 1;
        let id = format!("{:08x}-0000-4000-8000-000000000000", self.next);
        let meta = obj(
            META,
            vec![
                ("Guid", guid(&id)),
                ("ParentGuid", guid(parent)),
                ("Name", text(name)),
                ("TypeGuid", guid(type_id)),
                ("Timestamp", V::Long(638_000_000_000_000_000)),
            ],
        );
        let meta = self.tables.member(&meta);
        let object = self.tables.member(&object);
        self.members.push((format!("{id}.meta"), meta));
        self.members.push((format!("{id}.object"), object));
        id
    }

    /// The members with the two shared tables, before packing.
    pub(crate) fn all_members(&self) -> Vec<(String, Vec<u8>)> {
        let mut members = self.members.clone();
        members.push((
            "__shared_data_storage_string_table__.auxiliary".to_string(),
            self.tables.string_table(),
        ));
        members.push((
            "__shared_data_storage_schema_table__.auxiliary".to_string(),
            self.tables.schema_table(),
        ));
        members
    }

    pub(crate) fn zip(&self) -> Vec<u8> {
        pack(&self.all_members())
    }
}

pub(crate) fn pack(members: &[(String, Vec<u8>)]) -> Vec<u8> {
    let entries: Vec<zip_writer::Entry> = members
        .iter()
        .map(|(name, bytes)| zip_writer::entry(name, bytes))
        .collect();
    zip_writer::build(&entries)
}

/// A text document holding `source`, as the text editor stores it.
pub(crate) fn document(source: &str) -> V {
    let lines = source
        .lines()
        .map(|line| {
            obj(
                "a5de0b0b-0000-0000-0000-000000000000",
                vec![("Text", text(line))],
            )
        })
        .collect();
    obj(
        "f3878285-0000-0000-0000-000000000000",
        vec![("TextLines", V::List(lines))],
    )
}

pub(crate) fn interface(declaration: &str) -> V {
    obj(
        "a9ed5b7e-0000-0000-0000-000000000000",
        vec![("TextDocument", document(declaration))],
    )
}

/// A POU, method or action object with a structured text body.
pub(crate) fn code(declaration: &str, body: &str) -> V {
    obj(
        POU,
        vec![
            ("Interface", interface(declaration)),
            (
                "Implementation",
                obj(TEXT_EDITOR, vec![("TextDocument", document(body))]),
            ),
        ],
    )
}

/// The small project most tests read: a device with an application that
/// holds a program, a function block with a method, a variable list, an
/// enumeration, a task and a library manager.
pub(crate) fn sample() -> Builder {
    let mut b = Builder::default();
    let device = b.add(NO_PARENT, "Controller", DEVICE, obj(DEVICE, vec![]));
    let app = b.add(
        &device,
        "Application",
        APPLICATION,
        obj(APPLICATION, vec![]),
    );
    b.add(
        &app,
        "PLC_PRG",
        POU,
        code(
            "PROGRAM PLC_PRG\nVAR\n\tcount : INT;\nEND_VAR",
            "count := count + 1;\nfbMotor();",
        ),
    );
    let motor = b.add(
        &app,
        "FB_Motor",
        POU,
        code(
            "FUNCTION_BLOCK FB_Motor\nVAR_INPUT\n\trun : BOOL;\nEND_VAR",
            "IF run THEN\n\t;\nEND_IF",
        ),
    );
    b.add(
        &motor,
        "Start",
        METHOD,
        code("METHOD Start : BOOL", "Start := TRUE;"),
    );
    b.add(
        &app,
        "GVL",
        GVL,
        obj(
            GVL,
            vec![(
                "Interface",
                interface("VAR_GLOBAL\n\tlimit : REAL := 2.5;\nEND_VAR"),
            )],
        ),
    );
    b.add(
        &app,
        "E_Mode",
        DUT,
        obj(
            DUT,
            vec![(
                "Interface",
                interface("TYPE E_Mode :\n(\n\tIdle := 0,\n\tRun\n);\nEND_TYPE"),
            )],
        ),
    );
    b.add(
        &app,
        "MainTask",
        TASK,
        obj(
            TASK,
            vec![
                ("Kindoftask", named("Cyclic")),
                ("Priority", text("1")),
                (
                    "Interval",
                    obj(
                        "11111111-0000-0000-0000-000000000000",
                        vec![("Time", text("t#20ms"))],
                    ),
                ),
                (
                    "PouList",
                    V::List(vec![obj(
                        "22222222-0000-0000-0000-000000000000",
                        vec![("Name", text("PLC_PRG"))],
                    )]),
                ),
            ],
        ),
    );
    b.add(
        &app,
        "Library Manager",
        LIBRARIES,
        obj(
            LIBRARIES,
            vec![(
                "Items",
                V::List(vec![obj(
                    "33333333-0000-0000-0000-000000000000",
                    vec![
                        ("PlaceholderName", text("Standard")),
                        ("DefaultResolution", text("Standard, * (System)")),
                    ],
                )]),
            )],
        ),
    );
    b
}
