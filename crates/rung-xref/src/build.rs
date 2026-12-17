//! Walking a project into an [`Index`].

use crate::flow::{place, Placed, MAX_FLOW_STEPS};
use crate::index::{
    named_by, undeclared_key, undeclared_name, Index, Names, Owner, RungRow, Site, Step, StepUse,
    Via,
};
use crate::names::{clip, fold, is_keyword, is_self_word};
use crate::scan::{
    expression_uses, single_path, Dialect, Formal, Lexer, PathTok, TextScanner, Tok, Use, UseKind,
};
use crate::search::Doc;
use crate::stl;
use crate::types::{
    Binding, BindingDirection, Call, CallKind, Declaration, HitKind, Reference, TagEntry,
};
use rung_model::{
    canonical, Access, Convention, Diagnostic, Direction, ExportKind, Instruction, Language,
    Location, Node, NodePath, OpaqueBlock, OpaqueReason, Operand, OperandKind, OperandValue,
    Program, ProgramKind, Project, Role, Routine, RoutineBody, Rung, RungContent, Symbol, Tag,
    TagUsage,
};
use std::collections::BTreeSet;

/// How deep array indexes inside array indexes are followed.
const MAX_INDEX_DEPTH: usize = 8;
/// The longest source line kept whole in a result row.
const CONTEXT_CHARS: usize = 200;

/// What is written for a block pin that the rung's own power passes
/// through, where a tag or an expression would stand.
const RUNG_POWER: &str = "(power on the rung)";

/// Which scope a routine's names are resolved in.
#[derive(Debug, Clone, Copy)]
struct Scope<'a> {
    /// Folded name of the owning program or Add-On Instruction.
    key: &'a str,
    in_add_on: bool,
    /// Folded name of the routine being walked.
    routine: &'a str,
}

/// A program, block or Add-On Instruction that is called: where its
/// [`Owner`] is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Callee {
    in_add_on: bool,
    /// Folded name.
    key: String,
}

/// How a connection at a call is written, before the block's own
/// declaration is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    /// `name := x`, or an input pin.
    In,
    /// `name => x`, or an output pin.
    Out,
    /// An in-out pin.
    InOut,
    /// The call does not say: a positional Add-On Instruction operand, a
    /// statement list parameter (`:=` whatever the direction).
    Unsaid,
}

/// One operand position of an instruction.
struct Slot<'a> {
    /// Folded canonical mnemonic of the instruction.
    mnemonic: &'a str,
    position: usize,
    access: Access,
}

/// One instruction being indexed.
struct At<'a> {
    location: &'a Location,
    instruction: &'a str,
    context: &'a str,
    role: Role,
    path: &'a [u32],
    site: Option<Site>,
    /// The instruction is a jump or a label: its name operand is a label.
    jump: bool,
}

pub(crate) struct Builder<'p> {
    project: &'p Project,
    logix: bool,
    operands: Dialect,
    source: Dialect,
    index: Index,
    calls: Vec<Call>,
    /// Uses of the step being built.
    step_uses: Vec<StepUse>,
}

impl<'p> Builder<'p> {
    pub(crate) fn new(project: &'p Project) -> Self {
        let convention = project.source.convention;
        let operands = Dialect::operands(convention);
        let index = Index {
            convention,
            partial: matches!(project.source.export, ExportKind::Partial(_)),
            ..Index::default()
        };
        Self {
            project,
            logix: operands.logix,
            operands,
            source: Dialect::source(convention),
            index,
            calls: Vec::new(),
            step_uses: Vec::new(),
        }
    }

    pub(crate) fn run(mut self) -> Index {
        self.declare();
        self.walk();
        self.finish()
    }

    // ----- declarations ---------------------------------------------------

    fn declare(&mut self) {
        let controller = &self.project.controller;
        for tag in &controller.tags {
            let entry = self.declared_entry(tag, Location::project());
            if self.index.names.controller.contains_key(&fold(&tag.name)) {
                self.duplicate(tag, &Location::project());
            } else {
                let entry = self.push_entry(entry);
                self.index.names.controller.insert(fold(&tag.name), entry);
            }
        }
        for add_on in &controller.add_ons {
            let mut owner = self
                .index
                .names
                .add_ons
                .remove(&fold(&add_on.name))
                .unwrap_or_default();
            if owner.name.is_empty() {
                owner.name.clone_from(&add_on.name);
                owner.kind = "Add-On Instruction".to_string();
            }
            self.declare_tags(
                &mut owner,
                add_on.parameters.iter().chain(&add_on.local_tags),
                &add_on.name,
            );
            add_routines(&mut owner, &add_on.routines);
            if owner.body.is_none() {
                owner.body = owner.routines.get("logic").cloned();
            }
            self.index.names.add_ons.insert(fold(&add_on.name), owner);
        }
        for program in &controller.programs {
            let mut owner = self
                .index
                .names
                .programs
                .remove(&fold(&program.name))
                .unwrap_or_default();
            if owner.name.is_empty() {
                owner.name.clone_from(&program.name);
                owner.kind = kind_words(&program.kind, self.index.convention);
                owner.qualified_only = program.qualified_only;
            }
            self.declare_tags(&mut owner, program.tags.iter(), &program.name);
            if is_open_global_list(program, self.index.convention) {
                self.declare_globals(&owner, &program.tags);
            }
            add_routines(&mut owner, &program.routines);
            if owner.body.is_none() {
                owner.body = body_routine(program);
            }
            self.index.names.programs.insert(fold(&program.name), owner);
        }
    }

