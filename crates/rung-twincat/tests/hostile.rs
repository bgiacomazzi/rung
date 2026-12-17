//! Damaged and hostile input: an error or a project with diagnostics, never
//! a panic, a hang or unbounded work.

mod common;
use common::*;
use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{RoutineBody, Severity};
use rung_twincat::TwincatReader;

#[test]
fn damaged_files_are_errors() {
    let cases: [(&str, &[u8]); 9] = [
        ("empty.TcPOU", b""),
        ("text.TcPOU", b"this is not XML"),
        (
            "cut.TcPOU",
            b"<TcPlcObject Version=\"1.1.0.1\"><POU Name=\"A\"><Declaration><![CDATA[PROGRAM",
        ),
        (
            "latin1.TcPOU",
            b"<TcPlcObject><POU Name=\"\xe9\"/></TcPlcObject>",
        ),
        ("other.TcPOU", b"<SomethingElse/>"),
        ("nothing.TcPOU", b"<TcPlcObject Version=\"1.1.0.1\"/>"),
        (
            "unnamed.TcPOU",
            b"<TcPlcObject><POU><Declaration>PROGRAM X</Declaration></POU></TcPlcObject>",
        ),
        (
            "vis.TcVis",
            b"<TcPlcObject><Visu Name=\"V\"/></TcPlcObject>",
        ),
        ("odd-utf16.TcPOU", b"\xff\xfe<\x00T\x00c"),
    ];
    for (name, bytes) in cases {
        match read_bytes(name, bytes) {
            Err(ReadError::Malformed { .. } | ReadError::Unsupported { .. }) => {}
            other => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn doctype_and_entities_are_refused() {
    let external = b"<?xml version=\"1.0\"?><!DOCTYPE TcPlcObject [<!ENTITY x SYSTEM \"file:///etc/passwd\">]>\
        <TcPlcObject><POU Name=\"A\"><Declaration>&x;</Declaration></POU></TcPlcObject>";
    let laughs = b"<!DOCTYPE a [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">]><TcPlcObject><POU Name=\"A\"><Declaration>&b;</Declaration></POU></TcPlcObject>";
    for bytes in [&external[..], &laughs[..]] {
        assert!(matches!(
            read_bytes("A.TcPOU", bytes),
            Err(ReadError::Refused { .. })
        ));
    }
}

#[test]
fn size_and_depth_limits() {
    let small = ReadOptions {
        max_file_bytes: 64,
        ..ReadOptions::default()
    };
    let bytes = bytes_of("handwritten/twincat_minimal/MAIN.TcPOU");
    let result = TwincatReader.read(
        &Source::File {
            name: "MAIN.TcPOU",
            bytes: &bytes,
        },
        &small,
    );
    assert!(
        matches!(result, Err(ReadError::TooLarge { .. })),
        "{result:?}"
    );

    let mut deep = String::from("<TcPlcObject><POU Name=\"A\"><Implementation><SFC>");
    deep.push_str(&"<o>".repeat(5000));
    deep.push_str(&"</o>".repeat(5000));
    deep.push_str("</SFC></Implementation></POU></TcPlcObject>");
    assert!(matches!(
        read_bytes("A.TcPOU", deep.as_bytes()),
        Err(ReadError::Refused { .. })
    ));
}

#[test]
fn the_malformed_files_are_answered() {
    // 600 nested branches, never closed.
    let project = read_fixture("malformed/ladder_bad_json.TcPOU");
    assert!(matches!(
        routine(&project, "Bad", "Bad").body,
        RoutineBody::Opaque(_)
    ));
    assert_eq!(codes(&project), vec!["unreadable-ladder"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Error);
    assert!(read_bytes("empty.TcPOU", &bytes_of("malformed/empty.TcPOU")).is_err());

    // Every other file in the shared folder, whatever format it claims.
    let folder = fixtures().join("malformed");
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        let source = Source::File {
            name,
            bytes: &bytes,
        };
        let _ = TwincatReader.sniff(&source);
        let _ = TwincatReader.read(&source, &ReadOptions::default());
    }
}

#[test]
fn deeply_nested_json_closed_properly_is_also_answered() {
    let mut json = String::new();
    for _ in 0..300 {
        json.push_str(
            "{\"$type\":\"Sequence\",\"Elements\":[{\"$type\":\"ParallelClosed\",\"Branches\":[",
        );
    }
    json.push_str("{\"$type\":\"Sequence\"}");
    for _ in 0..300 {
        json.push_str("]}]}");
    }
    let network = format!("{{\"$type\":\"Network\",\"Sequence\":{json}}}");
    let project = read_bytes("P.TcPOU", pou("P", &ladder_body(&network)).as_bytes()).unwrap();
    assert_eq!(codes(&project), vec!["unreadable-ladder"]);
}

#[test]
fn control_characters_and_markup_in_names_are_data() {
    // U+009B is the one-character form of ESC [ and is allowed in XML 1.0.
    let name = "A&#155;31m&lt;script&gt;\u{202e}";
    let file = format!(
        "<TcPlcObject Version=\"9.9\"><POU Name=\"{name}\"><Declaration>PROGRAM A</Declaration>\
         <Implementation><Mystery/></Implementation></POU></TcPlcObject>"
    );
    let project = read_bytes("A.TcPOU", file.as_bytes()).unwrap();
    assert_eq!(
        project.controller.programs[0].name,
        "A\u{9b}31m<script>\u{202e}"
    );
    // Kept verbatim in the model; printers sanitise. The version is flagged.
    assert_eq!(codes(&project), vec!["untested-version", "opaque-body"]);
    let _ = project.canonical_text();
}

/// A small deterministic generator, so the test needs no dependency.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

#[test]
fn truncated_and_mutated_files_never_panic() {
    let reader = TwincatReader;
    let options = ReadOptions::default();
    let fixtures = [
        "handwritten/twincat_minimal/MAIN.TcPOU",
        "handwritten/twincat_minimal/MotorLadder.TcPOU",
        "handwritten/twincat_minimal/StopInverted_NWL.TcPOU",
        "third_party/twincat/toast/POU_1.TcPOU",
        "third_party/twincat/multi-plc-agent/MAIN.TcPOU",
        "third_party/twincat/tcunit/PlcTask.TcTTO",
        "third_party/twincat/tcunit/TcUnit/TcUnit/TcUnit.plcproj",
        "third_party/twincat/tcunit/TcUnit/TcUnit.tsproj",
    ];
    let mut random = Lcg(0x5eed);
    let replacements: [&[u8]; 10] = [
        b"<", b">", b"\"", b"{", b"}", b"[", b"\x00", b"\xff", b"]]>", b"&",
    ];
    let mut read = 0usize;
    for fixture in fixtures {
        let original = bytes_of(fixture);
        let name = fixture.rsplit('/').next().unwrap();
        let step = (original.len() / 150).max(1);
        for cut in (0..original.len()).step_by(step) {
            let source = Source::File {
                name,
                bytes: &original[..cut],
            };
            let _ = reader.sniff(&source);
            let _ = reader.read(&source, &options);
            read += 1;
        }
        for _ in 0..250 {
            let mut bytes = original.clone();
            for _ in 0..=(random.next() % 3) {
                let at = (random.next() as usize) % bytes.len();
                let with = replacements[(random.next() as usize) % replacements.len()];
                match random.next() % 3 {
                    0 => {
                        bytes.splice(at..at, with.iter().copied());
                    }
                    1 => {
                        let end = (at + 1 + (random.next() as usize) % 40).min(bytes.len());
                        bytes.drain(at..end);
                    }
                    _ => bytes[at] = with[0],
                }
                if bytes.is_empty() {
                    break;
                }
            }
            let source = Source::File {
                name,
                bytes: &bytes,
            };
            let _ = reader.sniff(&source);
            if let Ok(project) = reader.read(&source, &options) {
                // Whatever was read must also survive being written out.
                let _ = project.canonical_text();
            }
            read += 1;
        }
    }
    assert!(read > 2000);
}

#[test]
fn sniff_never_reads_past_the_head() {
    let mut bytes = vec![b' '; 5000];
    bytes.extend_from_slice(b"<TcPlcObject>");
    assert_eq!(
        TwincatReader.sniff(&Source::File {
            name: "late.xml",
            bytes: &bytes
        }),
        Sniff::No
    );
}

/// A chart body of `leaves` elements below 120 levels: a few bytes each in
/// the file, a line of 240 spaces each when the body is kept as text.
fn deep_chart(name: &str, leaves: usize) -> Vec<u8> {
    format!(
        "<TcPlcObject Version=\"1.1.0.1\"><POU Name=\"{name}\"><Declaration><![CDATA[PROGRAM {name}]]></Declaration><Implementation><CFC>{}{}{}</CFC></Implementation></POU></TcPlcObject>",
        "<a>".repeat(116),
        "<b/>".repeat(leaves),
        "</a>".repeat(116)
    )
    .into_bytes()
}

#[test]
fn a_deeply_nested_body_is_refused_before_it_is_kept_as_text() {
    // 400 kB of file whose text form would be 24 MB.
    let bytes = deep_chart("A", 100_000);
    let options = ReadOptions {
        max_expanded_bytes: 8 * 1024 * 1024,
        ..ReadOptions::default()
    };
    let source = Source::File {
        name: "A.TcPOU",
        bytes: &bytes,
    };
    assert!(matches!(
        TwincatReader.read(&source, &options),
        Err(ReadError::TooLarge { .. })
    ));
    // With room for it, it is read and kept as text.
    let project = TwincatReader
        .read(&source, &ReadOptions::default())
        .unwrap();
    assert!(matches!(
        project.controller.programs[0].routines[0].body,
        RoutineBody::Opaque(_)
    ));
    // The files of a folder share the room: the second one is one too many.
    let files = vec![
        ("A.TcPOU".to_string(), deep_chart("A", 20_000)),
        ("B.TcPOU".to_string(), deep_chart("B", 20_000)),
    ];
    let folder = Source::Files {
        name: "P",
        files: &files,
    };
    assert!(matches!(
        TwincatReader.read(&folder, &options),
        Err(ReadError::TooLarge { .. })
    ));
    assert!(TwincatReader
        .read(
            &Source::Files {
                name: "P",
                files: &files[..1]
            },
            &options
        )
        .is_ok());
}
