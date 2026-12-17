//! A rung tree built the way a reader builds one: the example
//! docs/ARCHITECTURE.md points to.

use rung_model::*;

#[test]
fn building_a_rung_tree() {
    // A reader builds its instruction table once.
    let mut logix = InstructionSet::case_insensitive();
    logix.register(
        InstructionInfo::new("XIC", Role::Condition, Symbol::NO_CONTACT)
            .operands(&["data_bit"])
            .summary("Passes power when the bit is on."),
    );
    logix.register(
        InstructionInfo::new("XIO", Role::Condition, Symbol::NC_CONTACT).operands(&["data_bit"]),
    );
    logix.register(
        InstructionInfo::new("OTE", Role::Action, Symbol::COIL)
            .operands(&["data_bit"])
            .writes(&[0]),
    );
    logix.register(
        InstructionInfo::new("MOV", Role::Action, Symbol::Box)
            .operands(&["source", "destination"])
            .writes(&[1]),
    );
    logix.alias("MOVE", "MOV"); // the v36 name for the same instruction

    // [XIC(Start_PB) ,XIC(Motor1_Run_Cmd) ]XIO(Motor1_Faulted)OTE(Motor1_Run_Cmd);
    let tree = Node::series(vec![
        Node::parallel(vec![
            logix.instruction("XIC", &["Start_PB"]).into(),
            logix.instruction("XIC", &["Motor1_Run_Cmd"]).into(),
        ]),
        logix.instruction("XIO", &["Motor1_Faulted"]).into(),
        logix.instruction("OTE", &["Motor1_Run_Cmd"]).into(),
    ]);
    let rung = Rung::ladder(0, tree).with_comment("Start/stop seal-in.");

    assert_eq!(
        rung.canonical_line(),
        "[XIC(Start_PB),XIC(Motor1_Run_Cmd)] XIO(Motor1_Faulted) OTE(Motor1_Run_Cmd)"
    );

    // A v36 file says MOVE; it is displayed as MOVE and compared as MOV.
    let v36 = Rung::ladder(
        1,
        logix.instruction("MOVE", &["Speed_SP", "Speed_Ref"]).into(),
    );
    let v35 = Rung::ladder(
        1,
        logix.instruction("MOV", &["Speed_SP", "Speed_Ref"]).into(),
    );
    assert_eq!(v36.logic().unwrap().instructions()[0].mnemonic, "MOVE");
    assert_eq!(v36.fingerprint(), v35.fingerprint());

    // An IEC contact carries its modifiers beside it, not in a mnemonic.
    let iec = Node::series(vec![
        Instruction::contact("Stop", true, Edge::None).into(),
        Instruction::coil("Motor", false, Latch::Set, Edge::None).into(),
    ]);
    assert_eq!(
        canonical::node_text(&iec),
        "contact{negated=true}(Stop) coil{latch=set}(Motor)"
    );

    // A box with named pins and an instance.
    let ton = Instruction::new("TON")
        .with_instance("RunTimer")
        .with_role(Role::Action)
        .with_operand(Operand::input("PT", "T#5s").with_kind(OperandKind::Literal))
        .with_operand(Operand::output("Q", "AtSpeed").with_kind(OperandKind::Tag));
    assert_eq!(
        canonical::node_text(&ton.into()),
        "TON@RunTimer(PT:=T#5s,Q=>AtSpeed)"
    );

    // Something the reader does not understand: keep it, say so, never guess.
    let mut project = Project::new(
        SourceFormat::RockwellL5x,
        Convention::Rockwell,
        "rockwell-l5x",
    );
    let mut program = Program::new("MainProgram");
    program
        .routines
        .push(Routine::ladder("Motor_Control", vec![rung, v36]));
    program.routines.push(Routine::opaque(
        "Loop_Control",
        Language::FunctionBlock,
        OpaqueBlock::new(
            "FBD",
            OpaqueReason::Unsupported,
            "<Sheet Number=\"1\">...</Sheet>",
        ),
    ));
    project.controller.programs.push(program);
    project.diagnose(Diagnostic::warning(
        "opaque-fbd",
        Location::routine("MainProgram", "Loop_Control"),
        "Function block diagrams are not drawn yet. The routine is kept and compared as text.",
    ));
    assert_eq!(project.rung_count(), 2);
    assert_eq!(project.fingerprint().as_str().len(), 64);
}