    fn declare_tags<'t>(
        &mut self,
        owner: &mut Owner,
        tags: impl Iterator<Item = &'t Tag>,
        scope: &str,
    ) {
        for tag in tags {
            let location = Location::program(scope);
            if owner.tags.contains_key(&fold(&tag.name)) {
                self.duplicate(tag, &location);
                continue;
            }
            let entry = self.declared_entry(tag, location);
            let entry = self.push_entry(entry);
            owner.tags.insert(fold(&tag.name), entry);
        }
    }

    /// Files the variables of a global variable list that may be named
    /// without the list. A name that two such lists declare is filed as
    /// ambiguous: the bare name does not say which is meant.
    fn declare_globals(&mut self, owner: &Owner, tags: &[Tag]) {
        for tag in tags {
            let key = fold(&tag.name);
            let Some(entry) = owner.tags.get(&key).copied() else {
                continue;
            };
            self.index
                .names
                .globals
                .entry(key)
                .and_modify(|slot| {
                    if *slot != Some(entry) {
                        *slot = None;
                    }
                })
                .or_insert(Some(entry));
        }
    }

    fn declared_entry(&self, tag: &Tag, scope: Location) -> TagEntry {
        TagEntry {
            name: tag.name.clone(),
            declaration: Some(Declaration {
                name: tag.name.clone(),
                data_type: tag.data_type.clone(),
                description: tag.description.clone(),
                scope,
                usage: tag.usage.clone(),
                alias_for: tag.alias_for.clone(),
                address: tag.address.clone(),
                constant: tag.constant,
                kind: tag.kind.clone(),
            }),
            ..TagEntry::default()
        }
    }

    fn push_entry(&mut self, entry: TagEntry) -> usize {
        let number = self.index.entries.len();
        self.index
            .by_name
            .entry(fold(&entry.name))
            .or_default()
            .push(number);
        self.index.entries.push(entry);
        self.index.sites.push(Vec::new());
        number
    }

    fn duplicate(&mut self, tag: &Tag, scope: &Location) {
        self.index.diagnostics.push(Diagnostic::warning(
            "duplicate-tag-name",
            scope.clone().with_detail(tag.name.clone()),
            format!(
                "The name {} is declared more than once in the same scope (names are compared without regard to letter case). The cross-reference lists every use under the first declaration.",
                tag.name
            ),
        ));
    }

    // ----- walking --------------------------------------------------------

    fn walk(&mut self) {
        let project = self.project;
        for add_on in &project.controller.add_ons {
            let key = fold(&add_on.name);
            self.name_doc(
                Location::program(add_on.name.clone()),
                &add_on.name,
                add_on.description.as_deref(),
            );
            for routine in &add_on.routines {
                let name = fold(&routine.name);
                self.routine(
                    Scope {
                        key: &key,
                        in_add_on: true,
                        routine: &name,
                    },
                    &add_on.name,
                    routine,
                );
            }
        }
        for program in &project.controller.programs {
            let key = fold(&program.name);
            self.name_doc(
                Location::program(program.name.clone()),
                &program.name,
                program.description.as_deref(),
            );
            for routine in &program.routines {
                let name = fold(&routine.name);
                self.routine(
                    Scope {
                        key: &key,
                        in_add_on: false,
                        routine: &name,
                    },
                    &program.name,
                    routine,
                );
            }
        }
        for data_type in &project.controller.data_types {
            let location = Location::project().with_detail("data type");
            self.name_doc(location, &data_type.name, data_type.description.as_deref());
        }
        for task in &project.controller.tasks {
            self.name_doc(
                Location::project().with_detail("task"),
                &task.name,
                task.description.as_deref(),
            );
        }
    }

    fn name_doc(&mut self, location: Location, name: &str, description: Option<&str>) {
        self.index
            .docs
            .push(Doc::new(HitKind::Name, location, name, description));
    }

    fn routine(&mut self, scope: Scope<'_>, owner: &str, routine: &Routine) {
        let location = Location::routine(owner, routine.name.clone());
        // A POU body carries the POU's name; one search hit for both is enough.
        if scope.routine != scope.key || routine.description.is_some() {
            self.name_doc(
                location.clone(),
                &routine.name,
                routine.description.as_deref(),
            );
        }
        match &routine.body {
            RoutineBody::Empty => {}
            RoutineBody::Rungs(rungs) => {
                for rung in rungs {
                    self.rung(scope, &location, rung);
                }
            }
            RoutineBody::Text(lines) => self.text(scope, &location, &routine.language, lines),
            RoutineBody::Opaque(block) => {
                self.index.unread.routines += 1;
                self.opaque(scope, &location, block);
            }
        }
    }

    fn rung(&mut self, scope: Scope<'_>, routine: &Location, rung: &Rung) {
        let location = routine.clone().with_rung(rung.number);
        for words in [rung.title.as_deref(), rung.comment.as_deref()]
            .into_iter()
            .flatten()
        {
            if !words.trim().is_empty() {
                self.index
                    .docs
                    .push(Doc::new(HitKind::Comment, location.clone(), words, None));
            }
        }
        match &rung.content {
            RungContent::Ladder(node) => {
                // A rung too deep to walk is too deep to write on one line
                // as well: its text is asked for only once it is placed.
                let placed = place(node);
                if placed.is_some() {
                    self.index.docs.push(Doc::new(
                        HitKind::Logic,
                        location.clone(),
                        &rung.canonical_line(),
                        None,
                    ));
                }
                self.ladder(scope, location, placed);
            }
            RungContent::Text { language, lines } => self.text(scope, &location, language, lines),
            RungContent::Opaque(block) => {
                self.index.unread.rungs += 1;
                self.opaque(scope, &location, block);
            }
        }
    }

    // ----- ladder ---------------------------------------------------------

    fn ladder(&mut self, scope: Scope<'_>, location: Location, placed: Option<Vec<Placed<'_>>>) {
        let Some(placed) = placed else {
            self.index.unread.rungs += 1;
            self.index.diagnostics.push(Diagnostic::warning(
                "rung-too-deep",
                location,
                "This rung is nested too deeply to walk; its tags are not in the cross-reference.",
            ));
            return;
        };
        let rung_number = self.index.rungs.len() as u32;
        let mut steps = Vec::with_capacity(placed.len());
        for (
            x,
            Placed {
                instruction,
                path,
                y,
            },
        ) in placed.into_iter().enumerate()
        {
            let text = canonical::node_text(&Node::Instruction(instruction.clone()));
            // Every operand's reference carries the context, so it is cut
            // like a text line: an instruction with thousands of operands
            // must not be copied once per operand.
            let context = clip(&text, CONTEXT_CHARS);
            let at = At {
                location: &location,
                instruction: &instruction.mnemonic,
                context: &context,
                role: instruction.role,
                path: &path,
                site: Some(Site {
                    rung: rung_number,
                    step: x as u32,
                }),
                jump: matches!(instruction.symbol, Symbol::Jump | Symbol::Label),
            };
            self.instruction(scope, &at, instruction);
            steps.push(Step {
                mnemonic: instruction.mnemonic.clone(),
                role: instruction.role,
                negated: matches!(instruction.symbol, Symbol::Contact { negated: true, .. }),
                x: x as u32,
                y,
                uses: std::mem::take(&mut self.step_uses),
                text,
            });
        }
        let analysed = steps.len() <= MAX_FLOW_STEPS;
        if !analysed {
            self.index.diagnostics.push(Diagnostic::warning(
                "rung-too-large",
                location.clone(),
                format!(
                    "This rung has {} instructions. Its tags are in the cross-reference, but which conditions feed which outputs is not worked out for a rung this large.",
                    steps.len()
                ),
            ));
        }
        self.index.rungs.push(RungRow {
            location,
            steps,
            analysed,
        });
    }

    fn instruction(&mut self, scope: Scope<'_>, at: &At<'_>, instruction: &Instruction) {
        let mnemonic = fold(instruction.canonical_mnemonic());
        let mut callee = self.block_call(at, instruction);
        if let Some(instance) = instruction.instance.as_deref() {
            if let Some(path) = single_path(instance, self.operands) {
                if callee.is_none() {
                    callee = self.instance_type(scope, &path);
                }
                self.record(scope, at, &path, Access::ReadWrite, true);
            }
        }
        if let Some(callee) = &callee {
            self.pins(at, callee, instruction);
        }
        for (position, operand) in instruction.operands.iter().enumerate() {
            let Some(text) = operand.text() else { continue };
            let slot = Slot {
                mnemonic: &mnemonic,
                position,
                access: access_of(instruction, operand),
            };
            self.operand(scope, at, &slot, operand, text);
        }
    }

    /// A box named after an Add-On Instruction or (outside Logix) after a
    /// program, function block or function is a call of it.
    fn block_call(&mut self, at: &At<'_>, instruction: &Instruction) -> Option<Callee> {
        let key = fold(&instruction.mnemonic);
        let (kind, owner) = if let Some(owner) = self.index.names.add_ons.get(&key) {
            (CallKind::AddOn, owner)
        } else {
            let owner = self
                .index
                .names
                .programs
                .get(&key)
                .filter(|_| !self.logix)?;
            (CallKind::Program, owner)
        };
        self.calls.push(Call {
            from: at.location.clone(),
            instruction: instruction.mnemonic.clone(),
            name: instruction.mnemonic.clone(),
            kind,
            program: Some(owner.name.clone()),
            routine: owner.body.clone(),
        });
        Some(Callee {
            in_add_on: kind == CallKind::AddOn,
            key,
        })
    }

    // ----- values bound at a call ------------------------------------------

    /// The block or Add-On Instruction that the tag `path` names is an
    /// instance of, when the path names the whole instance and its type is
    /// in the project.
    fn instance_type(&self, scope: Scope<'_>, path: &PathTok<'_>) -> Option<Callee> {
        let (entry, via) = self.find_how(scope, path)?;
        if !via.rest(path).is_empty() {
            return None;
        }
        let declaration = self.index.entries.get(entry)?.declaration.as_ref()?;
        self.callee_named(declaration.data_type.trim().trim_matches('"'))
    }

    fn callee_named(&self, name: &str) -> Option<Callee> {
        let key = fold(name);
        let names = &self.index.names;
        let in_add_on = if names.programs.contains_key(&key) {
            false
        } else if names.add_ons.contains_key(&key) {
            true
        } else {
            return None;
        };
        Some(Callee { in_add_on, key })
    }

    /// What `written` calls in text: an instance of a block of the project,
    /// or such a block, function or Add-On Instruction by its own name.
    fn callee_of(&self, scope: Scope<'_>, written: &str) -> Option<Callee> {
        let path = single_path(written, self.operands)?;
        if self.find(scope, &path).is_some() {
            return self.instance_type(scope, &path);
        }
        if path.plain && !path.local {
            return self.callee_named(path.base);
        }
        None
    }

    /// Files a connection at a call under the parameter of the called
    /// block, when the block declares it with a direction the connection
    /// agrees with. Anything else is left out: no direction is guessed.
    fn bind(&mut self, callee: &Callee, at: &At<'_>, written: Written, binding: Binding) {
        let names = &self.index.names;
        let owner = if callee.in_add_on {
            names.add_ons.get(&callee.key)
        } else {
            names.programs.get(&callee.key)
        };
        let name = binding
            .parameter
            .trim()
            .trim_start_matches('#')
            .trim_matches('"');
        let Some(entry) = owner.and_then(|owner| owner.tags.get(&fold(name))).copied() else {
            return;
        };
        let usage = self
            .index
            .entries
            .get(entry)
            .and_then(|e| e.declaration.as_ref())
            .map(|d| &d.usage);
        let direction = match (written, usage) {
            (Written::In | Written::Unsaid, Some(TagUsage::Input)) => BindingDirection::In,
            (Written::Out | Written::Unsaid, Some(TagUsage::Output)) => BindingDirection::Out,
            (Written::In | Written::InOut | Written::Unsaid, Some(TagUsage::InOut)) => {
                BindingDirection::InOut
            }
            _ => return,
        };
        if let Some(slot) = self.index.entries.get_mut(entry) {
            slot.bindings.push(Binding {
                location: at.location.clone(),
                direction,
                context: at.context.to_string(),
                ..binding
            });
        }
    }

    /// The pins of a box that calls a block: each pin with something
    /// connected is a binding of the block's parameter of that name. An
    /// Add-On Instruction's operands carry the parameter name as a label.
    fn pins(&mut self, at: &At<'_>, callee: &Callee, instruction: &Instruction) {
        let called = instruction
            .instance
            .as_deref()
            .unwrap_or(&instruction.mnemonic);
        for operand in &instruction.operands {
            let Some(parameter) = operand.pin.as_deref().or(operand.label.as_deref()) else {
                continue;
            };
            let actual = match &operand.value {
                OperandValue::Empty => continue,
                OperandValue::Text(text) => clip(text, CONTEXT_CHARS),
                OperandValue::Power(node) => clip(&canonical::node_text(node), CONTEXT_CHARS),
            };
            let written = match operand.direction {
                Direction::Input => Written::In,
                Direction::Output => Written::Out,
                Direction::InOut => Written::InOut,
                Direction::Unknown => Written::Unsaid,
            };
            let binding = Binding {
                parameter: parameter.to_string(),
                actual,
                callee: called.to_string(),
                ..Binding::default()
            };
            self.bind(callee, at, written, binding);
        }
        // The pins the rung's own power passes through (the PLCopen and
        // CODESYS readers name them in the instruction's attributes).
        for (key, written) in [("power_in", Written::In), ("power_out", Written::Out)] {
            let Some(parameter) = instruction.attrs.get(key) else {
                continue;
            };
            let binding = Binding {
                parameter: parameter.clone(),
                actual: RUNG_POWER.to_string(),
                callee: called.to_string(),
                ..Binding::default()
            };
            self.bind(callee, at, written, binding);
        }
    }

    /// A formal parameter connected in a structured text call.
    fn formal(&mut self, scope: Scope<'_>, at: &At<'_>, formal: Formal) {
        let Some(callee) = self.callee_of(scope, &formal.callee) else {
            return;
        };
        let written = if formal.output {
            Written::Out
        } else {
            Written::In
        };
        let binding = Binding {
            parameter: formal.name,
            actual: formal.actual,
            callee: formal.callee,
            ..Binding::default()
        };
        self.bind(&callee, at, written, binding);
    }

    fn operand(
        &mut self,
        scope: Scope<'_>,
        at: &At<'_>,
        slot: &Slot<'_>,
        operand: &Operand,
        text: &str,
    ) {
        let access = slot.access;
        match operand.kind {
            OperandKind::Literal | OperandKind::Placeholder => {}
            OperandKind::Name => self.name_operand(scope, at, slot, text),
            OperandKind::Expression => self.expression(scope, at, text, true),
            OperandKind::Tag => match single_path(text, self.operands) {
                Some(path) => self.record(scope, at, &path, access, true),
                // Marked as a tag but not written like one: keep only what
                // the project declares.
                None => self.expression(scope, at, text, false),
            },
            OperandKind::Unknown => {
                let Some(path) = single_path(text, self.operands) else {
                    self.expression(scope, at, text, false);
                    return;
                };
                if path.is_simple() && is_keyword(&fold(path.base)) {
                    return;
                }
                let known = self.find(scope, &path).is_some();
                if !known && self.logix && is_logix_name(slot.mnemonic, slot.position) {
                    self.name_operand(scope, at, slot, text);
                } else if !known && path.is_simple() && self.routine_of(scope, path.base).is_some()
                {
                    // An unclassified operand that names a routine of this
                    // program and no tag: a call target.
                    self.routine_call(scope, at, text);
                } else {
                    self.record(scope, at, &path, access, true);
                }
            }
        }
    }

    /// An operand that is a name, not a tag. When it names a routine of the
    /// same program, or sits where a Logix `JSR` names its routine, it is a
    /// call.
    fn name_operand(&mut self, scope: Scope<'_>, at: &At<'_>, slot: &Slot<'_>, text: &str) {
        if at.jump || matches!(slot.mnemonic, "jmp" | "lbl") {
            return;
        }
        let is_jsr = self.logix && slot.mnemonic == "jsr" && slot.position == 0;
        if is_jsr || (slot.position == 0 && self.routine_of(scope, text.trim()).is_some()) {
            self.routine_call(scope, at, text);
        }
    }

    fn routine_call(&mut self, scope: Scope<'_>, at: &At<'_>, written: &str) {
        let name = written.trim();
        let owner = self.owner(scope).map(|o| o.name.clone());
        let routine = self.routine_of(scope, name);
        self.calls.push(Call {
            from: at.location.clone(),
            instruction: at.instruction.to_string(),
            name: name.to_string(),
            kind: if routine.is_some() {
                CallKind::Routine
            } else {
                CallKind::Unresolved
            },
            program: owner,
            routine,
        });
    }

    fn expression(&mut self, scope: Scope<'_>, at: &At<'_>, text: &str, create: bool) {
        for used in expression_uses(text, self.operands) {
            match used.kind {
                // A function name, unless it is a declared tag after all.
                UseKind::Call => self.record(scope, at, &used.path, Access::Unknown, false),
                _ => self.record(scope, at, &used.path, Access::Read, create),
            }
        }
    }

    // ----- text -----------------------------------------------------------

    fn text(
        &mut self,
        scope: Scope<'_>,
        location: &Location,
        language: &Language,
        lines: &[String],
    ) {
        if *language == Language::InstructionList && self.operands.siemens {
            self.statement_list(scope, location, lines);
            return;
        }
        let understood = *language == Language::StructuredText;
        let mut scanner = TextScanner::new(self.source);
        for (number, line) in lines.iter().enumerate() {
            let line_number = u32::try_from(number.saturating_add(1)).unwrap_or(u32::MAX);
            let here = location.clone().with_line(line_number);
            let shown = line.trim();
            if shown.is_empty() {
                continue;
            }
            self.index
                .docs
                .push(Doc::new(HitKind::Text, here.clone(), shown, None));
            let uses = scanner.line(line);
            let formals = scanner.take_formals();
            if uses.is_empty() && (formals.is_empty() || !understood) {
                continue;
            }
            let context = clip(shown, CONTEXT_CHARS);
            let at = At {
                location: &here,
                instruction: "",
                context: &context,
                role: Role::Block,
                path: &[],
                site: None,
                jump: false,
            };
            for used in uses {
                if understood {
                    self.text_use(scope, &at, &used);
                } else {
                    // A language Rung does not analyse (instruction list,
                    // STL): a declared name as a whole word is a use, and
                    // nothing more is claimed about it.
                    let marked = used.path.local || used.path.quoted;
                    self.record(scope, &at, &used.path, Access::Unknown, marked);
                }
            }
            if understood {
                for formal in formals {
                    self.formal(scope, &at, formal);
                }
            }
        }
    }

    // ----- Siemens statement list -------------------------------------------

    /// A network of Siemens statement list: one use a statement, read or
    /// written by its operation (`stl.rs`). A logic string that is nothing
    /// but bit checks ended by `=`, `S` or `R` is filed like a small rung,
    /// so its writes carry their conditions.
    fn statement_list(&mut self, scope: Scope<'_>, location: &Location, lines: &[String]) {
        let parsed: Vec<stl::Line<'_>> = lines.iter().map(|line| stl::parse(line)).collect();
        let strings = stl::logic_strings(&parsed);
        // The logic string being filed: its number and its statements.
        let mut open: Option<(usize, Vec<Step>)> = None;
        // The block the last CALL names, for the parameter lines under it.
        let mut callee: Option<Callee> = None;
        let mut called = String::new();
        for (number, (line, parsed)) in lines.iter().zip(&parsed).enumerate() {
            let line_number = u32::try_from(number.saturating_add(1)).unwrap_or(u32::MAX);
            let here = location.clone().with_line(line_number);
            let shown = line.trim();
            if shown.is_empty() {
                continue;
            }
            self.index
                .docs
                .push(Doc::new(HitKind::Text, here.clone(), shown, None));
            let string = strings.get(number).copied().flatten();
            if let Some(string) = string {
                if open.as_ref().is_some_and(|(number, _)| *number != string) {
                    self.close_string(location, open.take());
                }
                if open.is_none() {
                    open = Some((string, Vec::new()));
                }
            }
            let step = match (&open, string) {
                (Some((_, steps)), Some(_)) => Some(Site {
                    rung: self.index.rungs.len() as u32,
                    step: steps.len() as u32,
                }),
                _ => None,
            };
            let context = clip(shown, CONTEXT_CHARS);
            match *parsed {
                stl::Line::Blank => {}
                stl::Line::Parameter { name, actual, .. } => {
                    let at = At {
                        location: &here,
                        instruction: "CALL",
                        context: &context,
                        role: Role::Block,
                        path: &[],
                        site: None,
                        jump: false,
                    };
                    let access = self.parameter(&at, callee.as_ref(), &called, name, actual);
                    self.statement_operand(scope, &at, actual, access);
                }
                stl::Line::Statement(statement) => {
                    callee = None;
                    let (access, role) = match statement.op {
                        stl::Op::Check { .. } => (Some(Access::Read), Role::Condition),
                        stl::Op::Assign => (Some(Access::Write), Role::Action),
                        stl::Op::Load => (Some(Access::Read), Role::Block),
                        stl::Op::Transfer => (Some(Access::Write), Role::Block),
                        stl::Op::Update => (Some(Access::ReadWrite), Role::Block),
                        stl::Op::Other => (Some(Access::Unknown), Role::Block),
                        stl::Op::Jump | stl::Op::Register | stl::Op::Nothing | stl::Op::Call => {
                            (None, Role::Block)
                        }
                    };
                    let at = At {
                        location: &here,
                        instruction: statement.word,
                        context: &context,
                        role: if step.is_some() { role } else { Role::Block },
                        path: &[],
                        site: step,
                        jump: false,
                    };
                    if statement.op == stl::Op::Call {
                        callee = self.statement_call(scope, &at, statement.operand);
                        called = clip(statement.operand, CONTEXT_CHARS);
                    } else if let Some(access) = access {
                        self.statement_operand(scope, &at, statement.operand, access);
                    }
                    if let (Some(_), Some((_, steps))) = (step, open.as_mut()) {
                        let place = steps.len() as u32;
                        steps.push(Step {
                            mnemonic: statement.word.to_string(),
                            text: context.clone(),
                            role,
                            negated: statement.op == stl::Op::Check { negated: true },
                            x: place,
                            y: place,
                            uses: std::mem::take(&mut self.step_uses),
                        });
                    }
                }
            }
        }
        self.close_string(location, open.take());
    }

    /// Files a finished logic string as a row for the power-flow questions.
    fn close_string(&mut self, location: &Location, string: Option<(usize, Vec<Step>)>) {
        let Some((_, steps)) = string else { return };
        let analysed = steps.len() <= MAX_FLOW_STEPS;
        self.index.rungs.push(RungRow {
            location: location.clone(),
            steps,
            analysed,
        });
    }

    /// The tags in the operand of a statement. The operation's access is
    /// that of the operand itself; a tag inside an address in square
    /// brackets (`DBW [#pointer]`) is read, whatever happens at the address.
    fn statement_operand(&mut self, scope: Scope<'_>, at: &At<'_>, operand: &str, access: Access) {
        let mut lexer = Lexer::new(self.operands);
        for token in lexer.line(operand) {
            let Tok::Path(path) = token else { continue };
            let inside = operand
                .get(..path.at)
                .is_some_and(|before| before.contains('['));
            let access = match (path.at, inside) {
                (0, _) => access,
                (_, true) => Access::Read,
                _ => Access::Unknown,
            };
            let marked = path.local || path.quoted;
            self.record(scope, at, &path, access, marked);
        }
    }

    /// The operand of a `CALL`: a block (and its instance data block), or an
    /// instance of the block's own interface. A block of the project is a
    /// call, not a tag; an instance is read and written.
    fn statement_call(&mut self, scope: Scope<'_>, at: &At<'_>, operand: &str) -> Option<Callee> {
        let mut lexer = Lexer::new(self.operands);
        let mut callee = None;
        for (position, token) in lexer
            .line(operand)
            .into_iter()
            .filter(|token| matches!(token, Tok::Path(_)))
            .enumerate()
        {
            let Tok::Path(path) = token else { continue };
            if self.find(scope, &path).is_some() {
                if let (0, Some(entry)) = (position, self.find(scope, &path)) {
                    callee = self.instance_type(scope, &path);
                    self.instance_call(at, entry, &path);
                }
                self.record(scope, at, &path, Access::ReadWrite, false);
                continue;
            }
            let block = if path.plain && !path.local {
                self.index.names.programs.get(&fold(path.base))
            } else {
                None
            };
            match block {
                Some(owner) if position == 0 => {
                    self.calls.push(Call {
                        from: at.location.clone(),
                        instruction: at.instruction.to_string(),
                        name: path.text.to_string(),
                        kind: CallKind::Program,
                        program: Some(owner.name.clone()),
                        routine: owner.body.clone(),
                    });
                    callee = self.callee_named(path.base);
                }
                // The instance data block of the call, when it is in the
                // project: a block, not a tag.
                Some(_) => {}
                None => {
                    let marked = path.local || path.quoted;
                    self.record(scope, at, &path, Access::Unknown, marked);
                }
            }
        }
        callee
    }

    /// A parameter line under a `CALL`: files the binding, and says how the
    /// connected operand is used. Only the called block's declaration tells
    /// an input from an output; without it the use stays unknown.
    fn parameter(
        &mut self,
        at: &At<'_>,
        callee: Option<&Callee>,
        called: &str,
        name: &str,
        actual: &str,
    ) -> Access {
        let Some(callee) = callee else {
            return Access::Unknown;
        };
        let names = &self.index.names;
        let owner = if callee.in_add_on {
            names.add_ons.get(&callee.key)
        } else {
            names.programs.get(&callee.key)
        };
        let usage = owner
            .and_then(|owner| owner.tags.get(&fold(name)))
            .and_then(|entry| self.index.entries.get(*entry))
            .and_then(|entry| entry.declaration.as_ref())
            .map(|declaration| declaration.usage.clone());
        let access = match usage {
            Some(TagUsage::Input) => Access::Read,
            Some(TagUsage::Output) => Access::Write,
            Some(TagUsage::InOut) => Access::ReadWrite,
            _ => return Access::Unknown,
        };
        if !actual.is_empty() {
            let binding = Binding {
                parameter: name.to_string(),
                actual: clip(actual, CONTEXT_CHARS),
                callee: called.to_string(),
                ..Binding::default()
            };
            self.bind(callee, at, Written::Unsaid, binding);
        }
        access
    }

    fn text_use(&mut self, scope: Scope<'_>, at: &At<'_>, used: &Use<'_>) {
        let path = &used.path;
        match used.kind {
            // An argument of an Add-On Instruction may be one of its
            // outputs; which, the text does not say.
            UseKind::Read
                if used
                    .argument_of
                    .as_ref()
                    .is_some_and(|name| self.index.names.add_ons.contains_key(name)) =>
            {
                self.record(scope, at, path, Access::Unknown, true);
            }
            UseKind::Read => self.record(scope, at, path, Access::Read, true),
            UseKind::Write => self.record(scope, at, path, Access::Write, true),
            UseKind::Unknown => self.record(scope, at, path, Access::Unknown, true),
            UseKind::Routine => self.routine_call(scope, at, path.text),
            UseKind::Call => self.text_call(scope, at, path),
        }
    }

    /// `name(`: a function block instance, a routine, a program or block,
    /// an Add-On Instruction, or a function (which is none of our business).
    fn text_call(&mut self, scope: Scope<'_>, at: &At<'_>, path: &PathTok<'_>) {
        if let Some(entry) = self.find(scope, path) {
            // An instance called as a whole reads and writes its own state;
            // what a method does to it is not known.
            let access = if path.plain {
                Access::ReadWrite
            } else {
                Access::Unknown
            };
            self.record(scope, at, path, access, false);
            self.instance_call(at, entry, path);
            return;
        }
        let name = fold(path.base);
        let target = if path.plain && !path.quoted && self.routine_of(scope, path.base).is_some() {
            let owner = self.owner(scope).map(|o| o.name.clone());
            Some((CallKind::Routine, owner, self.routine_of(scope, path.base)))
        } else if let Some(owner) = self.index.names.programs.get(&name) {
            let routine = match path.member {
                Some(member) => owner.routines.get(&fold(member)).cloned(),
                None => owner.body.clone(),
            };
            Some((CallKind::Program, Some(owner.name.clone()), routine))
        } else if let Some(owner) = self.index.names.add_ons.get(&name).filter(|_| path.plain) {
            Some((
                CallKind::AddOn,
                Some(owner.name.clone()),
                owner.body.clone(),
            ))
        } else if path.quoted && path.plain {
            // A quoted Siemens name followed by `(` is a block call even
            // when the block is not in the file.
            Some((CallKind::Unresolved, None, None))
        } else {
            None
        };
        if let Some((kind, program, routine)) = target {
            self.calls.push(Call {
                from: at.location.clone(),
                instruction: String::new(),
                name: path.text.to_string(),
                kind,
                program,
                routine,
            });
        }
    }

    /// A call through a declared instance: when its type is a program,
    /// block or Add-On Instruction of the project, that is what runs.
    fn instance_call(&mut self, at: &At<'_>, entry: usize, path: &PathTok<'_>) {
        let Some(declaration) = self
            .index
            .entries
            .get(entry)
            .and_then(|e| e.declaration.as_ref())
        else {
            return;
        };
        let type_name = fold(declaration.data_type.trim().trim_matches('"'));
        let (kind, owner) = if let Some(owner) = self.index.names.programs.get(&type_name) {
            (CallKind::Program, owner)
        } else if let Some(owner) = self.index.names.add_ons.get(&type_name) {
            (CallKind::AddOn, owner)
        } else {
            return;
        };
        let routine = match path.member {
            Some(member) if !path.plain => owner.routines.get(&fold(member)).cloned(),
            _ => owner.body.clone(),
        };
        self.calls.push(Call {
            from: at.location.clone(),
            instruction: at.instruction.to_string(),
            name: path.text.to_string(),
            kind,
            program: Some(owner.name.clone()),
            routine,
        });
    }

    // ----- opaque ---------------------------------------------------------

    /// Notes which declared tags are named, as whole words, in content that
    /// is kept as text. Protected content is closed and is not looked at.
    fn opaque(&mut self, scope: Scope<'_>, location: &Location, block: &OpaqueBlock) {
        if block.reason == OpaqueReason::Protected {
            self.index.unread.protected += 1;
            return;
        }
        let mut seen = BTreeSet::new();
        for word in block
            .text
            .split(|c: char| !(c == '_' || c.is_alphanumeric()))
        {
            if word.is_empty() {
                continue;
            }
            let key = fold(word);
            let entry = self
                .owner(scope)
                .and_then(|owner| owner.tags.get(&key))
                .or_else(|| self.index.names.controller.get(&key))
                .copied()
                .or_else(|| self.index.names.globals.get(&key).copied().flatten());
            if let Some(entry) = entry {
                if seen.insert(entry) {
                    if let Some(entry) = self.index.entries.get_mut(entry) {
                        entry.unread_mentions.push(location.clone());
                    }
                }
            }
        }
    }

    // ----- names ----------------------------------------------------------

    fn owner(&self, scope: Scope<'_>) -> Option<&Owner> {
        let names: &Names = &self.index.names;
        if scope.in_add_on {
            names.add_ons.get(scope.key)
        } else {
            names.programs.get(scope.key)
        }
    }

    fn routine_of(&self, scope: Scope<'_>, name: &str) -> Option<String> {
        self.owner(scope)
            .and_then(|owner| owner.routines.get(&fold(name)))
            .cloned()
    }

    fn find(&self, scope: Scope<'_>, path: &PathTok<'_>) -> Option<usize> {
        self.index.names.find(self.owner(scope), path, self.logix)
    }

    fn find_how(&self, scope: Scope<'_>, path: &PathTok<'_>) -> Option<(usize, Via)> {
        self.index
            .names
            .find_how(self.owner(scope), path, self.logix)
    }

    /// Adds one reference. With `create`, a name nothing declares gets an
    /// entry of its own; without, it is dropped.
    fn record(
        &mut self,
        scope: Scope<'_>,
        at: &At<'_>,
        path: &PathTok<'_>,
        access: Access,
        create: bool,
    ) {
        self.record_at_depth(scope, at, path, access, create, 0);
    }

    fn record_at_depth(
        &mut self,
        scope: Scope<'_>,
        at: &At<'_>,
        path: &PathTok<'_>,
        access: Access,
        create: bool,
        depth: usize,
    ) {
        let base = fold(path.base);
        // A keyword, or a bare THIS or SUPER passed along as a value.
        let bare_self = is_self_word(&base) && path.member.is_none() && !path.quoted && !path.local;
        if (path.is_simple() && is_keyword(&base)) || bare_self {
            return;
        }
        let (entry, via) = match self.find_how(scope, path) {
            Some(found) => found,
            None if create && !self.logix && is_return_value(scope, path) => return,
            None if create => {
                let key = undeclared_key(self.owner(scope), path);
                let entry = self.push_entry(TagEntry {
                    name: undeclared_name(path),
                    ..TagEntry::default()
                });
                self.index.names.undeclared.insert(key, entry);
                (entry, named_by(path))
            }
            None => return,
        };
        let reference = Reference {
            member: via.rest(path).to_string(),
            operand: path.text.to_string(),
            location: at.location.clone(),
            instruction: at.instruction.to_string(),
            access,
            context: at.context.to_string(),
            role: at.role,
            path: NodePath::from(at.path),
        };
        if let Some(slot) = self.index.entries.get_mut(entry) {
            slot.references.push(reference);
        }
        if let Some(sites) = self.index.sites.get_mut(entry) {
            sites.push(at.site);
        }
        if at.site.is_some() {
            self.step_uses.push(StepUse {
                entry,
                operand: path.text.to_string(),
                access,
            });
        }
        // Tags inside array indexes are read, whatever happens to the element.
        if depth >= MAX_INDEX_DEPTH {
            return;
        }
        for index in &path.indexes {
            for used in expression_uses(index, self.operands) {
                let (access, create) = match used.kind {
                    UseKind::Call => (Access::Unknown, false),
                    _ => (Access::Read, create),
                };
                self.record_at_depth(scope, at, &used.path, access, create, depth + 1);
            }
        }
    }

    // ----- finishing ------------------------------------------------------

    fn finish(mut self) -> Index {
        self.alias_names();
        self.index.call_graph = crate::calls::graph(
            self.project,
            &self.index.names,
            std::mem::take(&mut self.calls),
        );
        let tag_docs: Vec<Doc> = self
            .index
            .entries
            .iter()
            .map(|entry| {
                let declaration = entry.declaration.as_ref();
                let scope = declaration.map(|d| d.scope.clone()).unwrap_or_default();
                Doc::new(
                    HitKind::Tag,
                    scope.with_detail(entry.name.clone()),
                    &entry.name,
                    declaration.and_then(|d| d.description.as_deref()),
                )
            })
            .collect();
        self.index.docs.extend(tag_docs);
        self.index
    }

    /// Fills [`TagEntry::aliases`]: for each alias tag, its name on the tag
    /// it points at, in name order.
    fn alias_names(&mut self) {
        let mut links: Vec<(usize, String)> = Vec::new();
        for entry in &self.index.entries {
            let Some(declaration) = &entry.declaration else {
                continue;
            };
            let Some(target) = declaration.alias_for.as_deref() else {
                continue;
            };
            let Some(path) = single_path(target, self.operands) else {
                continue;
            };
            let owner = declaration.scope.program.as_deref().and_then(|name| {
                let key = fold(name);
                self.index
                    .names
                    .programs
                    .get(&key)
                    .or_else(|| self.index.names.add_ons.get(&key))
            });
            if let Some(target) = self.index.names.find(owner, &path, self.logix) {
                links.push((target, entry.name.clone()));
            }
        }
        // Sorted, so the same alias name from two scopes is listed once.
        links.sort();
        links.dedup();
        for (target, alias) in links {
            if let Some(entry) = self.index.entries.get_mut(target) {
                if entry.name != alias {
                    entry.aliases.push(alias);
                }
            }
        }
    }
}

