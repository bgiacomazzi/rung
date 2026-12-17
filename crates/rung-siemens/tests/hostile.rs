//! Damaged and hostile input: the reader answers with a project or an error,
//! never a panic, and stays inside its limits.

use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_siemens::SiemensReader;
use std::path::{Path, PathBuf};

fn shared_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn own_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Reads and, when a project comes back, walks everything a caller would.
fn exercise(name: &str, bytes: &[u8]) {
    let source = Source::File { name, bytes };
    let _ = SiemensReader.sniff(&source);
    if let Ok(project) = SiemensReader.read(&source, &ReadOptions::default()) {
        let _ = project.fingerprint();
        let _ = project.canonical_text();
    }
}

/// A small repeatable number stream, so a failure can be reproduced.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }
}

fn samples() -> Vec<(String, Vec<u8>)> {
    let shared = shared_fixtures();
    let own = own_fixtures();
    let paths = [
        shared.join("handwritten/siemens_minimal/FC_MotorStart.xml"),
        shared.join("handwritten/siemens_minimal/FB_Latch.scl"),
        shared.join("malformed/simaticml_dangling_wire.xml"),
        shared.join("third_party/siemens/practicalseries/CON100/Program blocks/18 Std_Subroutines/100 Timing/FC18151_StdSubTimeEventRTC.xml"),
        shared.join("third_party/siemens/practicalseries/CON100/PLC data types/UT01000_St_SysRevision.xml"),
        shared.join("third_party/siemens/practicalseries/CON100/PLC tags/Default tag table.xml"),
        own.join("sd_minimal/PLC_1/FB_Valve.s7dcl"),
        own.join("source_minimal/Blocks.scl"),
        own.join("source_minimal/OldStyle.awl"),
    ];
    paths
        .iter()
        .map(|path| {
            let bytes =
                std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            (
                path.file_name().unwrap().to_str().unwrap().to_string(),
                bytes,
            )
        })
        .collect()
}

#[test]
fn every_truncation_point_is_survived() {
    for (name, bytes) in samples() {
        // Every cut for the first part, then a spread over the rest.
        let step = (bytes.len() / 400).max(1);
        let cuts = (0..bytes.len().min(600)).chain((600..bytes.len()).step_by(step));
        for cut in cuts {
            exercise(&name, &bytes[..cut]);
        }
    }
}

#[test]
fn flipped_swapped_and_removed_bytes_are_survived() {
    let mut stream = Stream(0x5eed_1234_abcd_ef01);
    for (name, bytes) in samples() {
        for _ in 0..300 {
            let mut damaged = bytes.clone();
            match stream.below(4) {
                0 => {
                    let at = stream.below(damaged.len());
                    damaged[at] ^= 1 << stream.below(8);
                }
                1 => {
                    let (a, b) = (stream.below(damaged.len()), stream.below(damaged.len()));
                    damaged.swap(a, b);
                }
                2 => {
                    let from = stream.below(damaged.len());
                    let to = (from + stream.below(200)).min(damaged.len());
                    damaged.drain(from..to);
                }
                _ => {
                    // Repeat a piece somewhere else: doubled elements, doubled wires.
                    let from = stream.below(damaged.len());
                    let to = (from + stream.below(400)).min(damaged.len());
                    let piece = damaged[from..to].to_vec();
                    let at = stream.below(damaged.len());
                    damaged.splice(at..at, piece);
                }
            }
            exercise(&name, &damaged);
        }
    }
}

