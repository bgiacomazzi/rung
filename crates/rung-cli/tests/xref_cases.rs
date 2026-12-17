//! `rung xref` on the hand-made files under `tests/fixtures/xref`: one test
//! for each way a name can be asked for, through each reader that has the
//! construct. The same questions are asked of projects built in code in
//! `crates/rung-xref/tests/ask.rs`.

mod support;

use serde_json::Value;
use support::{fixture, rung, sample_project, temp_dir, write_project};

fn xref(path: &str, tag: &str) -> String {
    let file = fixture(path);
    let run = rung(&["xref", file.to_str().unwrap(), tag]);
    assert_eq!(run.code, 0, "{tag}: {}{}", run.stdout, run.stderr);
    run.stdout
}

fn xref_json(path: &str, tag: &str) -> Value {
    let file = fixture(path);
    let run = rung(&["xref", file.to_str().unwrap(), tag, "--json"]);
    assert_eq!(run.code, 0, "{tag}: {}{}", run.stdout, run.stderr);
    run.json()
}

/// The lines of one section of the output, without its heading.
fn section<'a>(output: &'a str, heading: &str) -> Vec<&'a str> {
    output
        .lines()
        .skip_while(|line| *line != heading)
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(str::trim)
        .collect()
}

const SIEMENS: &str = "xref/siemens";
const TWINCAT: &str = "xref/twincat";
const PLCOPEN: &str = "xref/plcopen/global_lists.xml";
const ROCKWELL: &str = "handwritten/rockwell_minimal.L5X";

// ----- 1. statement list -------------------------------------------------------

#[test]
fn a_statement_list_assign_writes_and_carries_its_conditions() {
    let out = xref(SIEMENS, "Motor");
    assert!(out.contains("= writes #Motor"), "{out}");
    assert_eq!(
        section(&out, "What writes it"),
        vec![
            "FC_Stl / FC_Stl / rung 1 / line 3  = #Motor",
            "conditions before it: A #Start, AN #Stop",
        ],
        "{out}"
    );
    let json = xref_json(SIEMENS, "Motor");
    assert_eq!(json["references"][0]["access"], "write");
    assert_eq!(json["references"][0]["instruction"], "=");
    let conditions = &json["writers"][0]["conditions"];
    assert_eq!(conditions[0]["tags"][0], "Start");
    assert_eq!(conditions[0]["negated"], false);
    assert_eq!(conditions[1]["tags"][0], "Stop");
    assert_eq!(conditions[1]["negated"], true);
    assert_eq!(json["card"]["writes"], 1);
}

#[test]
fn statement_list_operations_read_and_write_by_the_table() {
    // Set and reset write, each with the checks of its own logic string.
    let lamp = xref(SIEMENS, "Lamp");
    assert!(
        lamp.contains("S writes #Lamp") && lamp.contains("R writes #Lamp"),
        "{lamp}"
    );
    assert!(lamp.contains("conditions before it: A #Pulse"), "{lamp}");
    assert!(
        lamp.contains("conditions before it: A \"DB_Motor\".Stop"),
        "{lamp}"
    );
    // Load reads, transfer writes.
    assert!(xref(SIEMENS, "Level").contains("L reads #Level"));
    assert!(xref(SIEMENS, "Copy").contains("T writes #Copy"));
    // An edge flag is read and written; the write after it has no
    // conditions this reader can vouch for.
    assert!(xref(SIEMENS, "Edge").contains("FP reads and writes #Edge"));
    let pulse = xref(SIEMENS, "Pulse");
    assert!(pulse.contains("= writes #Pulse"), "{pulse}");
    assert!(!pulse.contains("conditions"), "{pulse}");
    assert!(pulse.contains("A reads #Pulse"), "{pulse}");
    assert_eq!(
        section(&pulse, "What it is a condition for"),
        vec!["FC_StlMore / FC_StlMore / rung 3  S #Lamp"]
    );
    // A call: the called block's declaration says what is read and written.
    assert!(xref(SIEMENS, "Ran").contains("CALL writes #Ran"));
    assert!(xref(SIEMENS, "FC_StlMore.Start").contains("CALL reads #Start"));
}

// ----- 2. a global variable used without its list ---------------------------------