/// True for the name a function, method or property accessor assigns its
/// result to: its own name (`Scale := x * 2;` in the function `Scale`, in
/// the method `Scale`, or in the accessor `Scale.Get`). Only asked about
/// names nothing declares.
fn is_return_value(scope: Scope<'_>, path: &PathTok<'_>) -> bool {
    if !path.plain || path.quoted || path.program.is_some() {
        return false;
    }
    let name = fold(path.base);
    let accessor_of = scope.routine.split('.').next().unwrap_or(scope.routine);
    name == scope.routine || name == accessor_of || name == scope.key
}

/// Whether an instruction reads or writes an operand.
///
/// What the reader said comes first (its instruction table, or the pin's
/// direction). Where it said nothing, the instruction's role settles the two
/// clear cases: a condition evaluates its operands, so it reads them, and a
/// coil writes the bit it is drawn on. For any other box the answer stays
/// unknown.
fn access_of(instruction: &Instruction, operand: &Operand) -> Access {
    match operand.effective_access() {
        Access::Unknown => match (instruction.role, instruction.symbol) {
            (Role::Condition, _) => Access::Read,
            (_, Symbol::Coil { .. }) => Access::Write,
            _ => Access::Unknown,
        },
        known => known,
    }
}

/// What a program is, in plain words, for someone who asks about it by name.
fn kind_words(kind: &ProgramKind, convention: Convention) -> String {
    match kind {
        ProgramKind::Program => "program",
        ProgramKind::FunctionBlock => "function block",
        ProgramKind::Function => "function",
        ProgramKind::OrganizationBlock => "organization block",
        ProgramKind::DataBlock if convention == Convention::Iec => "global variable list",
        ProgramKind::DataBlock => "data block",
        ProgramKind::EquipmentPhase => "equipment phase",
        ProgramKind::Sequence => "equipment sequence",
        ProgramKind::Interface => "interface",
        ProgramKind::Other(name) if name.eq_ignore_ascii_case("GVL") => "global variable list",
        ProgramKind::Other(name) => name.as_str(),
    }
    .to_string()
}