#[test]
fn every_wire_and_part_can_go_missing() {
    let text = std::fs::read_to_string(
        shared_fixtures().join("handwritten/siemens_minimal/FC_MotorStart.xml"),
    )
    .unwrap();
    for (open, close) in [
        ("<Wire ", "</Wire>"),
        ("<Access ", "</Access>"),
        ("<Part ", "</Part>"),
        ("<NameCon ", "/>"),
        ("<IdentCon ", "/>"),
    ] {
        let mut from = 0;
        while let Some(start) = text[from..].find(open).map(|at| at + from) {
            let Some(end) = text[start..].find(close).map(|at| at + start + close.len()) else {
                break;
            };
            let without = format!("{}{}", &text[..start], &text[end..]);
            exercise("FC_MotorStart.xml", without.as_bytes());
            from = start + open.len();
        }
    }
    // Every reference pointed at a part that is not there, or at itself.
    for target in ["999", "21", "0", "-1", "x", "", "99999999999999999999"] {
        let mut from = 0;
        while let Some(start) = text[from..].find("Con UId=\"").map(|at| at + from + 9) {
            let end = text[start..].find('"').unwrap() + start;
            let changed = format!("{}{target}{}", &text[..start], &text[end..]);
            exercise("FC_MotorStart.xml", changed.as_bytes());
            from = end;
        }
    }
}

fn block_with(networks: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Document><Engineering version=\"V16\" /><SW.Blocks.FC ID=\"0\"><AttributeList><Name>F</Name><ProgrammingLanguage>LAD</ProgrammingLanguage></AttributeList><ObjectList>{networks}</ObjectList></SW.Blocks.FC></Document>"
    )
}

fn network(parts: &str, wires: &str) -> String {
    format!(
        "<SW.Blocks.CompileUnit ID=\"1\"><AttributeList><NetworkSource><FlgNet xmlns=\"http://www.siemens.com/automation/Openness/SW/NetworkSource/FlgNet/v4\"><Parts>{parts}</Parts><Wires>{wires}</Wires></FlgNet></NetworkSource><ProgrammingLanguage>LAD</ProgrammingLanguage></AttributeList></SW.Blocks.CompileUnit>"
    )
}

#[test]
fn a_wire_loop_is_reported_not_followed() {
    // Two contacts feeding each other, with the rail joining in.
    let parts = "<Part Name=\"Contact\" UId=\"1\" /><Part Name=\"Contact\" UId=\"2\" /><Part Name=\"O\" UId=\"3\"><TemplateValue Name=\"Card\" Type=\"Cardinality\">2</TemplateValue></Part>";
    let wires = "<Wire UId=\"10\"><Powerrail /><NameCon UId=\"3\" Name=\"in1\" /></Wire>\
        <Wire UId=\"11\"><NameCon UId=\"3\" Name=\"out\" /><NameCon UId=\"1\" Name=\"in\" /></Wire>\
        <Wire UId=\"12\"><NameCon UId=\"1\" Name=\"out\" /><NameCon UId=\"2\" Name=\"in\" /></Wire>\
        <Wire UId=\"13\"><NameCon UId=\"2\" Name=\"out\" /><NameCon UId=\"3\" Name=\"in2\" /></Wire>";
    let project = SiemensReader
        .read(
            &Source::File {
                name: "loop.xml",
                bytes: block_with(&network(parts, wires)).as_bytes(),
            },
            &ReadOptions::default(),
        )
        .unwrap();
    let codes: Vec<&str> = project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(codes, vec!["malformed-network"]);
    assert!(project.controller.programs[0].routines[0].rungs()[0]
        .logic()
        .is_none());
}

