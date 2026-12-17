//! Rung's own JSON: the neutral model as written by `rung open --json`.
//!
//! Reading it back makes the model a file format of its own: a project can be
//! saved once and compared later without the vendor file, and tests can build
//! a project by hand.

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{Project, MODEL_VERSION};

const NAME: &str = "Rung JSON";

/// Reader for the model's own JSON form.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonReader;

impl Reader for JsonReader {
    fn id(&self) -> &'static str {
        "rung-json"
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["json"]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        let head = source.head(4096);
        let head = head.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(head);
        let text = String::from_utf8_lossy(head);
        if text.trim_start().starts_with('{') && text.contains("\"model_version\"") {
            Sniff::Yes
        } else {
            Sniff::No
        }
    }

    fn read(&self, source: &Source<'_>, _options: &ReadOptions) -> Result<Project, ReadError> {
        let bytes = source
            .bytes()
            .ok_or_else(|| ReadError::unsupported(NAME, "a folder is not a Rung JSON file"))?;
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        let value: serde_json::Value = serde_json::from_slice(bytes)
            .map_err(|error| ReadError::malformed(NAME, error.to_string()))?;
        // `rung open --json` wraps the model in an envelope; accept both.
        let model = match value {
            serde_json::Value::Object(mut fields)
                if fields
                    .get("project")
                    .is_some_and(serde_json::Value::is_object) =>
            {
                fields.remove("project").unwrap_or_default()
            }
            whole => whole,
        };
        let project: Project = serde_json::from_value(model)
            .map_err(|error| ReadError::malformed(NAME, error.to_string()))?;
        if project.model_version > MODEL_VERSION {
            return Err(ReadError::unsupported(
                NAME,
                format!(
                    "the file uses model version {} and this build reads up to {}",
                    project.model_version, MODEL_VERSION
                ),
            ));
        }
        // serde_json refuses JSON nested more than 128 levels deep, which
        // keeps parsing off the stack limit and is already below what the
        // model allows of ladder and of members. The model's own limits are
        // applied to every project where the registry hands it on.
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::{
        Convention, Instruction, Node, Program, Routine, Rung, SourceFormat, Tag, MAX_NODE_DEPTH,
        MAX_TAG_DEPTH,
    };

    fn sample() -> Project {
        let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
        project.controller.name = "Demo".into();
        let mut program = Program::new("Main");
        program.routines.push(Routine::ladder(
            "R",
            vec![Rung::ladder(
                0,
                Node::series(vec![
                    Instruction::new("XIC").operand("a").into(),
                    Instruction::new("OTE").operand("b").into(),
                ]),
            )],
        ));
        project.controller.programs.push(program);
        project
    }

    #[test]
    fn round_trip_through_the_registry() {
        let project = sample();
        let json = serde_json::to_vec(&project).unwrap();
        let back = crate::read_bytes("demo.rung.json", &json, &ReadOptions::default()).unwrap();
        assert_eq!(back.fingerprint(), project.fingerprint());
        assert_eq!(back.source.reader, "test");
        assert_eq!(back.source.file_name.as_deref(), Some("demo.rung.json"));
    }

    #[test]
    fn the_cli_envelope_is_accepted() {
        let project = sample();
        let envelope = serde_json::json!({ "version": 1, "command": "open", "project": project });
        // The envelope has no top-level model_version, so the reader is asked directly.
        let bytes = serde_json::to_vec(&envelope).unwrap();
        let back = JsonReader
            .read(
                &Source::File {
                    name: "x.json",
                    bytes: &bytes,
                },
                &ReadOptions::default(),
            )
            .unwrap();
        assert_eq!(back.fingerprint(), project.fingerprint());
    }

    #[test]
    fn hostile_json_is_an_error() {
        let options = ReadOptions::default();
        let read = |text: &str| {
            JsonReader.read(
                &Source::File {
                    name: "x.json",
                    bytes: text.as_bytes(),
                },
                &options,
            )
        };
        assert!(matches!(
            read("{\"model_version\": 1"),
            Err(ReadError::Malformed { .. })
        ));
        assert!(matches!(
            read("{\"model_version\": \"one\"}"),
            Err(ReadError::Malformed { .. })
        ));
        assert!(matches!(
            read("{\"model_version\": 999}"),
            Err(ReadError::Unsupported { .. })
        ));
        assert!(matches!(read("[1,2,3]"), Err(ReadError::Malformed { .. })));
        // Far deeper than any stack-friendly parser should follow.
        let deep = format!(
            "{{\"model_version\":1,\"x\":{}{}}}",
            "[".repeat(100_000),
            "]".repeat(100_000)
        );
        assert!(matches!(read(&deep), Err(ReadError::Malformed { .. })));
    }

    #[test]
    fn ladder_nesting_is_capped() {
        let nested = |levels: usize| {
            let mut node = Node::Instruction(Instruction::new("NOP"));
            for _ in 1..levels {
                node = Node::Parallel(vec![node]);
            }
            let mut project = sample();
            project.controller.programs[0].routines[0] =
                Routine::ladder("R", vec![Rung::ladder(0, node)]);
            project
        };
        // 40 levels is fine.
        let json = serde_json::to_vec(&nested(40)).unwrap();
        assert!(crate::read_bytes("a.json", &json, &ReadOptions::default()).is_ok());
        // A project deeper than the model allows is not handed on, from any reader.
        let deep = nested(MAX_NODE_DEPTH + 1);
        assert!(matches!(
            crate::admitted(deep, NAME),
            Err(ReadError::Refused { .. })
        ));
    }

    /// `{"model_version":1,"controller":{"tags":[ a tag `depth` levels deep ]}}`, written as text.
    fn nested_tag_json(depth: usize) -> String {
        let open = "{\"name\":\"s\",\"members\":[".repeat(depth - 1);
        let close = "]}".repeat(depth - 1);
        format!("{{\"model_version\":1,\"controller\":{{\"tags\":[{open}{{\"name\":\"leaf\"}}{close}]}}}}")
    }

    #[test]
    fn member_nesting_is_capped() {
        let read = |depth: usize| {
            crate::read_bytes(
                "a.json",
                nested_tag_json(depth).as_bytes(),
                &ReadOptions::default(),
            )
        };
        // Shallow nesting reads, and what reads can be fingerprinted.
        let project = read(20).unwrap();
        assert!(project.controller.tags[0].within_depth(20));
        assert_eq!(project.fingerprint().to_string().len(), 64);
        // The JSON parser's own limit of 128 levels stops members before the
        // model's limit does: nothing deeper than the model allows is built.
        for depth in [MAX_TAG_DEPTH + 1, 1_000, 200_000] {
            assert!(
                matches!(read(depth), Err(ReadError::Malformed { .. })),
                "{depth} levels"
            );
        }
        // The deepest the parser lets through is within the model's limit.
        let deepest = (1..=MAX_TAG_DEPTH + 1)
            .rev()
            .find(|depth| read(*depth).is_ok())
            .unwrap();
        assert!(deepest <= MAX_TAG_DEPTH, "{deepest}");
        assert_eq!(read(deepest).unwrap().fingerprint().to_string().len(), 64);

        // The registry's own check, for a project that did not come through JSON.
        let mut tag = Tag::new("leaf", "BOOL");
        for _ in 0..MAX_TAG_DEPTH {
            let mut outer = Tag::new("s", "Struct");
            outer.members.push(tag);
            tag = outer;
        }
        let mut project = sample();
        project.controller.tags.push(tag);
        assert!(matches!(
            crate::admitted(project, NAME),
            Err(ReadError::Refused { .. })
        ));
    }
}
