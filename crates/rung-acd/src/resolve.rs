//! Turning object references in stored text back into names.
//!
//! Logic text does not hold tag names. It holds `@hhhhhhhh@`, the object id
//! of the `Comps.Dat` record whose name is the tag (or member, routine,
//! program), and `&hhhhhhhh:` for a module at the start of a module tag.

use crate::comps::{Comp, Comps};

/// Text with its references replaced, and how many could not be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub(crate) text: String,
    /// References to ids that are not in the file. They stay as written.
    pub(crate) unresolved: usize,
}

/// Replaces every `@id@` and `&id:` in `text` with the name of that object.
/// `None` when the text with its names written is longer than `room` bytes:
/// a reference of three bytes can stand for a name of a hundred times that.
///
/// `home` is the program (or Add-On Instruction) the text belongs to. A tag
/// of another program is stored as its bare id; Studio writes it
/// `\Program.Tag`, and so does this.
pub(crate) fn resolve_in(
    text: &str,
    comps: &Comps,
    home: Option<u32>,
    room: u64,
) -> Option<Resolved> {
    let fits = |out: &String| out.len() as u64 <= room;
    let mut out = String::with_capacity(text.len());
    let mut unresolved = 0usize;
    let mut rest = text;
    while let Some(at) = rest.find(['@', '&']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let module = from.starts_with('&');
        let body = from.get(1..).unwrap_or("");
        let digits = body.bytes().take_while(u8::is_ascii_hexdigit).count();
        let closer = if module { ':' } else { '@' };
        let well_formed = if module {
            digits == 8
        } else {
            (1..=8).contains(&digits)
        };
        let closed = body
            .get(digits..)
            .is_some_and(|after| after.starts_with(closer));
        if !(well_formed && closed) {
            // Not a reference: an ordinary character of the logic.
            out.push_str(from.get(..1).unwrap_or(""));
            rest = body;
            continue;
        }
        let id = body
            .get(..digits)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok());
        match id.and_then(|id| comps.name(id)) {
            Some(name) => {
                let foreign = id
                    .filter(|_| !module && !out.ends_with('.'))
                    .and_then(|id| program_of_tag(comps, id))
                    .filter(|program| home.is_some_and(|home| home != program.id));
                if let Some(program) = foreign {
                    out.push('\\');
                    out.push_str(&program.name);
                    out.push('.');
                }
                push_name(&mut out, name, comps);
                if module {
                    out.push(':');
                }
            }
            None => {
                unresolved += 1;
                out.push_str(from.get(..digits + 2).unwrap_or(""));
            }
        }
        rest = body.get(digits + 1..).unwrap_or("");
        if !fits(&out) {
            return None;
        }
    }
    out.push_str(rest);
    fits(&out).then_some(Resolved {
        text: out,
        unresolved,
    })
}

/// The program a tag belongs to: the owner of the tag collection it is in,
/// when that owner is itself in the program collection. `None` for a
/// controller tag, an Add-On Instruction's tag, a type member, a routine.
fn program_of_tag(comps: &Comps, id: u32) -> Option<&Comp> {
    let collection = comps.get(comps.get(id)?.parent)?;
    if collection.name != "RxTagCollection" {
        return None;
    }
    let owner = comps.get(collection.parent)?;
    let above = comps.get(owner.parent)?;
    (above.name == "RxProgramCollection").then_some(owner)
}

/// Prefix of the hidden tag that stands for a module where an instruction
/// names one.
const MODULE_MAP: &str = "__Map:";

/// The object ids `text` refers to with `@id@`, in order of appearance.
pub(crate) fn references(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        let body = rest.get(at + 1..).unwrap_or("");
        let digits = body.bytes().take_while(u8::is_ascii_hexdigit).count();
        let closed = body
            .get(digits..)
            .is_some_and(|after| after.starts_with('@'));
        if (1..=8).contains(&digits) && closed {
            if let Some(id) = body
                .get(..digits)
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            {
                out.push(id);
            }
            rest = body.get(digits + 1..).unwrap_or("");
        } else {
            rest = body;
        }
    }
    out
}

/// Appends an object's name. A module tag is itself named by reference,
/// `&hhhhhhhh:3:I` for `FlexIO:3:I`, so that prefix is looked up once more.
fn push_name(out: &mut String, name: &str, comps: &Comps) {
    // `GSV(Module,@id@,...)` points at a hidden tag `__Map:Drive1` that
    // stands for the module; Studio writes the module's name alone.
    let name = name.strip_prefix(MODULE_MAP).unwrap_or(name);
    let module = name
        .strip_prefix('&')
        .and_then(|rest| rest.split_once(':'))
        .filter(|(hex, _)| hex.len() == 8)
        .and_then(|(hex, rest)| Some((comps.name(u32::from_str_radix(hex, 16).ok()?)?, rest)));
    match module {
        Some((module, rest)) => {
            out.push_str(module);
            out.push(':');
            out.push_str(rest);
        }
        None => out.push_str(name),
    }
}

#[cfg(test)]
mod tests {
    use super::{Comps, Resolved};
    use crate::comps::testing::fafa;
    use crate::comps::RECORD_OBJECT;
    use crate::dat::testing::dat;
    use crate::dat::MAGIC_FAFA;

    fn resolve(text: &str, comps: &Comps) -> Resolved {
        resolve_in(text, comps, None)
    }

    fn resolve_in(text: &str, comps: &Comps, home: Option<u32>) -> Resolved {
        super::resolve_in(text, comps, home, u64::MAX).unwrap()
    }