#[test]
fn a_very_long_and_a_very_wide_network_stay_within_bounds() {
    // A chain far longer than a tree may be deep, and a join far wider.
    for count in [200usize, 5000] {
        let mut parts = String::new();
        let mut wires = String::from(
            "<Wire UId=\"900001\"><Powerrail /><NameCon UId=\"1\" Name=\"in\" /></Wire>",
        );
        for index in 1..=count {
            parts.push_str(&format!("<Part Name=\"Contact\" UId=\"{index}\" />"));
            if index < count {
                wires.push_str(&format!(
                    "<Wire UId=\"{}\"><NameCon UId=\"{index}\" Name=\"out\" /><NameCon UId=\"{}\" Name=\"in\" /></Wire>",
                    900_001 + index,
                    index + 1
                ));
            }
        }
        exercise("long.xml", block_with(&network(&parts, &wires)).as_bytes());

        let mut parts = format!("<Part Name=\"O\" UId=\"800000\"><TemplateValue Name=\"Card\" Type=\"Cardinality\">{count}</TemplateValue></Part>");
        let mut wires = String::from("<Wire UId=\"900000\"><Powerrail />");
        for index in 1..=count {
            parts.push_str(&format!("<Part Name=\"Contact\" UId=\"{index}\" />"));
            wires.push_str(&format!("<NameCon UId=\"{index}\" Name=\"in\" />"));
        }
        wires.push_str("</Wire>");
        for index in 1..=count {
            wires.push_str(&format!(
                "<Wire UId=\"{}\"><NameCon UId=\"{index}\" Name=\"out\" /><NameCon UId=\"800000\" Name=\"in{index}\" /></Wire>",
                900_000 + index
            ));
        }
        exercise("wide.xml", block_with(&network(&parts, &wires)).as_bytes());
    }
}

#[test]
fn nested_joins_deeper_than_a_tree_may_be_are_kept_opaque() {
    // Each level: a contact in parallel with the level inside it.
    let levels = 120u32;
    let mut parts = String::new();
    let mut wires = String::new();
    // Level k has contact k and join 1000 + k; the innermost is one contact.
    parts.push_str(&format!("<Part Name=\"Contact\" UId=\"{}\" />", levels + 1));
    let mut rail = String::from("<Wire UId=\"5000\"><Powerrail />");
    for level in 1..=levels + 1 {
        rail.push_str(&format!("<NameCon UId=\"{level}\" Name=\"in\" />"));
    }
    rail.push_str("</Wire>");
    wires.push_str(&rail);
    for level in 1..=levels {
        parts.push_str(&format!(
            "<Part Name=\"Contact\" UId=\"{level}\" /><Part Name=\"O\" UId=\"{}\"><TemplateValue Name=\"Card\" Type=\"Cardinality\">2</TemplateValue></Part>",
            1000 + level
        ));
        wires.push_str(&format!(
            "<Wire UId=\"{}\"><NameCon UId=\"{level}\" Name=\"out\" /><NameCon UId=\"{}\" Name=\"in1\" /></Wire>",
            6000 + level,
            1000 + level
        ));
        // The inner level's result feeds this level's second input.
        let inner = if level == levels {
            format!("<NameCon UId=\"{}\" Name=\"out\" />", levels + 1)
        } else {
            format!("<NameCon UId=\"{}\" Name=\"out\" />", 1001 + level)
        };
        wires.push_str(&format!(
            "<Wire UId=\"{}\">{inner}<NameCon UId=\"{}\" Name=\"in2\" /></Wire>",
            7000 + level,
            1000 + level
        ));
    }
    let xml = block_with(&network(&parts, &wires));
    let project = SiemensReader
        .read(
            &Source::File {
                name: "deep.xml",
                bytes: xml.as_bytes(),
            },
            &ReadOptions::default(),
        )
        .unwrap();
    let _ = project.fingerprint();
    let _ = project.canonical_text();
    for routine in project.routines() {
        for rung in routine.routine.rungs() {
            if let Some(node) = rung.logic() {
                assert!(
                    node.depth() <= rung_model::MAX_NODE_DEPTH,
                    "depth {}",
                    node.depth()
                );
            }
        }
    }
}

#[test]
fn deeply_nested_members_are_cut_off_with_a_note() {
    let depth = 60;
    let mut members = String::new();
    for level in 0..depth {
        members.push_str(&format!("<Member Name=\"m{level}\" Datatype=\"Struct\">"));
    }
    members.push_str(&"</Member>".repeat(depth));
    let xml = format!(
        "<Document><SW.Types.PlcStruct ID=\"0\"><AttributeList><Interface><Sections xmlns=\"http://www.siemens.com/automation/Openness/SW/Interface/v4\"><Section Name=\"None\">{members}</Section></Sections></Interface><Name>Deep</Name></AttributeList></SW.Types.PlcStruct></Document>"
    );
    let project = SiemensReader
        .read(
            &Source::File {
                name: "deep.xml",
                bytes: xml.as_bytes(),
            },
            &ReadOptions::default(),
        )
        .unwrap();
    assert!(
        project
            .diagnostics
            .iter()
            .any(|d| d.code == "members-too-deep"),
        "{:?}",
        project.diagnostics
    );
    let _ = project.fingerprint();
}