/// True for an IEC global variable list whose variables may be named
/// without the list: CODESYS and TwinCAT put them in the global namespace
/// unless the list carries the attribute `qualified_only`. A Siemens data
/// block is not such a list: its members are always written `"DB".member`.
fn is_open_global_list(program: &Program, convention: Convention) -> bool {
    let list = match &program.kind {
        ProgramKind::DataBlock => true,
        ProgramKind::Other(name) => name.eq_ignore_ascii_case("GVL"),
        _ => false,
    };
    convention == Convention::Iec && list && !program.qualified_only
}

fn add_routines(owner: &mut Owner, routines: &[Routine]) {
    for routine in routines {
        owner
            .routines
            .entry(fold(&routine.name))
            .or_insert_with(|| routine.name.clone());
    }
}

/// The routine that runs when a program or block is called: the one that
/// carries its name (an IEC POU body, a TIA block), else its main routine,
/// else its only routine.
fn body_routine(program: &Program) -> Option<String> {
    let own = fold(&program.name);
    if let Some(routine) = program.routines.iter().find(|r| fold(&r.name) == own) {
        return Some(routine.name.clone());
    }
    if let Some(main) = &program.main_routine {
        if let Some(routine) = program
            .routines
            .iter()
            .find(|r| fold(&r.name) == fold(main))
        {
            return Some(routine.name.clone());
        }
    }
    match program.routines.as_slice() {
        [only] => Some(only.name.clone()),
        _ => None,
    }
}

/// Operand positions of Logix instructions that hold a name and never a
/// tag: the routine of a `JSR`, the label of a `JMP` or `LBL`, the class,
/// instance and attribute of a `GSV` or `SSV`. Only consulted for operands a
/// reader left unclassified. `mnemonic` is folded.
fn is_logix_name(mnemonic: &str, position: usize) -> bool {
    match mnemonic {
        "jsr" | "jmp" | "lbl" => position == 0,
        "gsv" | "ssv" => position < 3,
        _ => false,
    }
}