    fn comps() -> Comps {
        Comps::parse(dat(&[
            (
                MAGIC_FAFA,
                fafa(0xbb59_3e67, 0, "Start_PB", RECORD_OBJECT, &[]),
            ),
            (
                MAGIC_FAFA,
                fafa(0x0000_002a, 0, "Motor", RECORD_OBJECT, &[]),
            ),
            (
                MAGIC_FAFA,
                fafa(0x1c1f_c9b2, 0, "FlexIO", RECORD_OBJECT, &[]),
            ),
        ]))
    }

    #[test]
    fn a_module_tag_named_by_reference_is_looked_up_again() {
        let c = Comps::parse(dat(&[
            (
                MAGIC_FAFA,
                fafa(0xe376_0581, 0, "FlexIO", RECORD_OBJECT, &[]),
            ),
            (
                MAGIC_FAFA,
                fafa(0x2ca0_c13f, 0, "&e3760581:3:I", RECORD_OBJECT, &[]),
            ),
            (
                MAGIC_FAFA,
                fafa(0x0000_0007, 0, "&00000009:3:I", RECORD_OBJECT, &[]),
            ),
        ]));
        assert_eq!(
            resolve("XIC(@2ca0c13f@.Pt01.Data)", &c).text,
            "XIC(FlexIO:3:I.Pt01.Data)"
        );
        // A module that is not in the file leaves the name as stored.
        assert_eq!(resolve("XIC(@7@.Pt01)", &c).text, "XIC(&00000009:3:I.Pt01)");
    }

    #[test]
    fn a_tag_of_another_program_is_written_with_its_program() {
        let object = |id, parent, name| (MAGIC_FAFA, fafa(id, parent, name, RECORD_OBJECT, &[]));
        let node = |id, parent, name| (MAGIC_FAFA, fafa(id, parent, name, 0, &[]));
        let c = Comps::parse(dat(&[
            object(1, 0, "Controller"),
            node(2, 1, "RxProgramCollection"),
            node(3, 1, "RxTagCollection"),
            object(4, 3, "Global"),
            object(10, 2, "Main"),
            node(11, 10, "RxTagCollection"),
            object(12, 11, "Fault"),
            object(20, 2, "Hmi"),
            node(21, 20, "RxTagCollection"),
            object(22, 21, "Level"),
            object(30, 0, "Active"),
        ]));
        let text = "XIC(@c@.@1e@)XIC(@16@)OTE(@4@)";
        // Read from Hmi, the tag of Main carries its program; Hmi's own does not.
        assert_eq!(
            resolve_in(text, &c, Some(20)).text,
            "XIC(\\Main.Fault.Active)XIC(Level)OTE(Global)"
        );
        assert_eq!(
            resolve_in(text, &c, Some(10)).text,
            "XIC(Fault.Active)XIC(\\Hmi.Level)OTE(Global)"
        );
        // With no home given, names only.
        assert_eq!(
            resolve(text, &c).text,
            "XIC(Fault.Active)XIC(Level)OTE(Global)"
        );
    }

    #[test]
    fn a_module_named_through_its_map_tag_is_written_by_name() {
        let c = Comps::parse(dat(&[(
            MAGIC_FAFA,
            fafa(0x51, 0, "__Map:Drive1", RECORD_OBJECT, &[]),
        )]));
        assert_eq!(
            resolve("GSV(Module,@51@,EntryStatus,x)", &c).text,
            "GSV(Module,Drive1,EntryStatus,x)"
        );
    }

    #[test]
    fn references_become_names() {
        let c = comps();
        let r = resolve("XIC(@bb593e67@.0)OTE(@2a@.Run);", &c);
        assert_eq!(r.text, "XIC(Start_PB.0)OTE(Motor.Run);");
        assert_eq!(r.unresolved, 0);
        let r = resolve("XIC(&1c1fc9b2:3:I.Pt01.Data)", &c);
        assert_eq!(r.text, "XIC(FlexIO:3:I.Pt01.Data)");
    }

    #[test]
    fn unknown_ids_stay_and_are_counted() {
        let r = resolve("XIC(@deadbeef@)OTE(&deadbeef:1:O)", &comps());
        assert_eq!(r.text, "XIC(@deadbeef@)OTE(&deadbeef:1:O)");
        assert_eq!(r.unresolved, 2);
    }

    #[test]
    fn things_that_only_look_like_references_are_left_alone() {
        let c = comps();
        for text in [
            "a & b",
            "x @ y",
            "@@",
            "@123456789@",
            "&12:",
            "@xyz@",
            "CMP(a&b)",
            "@",
            "&",
            "é@2a",
        ] {
            let r = resolve(text, &c);
            assert_eq!(r.text, text, "{text}");
            assert_eq!(r.unresolved, 0, "{text}");
        }
        assert_eq!(resolve("@2a@@2a@", &c).text, "MotorMotor");
    }

    #[test]
    fn text_that_grows_past_its_room_is_given_up() {
        let c = Comps::parse(dat(&[(
            MAGIC_FAFA,
            fafa(1, 0, &"N".repeat(60), RECORD_OBJECT, &[]),
        )]));
        // 30 kB of references that stand for 600 kB of names.
        let text = "@1@".repeat(10_000);
        assert_eq!(super::resolve_in(&text, &c, None, 100_000), None);
        assert_eq!(
            super::resolve_in(&text, &c, None, 600_000).map(|r| r.text.len()),
            Some(600_000)
        );
    }
}