#[test]
fn entity_tricks_are_refused() {
    let doctype = b"<?xml version=\"1.0\"?><!DOCTYPE Document [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]><Document><SW.Blocks.FC ID=\"0\"><AttributeList><Name>&b;</Name></AttributeList></SW.Blocks.FC></Document>";
    assert!(matches!(
        SiemensReader.read(
            &Source::File {
                name: "x.xml",
                bytes: doctype
            },
            &ReadOptions::default()
        ),
        Err(ReadError::Refused { .. } | ReadError::Malformed { .. })
    ));
    let external = b"<?xml version=\"1.0\"?><!DOCTYPE Document [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><Document><SW.Blocks.FC ID=\"0\"><AttributeList><Name>&x;</Name></AttributeList></SW.Blocks.FC></Document>";
    assert!(SiemensReader
        .read(
            &Source::File {
                name: "x.xml",
                bytes: external
            },
            &ReadOptions::default()
        )
        .is_err());
}

#[test]
fn a_file_over_the_size_limit_is_refused() {
    let bytes =
        std::fs::read(shared_fixtures().join("handwritten/siemens_minimal/FC_MotorStart.xml"))
            .unwrap();
    let options = ReadOptions {
        max_file_bytes: 100,
        ..ReadOptions::default()
    };
    assert!(SiemensReader
        .read(
            &Source::File {
                name: "FC_MotorStart.xml",
                bytes: &bytes
            },
            &options
        )
        .is_err());
}

#[test]
fn documents_with_nothing_readable_are_errors_or_noted() {
    for (name, bytes) in [
        ("a.xml", &b"<Document></Document>"[..]),
        ("a.xml", b"<Document><SW.Blocks.FC /></Document>"),
        ("a.xml", b"<Document><SW.Blocks.FC ID=\"0\"><AttributeList /></SW.Blocks.FC></Document>"),
        ("a.xml", b"<Document><SW.Something ID=\"0\" /></Document>"),
        ("a.xml", b"<Document><SW.Blocks.FC ID=\"0\"><ObjectList><SW.Blocks.CompileUnit /></ObjectList></SW.Blocks.FC></Document>"),
        ("a.xml", b"<Document><SW.Tags.PlcTagTable ID=\"0\"><ObjectList><SW.Tags.PlcTag /></ObjectList></SW.Tags.PlcTagTable></Document>"),
        ("a.xml", b"<Document><SW.Blocks.FC"),
        ("a.xml", b"\xff\xfe<\0D\0"),
        ("a.scl", b"FUNCTION_BLOCK"),
        ("a.scl", b"FUNCTION_BLOCK \"\nVAR\nBEGIN\nEND_VAR\nEND_FUNCTION_BLOCK"),
        ("a.scl", b"TYPE \"T\"\nSTRUCT\n a : Struct\n b : Struct\n"),
        ("a.s7dcl", b"FUNCTION_BLOCK \"A\"\nNETWORK\nRUNG wire#powerrail\n"),
        ("a.s7dcl", b"{ S7_Optimized := \"TRUE\"\nFUNCTION_BLOCK \"A\"\nEND_FUNCTION_BLOCK NETWORK END_NETWORK"),
    ] {
        exercise(name, bytes);
    }
}

// ---------------------------------------------------------------------------
// Folders
// ---------------------------------------------------------------------------