#[test]
fn a_twincat_global_used_without_its_list_is_the_lists_variable() {
    let out = xref(TWINCAT, "bEstopOk");
    assert!(out.contains("BOOL · declared in GVL_Plant"), "{out}");
    assert!(!out.contains("not declared"), "{out}");
    assert_eq!(
        section(&out, "2 uses"),
        vec![
            "MAIN / MAIN / line 1   reads bEstopOk",
            "MAIN / MAIN / line 3   reads bEstopOk"
        ],
        "{out}"
    );
    let json = xref_json(TWINCAT, "bEstopOk");
    assert_eq!(json["scopes"], 1);
    assert_eq!(
        json["entry"]["declaration"]["scope"]["program"],
        "GVL_Plant"
    );
}

#[test]
fn a_local_shadows_a_global_and_a_qualified_only_list_is_not_joined() {
    // FB_Shadow declares its own bAirOk: its write is not the list's.
    let json = xref_json(TWINCAT, "bAirOk");
    assert_eq!(json["scopes"], 2);
    let matches = json["matches"].as_array().unwrap();
    assert_eq!(
        matches[0]["entry"]["declaration"]["scope"]["program"],
        "GVL_Plant"
    );
    assert_eq!(matches[0]["references"].as_array().unwrap().len(), 1);
    assert_eq!(matches[0]["references"][0]["operand"], "GVL_Plant.bAirOk");
    assert_eq!(
        matches[1]["entry"]["declaration"]["scope"]["program"],
        "FB_Shadow"
    );
    assert_eq!(matches[1]["references"][0]["access"], "write");

    // GVL_Limits is marked qualified_only: the bare rMax is not its rMax.
    for path in [TWINCAT, PLCOPEN] {
        let json = xref_json(path, "rMax");
        let matches = json["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 2, "{path}");
        assert!(matches[0]["entry"]["declaration"].is_null(), "{path}");
        assert_eq!(matches[0]["references"][0]["operand"], "rMax", "{path}");
        assert_eq!(
            matches[1]["entry"]["declaration"]["scope"]["program"], "GVL_Limits",
            "{path}"
        );
        assert_eq!(
            matches[1]["references"].as_array().unwrap().len(),
            1,
            "{path}"
        );
        assert_eq!(
            matches[1]["references"][0]["operand"], "GVL_Limits.rMax",
            "{path}"
        );
        assert_eq!(
            xref_json(path, "GVL_Limits")["container"]["qualified_only"],
            true,
            "{path}"
        );
    }
}

#[test]
fn a_plcopen_global_used_without_its_list_is_the_lists_variable() {
    let out = xref(PLCOPEN, "rSpeed");
    assert!(out.contains("REAL · declared in GVL_Plant"), "{out}");
    assert!(
        out.contains("PLC_PRG / PLC_PRG / line 1   reads rSpeed"),
        "{out}"
    );
    // bEstopOk: the list's, and the program Shadow's own of the same name.
    let json = xref_json(PLCOPEN, "bEstopOk");
    let matches = json["matches"].as_array().unwrap();
    assert_eq!(
        matches[0]["entry"]["declaration"]["scope"]["program"],
        "GVL_Plant"
    );
    assert_eq!(matches[0]["references"].as_array().unwrap().len(), 2);
    assert_eq!(
        matches[1]["entry"]["declaration"]["scope"]["program"],
        "Shadow"
    );
    assert_eq!(matches[1]["references"][0]["access"], "write");
}

// ----- 3. the qualified form -----------------------------------------------------------

#[test]
fn the_qualified_form_finds_the_variable_and_its_uses() {
    let run = xref(SIEMENS, "FC_MotorStart.Run");
    assert!(run.contains("Bool · declared in FC_MotorStart"), "{run}");
    assert!(run.contains("2 uses") && !run.contains("part of"), "{run}");
    let motor = xref(SIEMENS, "FC_Stl.Motor");
    assert!(
        motor.contains("1 use") && motor.contains("= writes #Motor"),
        "{motor}"
    );
    let main = xref(TWINCAT, "MAIN.bMotor");
    assert!(
        main.contains("BOOL · declared in MAIN") && main.contains("2 uses"),
        "{main}"
    );
    assert!(main.contains("What writes it"), "{main}");
    let list = xref(TWINCAT, "GVL_Plant.bEstopOk");
    assert!(
        list.contains("BOOL · declared in GVL_Plant") && list.contains("2 uses"),
        "{list}"
    );
    let prg = xref(PLCOPEN, "PLC_PRG.bMotor");
    assert!(
        prg.contains("declared in PLC_PRG") && prg.contains("2 uses"),
        "{prg}"
    );
    let scoped = xref(ROCKWELL, "MainProgram.Motor1_Run_Last");
    assert!(
        scoped.contains("declared in MainProgram") && !scoped.contains("0 uses"),
        "{scoped}"
    );
    assert_eq!(
        xref_json(ROCKWELL, "MainProgram.Motor1_Run_Last")["references"],
        xref_json(ROCKWELL, "Motor1_Run_Last")["references"]
    );

    // A member below the qualified form still narrows.
    let json = xref_json(TWINCAT, "MAIN.fbTimer");
    assert_eq!(json["references"].as_array().unwrap().len(), 1);
    let member = xref(ROCKWELL, "Motor1_StartDelay.DN");
    assert!(member.contains("part of Motor1_StartDelay"), "{member}");
}

// ----- 4. one name in two blocks ---------------------------------------------------------

#[test]
fn a_name_two_blocks_declare_shows_each_with_its_own_uses() {
    let out = xref(SIEMENS, "Start");
    assert!(
        out.starts_with("3 tags are named Start: FC_MotorStart, FC_Stl, FC_StlMore."),
        "{out}"
    );
    assert!(
        out.contains("Name a program's own as Program.Start."),
        "{out}"
    );
    // No use is missing: each block's own #Start is there.
    assert!(
        out.contains("FC_Stl / FC_Stl / rung 1 / line 1  A reads #Start"),
        "{out}"
    );
    assert!(
        out.contains("FC_StlMore / FC_StlMore / rung 2 / line 1  A reads #Start"),
        "{out}"
    );
    let json = xref_json(SIEMENS, "Start");
    assert_eq!(json["scopes"], 3);
    let uses: Vec<usize> = json["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["references"].as_array().unwrap().len())
        .collect();
    assert_eq!(uses, vec![0, 1, 2]);
    // The top-level fields are still the first tag's.
    assert_eq!(json["entry"], json["matches"][0]["entry"]);
}

#[test]
fn a_rockwell_program_tag_and_a_controller_tag_of_one_name_are_both_shown() {
    let dir = temp_dir("xref-scopes");
    // `Start` is a controller tag; give the program its own `Start` too,
    // and a second program that uses the controller's.
    let mut project = sample_project("Lamp");
    project.controller.programs[0]
        .tags
        .push(rung_model::Tag::new("Start", "BOOL"));
    let mut other = rung_model::Program::new("Other");
    other.routines.push(rung_model::Routine::structured_text(
        "Logic",
        "Seen := Start;\n",
    ));
    project.controller.programs.push(other);
    let file = write_project(&dir, "scopes.json", &project);

    let run = rung(&["xref", &file, "Start", "--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let json = run.json();
    let matches = json["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 2);
    assert!(matches[0]["entry"]["declaration"]["scope"]["program"].is_null());
    assert_eq!(matches[0]["references"][0]["location"]["program"], "Other");
    assert_eq!(
        matches[1]["entry"]["declaration"]["scope"]["program"],
        "Main"
    );
    assert_eq!(matches[1]["references"][0]["location"]["program"], "Main");
    let text = rung(&["xref", &file, "Start"]).stdout;
    assert!(
        text.starts_with("2 tags are named Start: controller scope, Main."),
        "{text}"
    );
    for form in ["Main.Start", "\\Main.Start"] {
        let one = rung(&["xref", &file, form, "--json"]).json();
        assert_eq!(one["scopes"], 1, "{form}");
        assert_eq!(
            one["entry"]["declaration"]["scope"]["program"], "Main",
            "{form}"
        );
        assert_eq!(one["references"].as_array().unwrap().len(), 1, "{form}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 5. a block or list named by itself ----------------------------------------------------

#[test]
fn a_data_block_or_list_named_by_itself_lists_its_members() {
    let block = xref(SIEMENS, "DB_Motor");
    assert!(block.contains("data block · 2 variables"), "{block}");
    assert_eq!(
        section(&block, "What it declares"),
        vec![
            "Run   Bool  1 use (1 write)",
            "Stop  Bool  3 uses (3 reads)"
        ],
        "{block}"
    );
    assert!(
        block.contains(" DB_Motor.Run\n") && block.contains("Next: rung xref "),
        "{block}"
    );
    let list = xref(TWINCAT, "GVL_Plant");
    assert!(
        list.contains("global variable list · 2 variables"),
        "{list}"
    );
    assert!(list.contains("bEstopOk  BOOL  2 uses (2 reads)"), "{list}");
    let json = xref_json(PLCOPEN, "GVL_Plant");
    assert_eq!(json["found"], true);
    assert!(json["entry"].is_null());
    assert_eq!(json["container"]["kind"], "global variable list");
    assert_eq!(json["container"]["members"][0]["name"], "bEstopOk");
    assert_eq!(json["container"]["members"][0]["uses"], 2);
    // A function, and an Add-On Instruction, by their own names.
    assert!(xref(SIEMENS, "FC_Stl").contains("function · 3 variables"));
    assert!(xref(ROCKWELL, "FaultLatch").contains("Add-On Instruction"));
}

// ----- 6. values bound at a call ------------------------------------------------------------------

#[test]
fn a_block_input_lists_the_calls_that_bind_it_and_an_output_the_calls_that_take_it() {
    // Structured text, TwinCAT.
    let enable = xref(TWINCAT, "bEnable");
    assert_eq!(
        section(&enable, "What writes it"),
        vec!["MAIN / MAIN / line 3  bound by caller: bEnable := bEstopOk"],
        "{enable}"
    );
    assert!(
        !enable.contains("Nothing in this file writes it"),
        "{enable}"
    );
    let opened = xref(TWINCAT, "bOpened");
    assert_eq!(
        section(&opened, "Where a caller takes its value"),
        vec!["MAIN / MAIN / line 3  read by caller: bOpened => bOpen"],
        "{opened}"
    );
    let json = xref_json(TWINCAT, "bEnable");
    let binding = &json["entry"]["bindings"][0];
    assert_eq!(binding["direction"], "in");
    assert_eq!(binding["parameter"], "bEnable");
    assert_eq!(binding["actual"], "bEstopOk");
    assert_eq!(binding["callee"], "fbValve");
    assert_eq!(binding["location"]["line"], 3);
    assert_eq!(json["card"]["bound_by_callers"], 1);

    // Structured text and a ladder box, PLCopen.
    assert_eq!(
        section(&xref(PLCOPEN, "bEnable"), "What writes it"),
        vec![
            "PLC_PRG / PLC_PRG / line 2  bound by caller: bEnable := bEstopOk",
            "ValveLadder / ValveLadder / rung 1  bound by caller: bEnable := (power on the rung)",
        ]
    );
    assert_eq!(
        section(&xref(PLCOPEN, "bOpened"), "Where a caller takes its value"),
        vec![
            "PLC_PRG / PLC_PRG / line 2  read by caller: bOpened => bOpen",
            "ValveLadder / ValveLadder / rung 1  read by caller: bOpened => (power on the rung)",
        ]
    );

    // Siemens SCL, and a statement list call.
    assert_eq!(
        section(&xref(SIEMENS, "Set"), "What writes it"),
        vec!["FB_Caller / FB_Caller / line 1  bound by caller: Set := #Go AND \"Guard_OK\""]
    );
    assert_eq!(
        section(&xref(SIEMENS, "Q"), "Where a caller takes its value"),
        vec!["FB_Caller / FB_Caller / line 2  read by caller: Q => #Done"]
    );
    let stop = xref(SIEMENS, "FC_Stl.Stop");
    assert!(
        stop.contains("bound by caller: Stop := \"DB_Motor\".Stop"),
        "{stop}"
    );
    assert!(xref(SIEMENS, "FC_Stl.Motor").contains("read by caller: Motor => #Ran"));

    // A Rockwell Add-On Instruction call.
    assert_eq!(
        section(&xref(ROCKWELL, "FaultLatch.Trip"), "What writes it"),
        vec!["MainProgram / Motor_Control / rung 3  bound by caller: Trip := Motor1_OL_Trip"]
    );
    assert!(xref(ROCKWELL, "Latched").contains("read by caller: Latched => Motor1_Faulted"));
}