/// A scratch folder under the build directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("siemens-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn motor_start() -> Vec<u8> {
    std::fs::read(shared_fixtures().join("handwritten/siemens_minimal/FC_MotorStart.xml")).unwrap()
}

#[test]
fn one_bad_file_in_a_folder_does_not_lose_the_rest() {
    let scratch = Scratch::new("badfile");
    scratch.write("PLC_1/Program blocks/FC_MotorStart.xml", &motor_start());
    scratch.write(
        "PLC_1/Program blocks/Broken.xml",
        b"<Document><SW.Blocks.FC ID=\"0\"><AttributeList><Name>Broken</Name>",
    );
    scratch.write("PLC_1/Program blocks/notes.txt", b"not a block");
    let project = SiemensReader
        .read(
            &Source::Folder { path: &scratch.0 },
            &ReadOptions::default(),
        )
        .unwrap();
    assert_eq!(project.controller.programs.len(), 1);
    let codes: Vec<&str> = project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(codes.contains(&"file-not-read"), "{codes:?}");
    assert_eq!(project.rung_count(), 2);
}

#[test]
fn folder_limits_are_kept() {
    let scratch = Scratch::new("limits");
    for index in 0..6 {
        let text = String::from_utf8(motor_start()).unwrap().replace(
            "<Name>FC_MotorStart</Name>",
            &format!("<Name>FC_{index}</Name>"),
        );
        scratch.write(&format!("PLC_1/a/b/c/FC_{index}.xml"), text.as_bytes());
    }
    let source = Source::Folder { path: &scratch.0 };
    assert_eq!(
        SiemensReader
            .read(&source, &ReadOptions::default())
            .unwrap()
            .controller
            .programs
            .len(),
        6
    );
    // Too many files, too deep a folder, too large a file, too much in total:
    // each is an error or a project with fewer blocks and a note, never a hang.
    for options in [
        ReadOptions {
            max_files: 3,
            ..ReadOptions::default()
        },
        ReadOptions {
            max_folder_depth: 2,
            ..ReadOptions::default()
        },
        ReadOptions {
            max_file_bytes: 64,
            ..ReadOptions::default()
        },
        ReadOptions {
            max_expanded_bytes: 10_000,
            ..ReadOptions::default()
        },
    ] {
        match SiemensReader.read(&source, &options) {
            Ok(project) => {
                assert!(project.controller.programs.len() < 6, "{options:?}");
                assert!(!project.diagnostics.is_empty(), "{options:?}");
            }
            Err(error) => {
                let _ = error.to_string();
            }
        }
    }
}

#[test]
fn an_empty_or_missing_folder_is_an_error() {
    let scratch = Scratch::new("empty");
    assert!(SiemensReader
        .read(
            &Source::Folder { path: &scratch.0 },
            &ReadOptions::default()
        )
        .is_err());
    let missing = scratch.0.join("nothing-here");
    assert!(SiemensReader
        .read(&Source::Folder { path: &missing }, &ReadOptions::default())
        .is_err());
    let _ = SiemensReader.sniff(&Source::Folder { path: &missing });
}

#[cfg(unix)]
#[test]
fn links_out_of_the_folder_are_not_followed() {
    let outside = Scratch::new("outside");
    outside.write("FC_MotorStart.xml", &motor_start());
    let scratch = Scratch::new("links");
    scratch.write("PLC_1/readme.txt", b"nothing");
    std::os::unix::fs::symlink(
        outside.0.join("FC_MotorStart.xml"),
        scratch.0.join("PLC_1/Linked.xml"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside.0, scratch.0.join("PLC_1/linked_folder")).unwrap();
    std::os::unix::fs::symlink(&scratch.0, scratch.0.join("PLC_1/loop")).unwrap();
    match SiemensReader.read(
        &Source::Folder { path: &scratch.0 },
        &ReadOptions::default(),
    ) {
        Ok(project) => assert!(
            project.controller.programs.is_empty(),
            "a linked file was read"
        ),
        Err(error) => {
            let _ = error.to_string();
        }
    }
}
