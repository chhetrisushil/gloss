//! Lowering: the checked program and its `TypeInfo` become a Gloss IR module.

mod boxes;
mod cond;
mod copy;
mod count;
mod expr;
mod fail;
#[cfg(test)]
mod fail_file_tests;
#[cfg(test)]
mod fix_tests;
mod list;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod multi_tests;
mod notes;
mod nothing;
mod path;
mod record;
mod stmt;
mod table;
#[cfg(test)]
mod teardown_tests;
#[cfg(test)]
mod temp_tests;
mod test;
#[cfg(test)]
mod test_files_tests;
#[cfg(test)]
mod test_sites_tests;
#[cfg(test)]
mod tests;
mod trace;
#[cfg(test)]
mod trace_nested_tests;
#[cfg(test)]
mod unique_tests;

use std::collections::BTreeMap;

use crate::ast::program::{FeatureDecl, Program, TableDecl};
use crate::check::{LoopVar, Ty, TypeInfo};
use crate::diag::Diagnostic;
use crate::ir::{Data, Function, Global, Inst, Label, Module, Reg};
use crate::program::key;
use crate::program::load::{Loaded, Unit, unit_used};
use crate::runtime;
use crate::source::Source;

pub(crate) use fail::spell_invisible;
pub use notes::{FailNote, FunctionNotes, Notes};

/// What a lowering is for: the program as it runs, the test executable `gloss test` builds
/// (line stores, the driver, pretend files and the test statements `expect`, `input`,
/// `shown`), or the executable `gloss trace` runs (the real program with its own `_start`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Real,
    Test,
    Trace,
}

/// What a `for each ... in` loop walks, kept while its body is lowered. The loop variable's slot
/// holds the address of its item's slot (D71), re-derived from this at every use (P11): the walk
/// holds no list or item address across statements, because a `unique` in the body may have
/// replaced the block it pointed into.
#[derive(Clone)]
pub struct Walk {
    /// The walked list as written.
    pub list: crate::ast::Expr,
    /// The same path as a target, for a change through the loop variable, which makes each
    /// step unique like any other change.
    pub path: crate::ast::stmt::Target,
    /// The hidden slot that holds the zero-based position of the current item.
    pub at: u32,
}

/// What a lowering reads: every file of the program, which of them is being lowered, and the
/// checker's findings.
#[derive(Clone, Copy)]
pub(crate) struct Context<'a> {
    pub units: &'a [Unit],
    /// The main file's name, as another file writes it after `of`.
    pub main: &'a str,
    /// The index of the file being lowered.
    pub unit: usize,
    pub types: &'a TypeInfo,
    /// Every table of the program, with its file, in slot order (`tables_of`).
    pub tables: &'a [(usize, &'a TableDecl)],
}

impl<'a> Context<'a> {
    /// Does `name`, written in the file being lowered with `file` after it or not, name a
    /// feature (and not a table)?
    pub fn names_feature(&self, name: &str, file: Option<&str>) -> bool {
        let there = &self.units[self.unit_in(file)].program;
        there.features().any(|f| f.name == name)
    }

    pub fn src(&self) -> &'a Source {
        &self.units[self.unit].src
    }

    /// An error at `line` of the file being lowered, tagged with that file when it is not the
    /// main one, so its source line is not taken for the main file's.
    pub fn error(&self, line: u32, message: &str) -> Diagnostic {
        let d = Diagnostic::error(self.src(), line, message);
        match &self.units[self.unit].path {
            Some(path) => d.in_file(self.unit as u32, path),
            None => d,
        }
    }

    /// The same program, lowering file `unit`.
    pub fn in_unit(self, unit: usize) -> Self {
        Context { unit, ..self }
    }

    /// The key of the feature `name`, written in the file being lowered with `file` after it
    /// or not. The checker has accepted the reference, so a named file is a used one.
    pub fn feature_key(&self, name: &str, file: Option<&str>) -> String {
        key(self.units[self.unit_in(file)].path.as_deref(), name)
    }

    /// The index of the file a reference written in the file being lowered names with `file`
    /// after it, or the file itself when it names none.
    pub fn unit_in(&self, file: Option<&str>) -> usize {
        self.unit_from(self.unit, file)
    }

    /// Like `unit_in`, for a reference written in file `from`.
    pub fn unit_from(&self, from: usize, file: Option<&str>) -> usize {
        match file {
            None => from,
            Some(p) => unit_used(self.units, self.main, from, p)
                .expect("the checker accepted the file this reference names"),
        }
    }
}

/// What lowering one feature needs: the module for its texts, the routines it calls, and
/// the code so far.
pub(crate) struct Lowerer<'a> {
    pub module: &'a mut Module,
    pub mode: Mode,
    pub cx: Context<'a>,
    pub called: Vec<String>,
    pub body: Vec<Inst>,
    pub types: &'a TypeInfo,
    /// Slot numbers by variable name; inputs are read with `LoadArg` by position.
    pub slots: BTreeMap<String, u32>,
    /// The type of each variable and loop variable.
    pub vars: BTreeMap<String, crate::check::Ty>,
    pub inputs: Vec<String>,
    pub labels: u32,
    pub fails: Vec<fail::Fail>,
    /// The source line of the statement being lowered.
    pub line: u32,
    /// The `skip` and `stop` targets of the loops being lowered, innermost last.
    pub loops: Vec<(Label, Label)>,
    /// Hidden slots made so far, numbered after the named ones: the frame's high-water mark.
    pub temps: u32,
    /// The hidden slots handed out by the statements being lowered, and whether each is a hold
    /// slot (`new_hold`). A statement gives its own back when it ends.
    pub scope_temps: Vec<(u32, bool)>,
    /// Slots given back, by kind: a plain slot may hold anything, so only a statement that
    /// writes a slot before it reads it takes one. A hold slot is always zero outside the
    /// statement that holds a value in it (`release_pending` clears it), as a fresh one is.
    pub free_plain: Vec<u32>,
    pub free_hold: Vec<u32>,
    /// Owned values a reader is looking at, in hidden slots, released once it is done (P6).
    pub pending: Vec<(u32, Ty)>,
    /// The slot and declared type of each variable that holds a block, released by `teardown`.
    /// Inputs and loop variables are not here: the caller and the loop own those.
    pub heap_slots: Vec<(u32, Ty)>,
    /// A trace build's "made" flag slot of each variable: 0 until a `set` or `ask` makes it
    /// (frames start zeroed), 1 after. Empty outside a trace build.
    pub made: BTreeMap<String, u32>,
    /// Records whose descriptors are being built, with the index a self-reference reserved.
    pub describing: Vec<(String, Option<u32>)>,
    /// The walks of the `for each ... in` loops being lowered, by loop variable.
    pub walks: BTreeMap<String, Walk>,
    /// The hidden slot that holds the value of an expression a walk worked out once, by its id:
    /// an index of its path, or the root of a list that no name holds. Lowering such an
    /// expression loads the slot.
    pub fixed: BTreeMap<u32, u32>,
    /// Owned hidden slots that stand for a variable in a path: the root of a walked list that
    /// no name holds, under a made-up name no program can write.
    pub temp_roots: BTreeMap<String, (u32, Ty)>,
    /// The hidden slot that holds the value of an item position already worked out, by the
    /// position's expression id: a path's positions are all worked out before any container on
    /// it is loaded, so a call in one cannot leave a freed block loaded. `item_address` takes
    /// its entry.
    pub positions: BTreeMap<u32, u32>,
    /// The hidden slots that hold the whole item number of each item step `place` followed,
    /// outermost first, for a trace build's `positions`. A caller clears it before `place` and
    /// takes it after; the slots are its statement's temps, freed with them.
    pub path_items: Vec<u32>,
}

impl Lowerer<'_> {
    /// A hidden slot, for a value a statement keeps while it runs. It is the statement's until
    /// the statement ends, and then another may take it, so it must be written before it is read.
    pub fn new_temp(&mut self) -> u32 {
        let slot = self.free_plain.pop().unwrap_or_else(|| self.fresh_slot());
        self.scope_temps.push((slot, false));
        slot
    }

    /// A hidden slot for an owned value that `release_pending` lets go of. It reads 0 until the
    /// value is stored, so a path that skips the store releases nothing; only slots that held
    /// such values are given back for it.
    pub fn new_hold(&mut self) -> u32 {
        let slot = self.free_hold.pop().unwrap_or_else(|| self.fresh_slot());
        self.scope_temps.push((slot, true));
        slot
    }

    fn fresh_slot(&mut self) -> u32 {
        self.temps += 1;
        self.slots.len() as u32 + self.temps
    }

    /// Gives back the hidden slots handed out since `base` (a length of `scope_temps`), and
    /// forgets what pointed at them.
    pub fn free_temps(&mut self, base: usize) {
        for (slot, hold) in self.scope_temps.split_off(base) {
            if hold {
                self.free_hold.push(slot);
            } else {
                self.free_plain.push(slot);
            }
            self.fixed.retain(|_, s| *s != slot);
            self.positions.retain(|_, s| *s != slot);
            self.temp_roots.retain(|_, (s, _)| *s != slot);
        }
    }

    /// Starts the code of the statement on `line`. A test build also stores the line in the
    /// test state, where the shown buffer's allocations read it; `a` and `b` are free here.
    pub fn mark_line(&mut self, line: u32) {
        self.line = line;
        self.emit(Inst::Line(line));
        self.store_line();
    }

    /// The current line as the runtime is given it (P16): packed with the index of the file
    /// being lowered, which the main file's lines leave as they are.
    pub fn line_const(&self) -> i64 {
        self.pack(self.line)
    }

    /// `line` of the file being lowered, packed as `line_const` does.
    pub fn pack(&self, line: u32) -> i64 {
        debug_assert!(line <= 0xF_FFFF, "line {line} does not fit in 20 bits");
        debug_assert!(
            (self.cx.unit as u64) < 1 << 43,
            "unit {} does not fit above the line",
            self.cx.unit
        );
        ((self.cx.unit as i64) << 20) | i64::from(line)
    }

    /// In a test build, stores the line being lowered in the test state (see `mark_line`).
    fn store_line(&mut self) {
        match self.mode {
            Mode::Test => {
                self.emit(Inst::Const(Reg::A, self.line_const()));
                self.emit(Inst::AddressOf(Reg::B, Data::Global(Global::TestState)));
                self.emit(Inst::Store {
                    base: Reg::B,
                    offset: runtime::CURRENT_LINE as i32 * 8,
                    from: Reg::A,
                });
            }
            Mode::Real | Mode::Trace => {}
        }
    }

    /// After a call returns, a test build takes back the line word the callee moved, keeping
    /// the result in `a` (`b` is the callee's to clobber).
    pub fn restore_line(&mut self) {
        match self.mode {
            Mode::Test => {
                self.emit(Inst::Push(Reg::A));
                self.store_line();
                self.emit(Inst::Pop(Reg::A));
            }
            Mode::Real | Mode::Trace => {}
        }
    }

    pub fn emit(&mut self, inst: Inst) {
        self.body.push(inst);
    }

    /// Calls a runtime routine, noting it so the runtime brings it in.
    pub fn call(&mut self, name: &str) {
        if !self.called.iter().any(|c| c == name) {
            self.called.push(name.to_string());
        }
        self.emit(Inst::Call(name.to_string()));
    }

    /// Puts the address of the text `bytes` in `a`.
    pub fn text_address(&mut self, bytes: &[u8]) {
        let k = self.module.text(bytes);
        self.emit(Inst::AddressOf(Reg::A, crate::ir::Data::Text(k)));
    }

    /// Pushes the address of the text `bytes`.
    pub fn push_text(&mut self, bytes: &[u8]) {
        self.text_address(bytes);
        self.emit(Inst::Push(Reg::A));
    }
}

/// The name of the IR function for the feature with key `key`; the prefix keeps it clear of
/// runtime names.
fn function_name(key: &str) -> String {
    format!("f_{key}")
}

impl<'a> Lowerer<'a> {
    /// A lowerer for a function whose variables are `vars` and `loops`, reading `inputs` by
    /// position.
    fn new(
        (module, mode): (&'a mut Module, Mode),
        cx: Context<'a>,
        (vars, loops): (&[(String, Ty, u32)], &[LoopVar]),
        inputs: Vec<String>,
    ) -> Self {
        let slots = assign_slots(vars, loops);
        let types = cx.types;
        let mut l = Lowerer {
            module,
            mode,
            cx,
            called: Vec::new(),
            body: vec![Inst::Enter(slots.len() as u32)],
            types,
            slots,
            vars: variable_types(vars),
            inputs,
            labels: 0,
            fails: Vec::new(),
            line: 0,
            loops: Vec::new(),
            temps: 0,
            scope_temps: Vec::new(),
            free_plain: Vec::new(),
            free_hold: Vec::new(),
            pending: Vec::new(),
            heap_slots: Vec::new(),
            made: BTreeMap::new(),
            describing: Vec::new(),
            walks: BTreeMap::new(),
            fixed: BTreeMap::new(),
            temp_roots: BTreeMap::new(),
            positions: BTreeMap::new(),
            path_items: Vec::new(),
        };
        let heap = |ty: &Ty| matches!(ty, Ty::Text | Ty::Record(_) | Ty::List(_) | Ty::Maybe(_));
        for (name, ty, _) in vars {
            if heap(ty) && !loops.iter().any(|v| v.name == *name) {
                l.heap_slots.push((l.slots[name], ty.clone()));
            }
        }
        if mode == Mode::Trace {
            for (name, ..) in vars {
                let flag = l.new_temp();
                l.made.insert(name.clone(), flag);
            }
        }
        l
    }

    /// Ends the function: the failure blocks, the frame (the named slots and the hidden
    /// ones) and the routines it called, added to `called`. Gives the slot count and body.
    fn finish(mut self, called: &mut Vec<String>) -> (u32, Vec<Inst>) {
        self.emit_fails();
        let count = self.slots.len() as u32 + self.temps;
        self.body[0] = Inst::Enter(count);
        for name in self.called {
            if !called.contains(&name) {
                called.push(name);
            }
        }
        (count, self.body)
    }
}

fn lower_feature(
    (module, mode): (&mut Module, Mode),
    context: Context,
    feature: &FeatureDecl,
    called: &mut Vec<String>,
    notes: Option<&mut Notes>,
) -> Result<Function, Diagnostic> {
    let types = context.types;
    let feature_key = context.feature_key(&feature.name, None);
    let info = types.features.get(&feature_key);
    let (vars, loops) = info.map_or((&[][..], &[][..]), |i| (&i.vars[..], &i.loops[..]));
    let inputs = feature.needs.iter().map(|i| i.name.clone()).collect();
    let mut l = Lowerer::new((module, mode), context, (vars, loops), inputs);
    l.stmts(&feature.body)?;
    if info.is_some_and(|i| !i.gives.is_empty()) {
        l.fall_off_end(&feature.name, feature.line);
    } else {
        l.emit(Inst::Line(feature.line));
        // The releases at the end report the feature's line, not the last statement's.
        l.line = feature.line;
        l.teardown();
        l.emit(Inst::Return);
    }
    let name = function_name(&feature_key);
    if let Some(notes) = notes {
        notes.functions.insert(
            name.clone(),
            FunctionNotes {
                feature: feature.name.clone(),
                file: context.units[context.unit].path.clone(),
                line: feature.line,
                slots: l.slots.iter().map(|(n, k)| (*k, n.clone())).collect(),
                inputs: l.inputs.clone(),
                fails: l
                    .fails
                    .iter()
                    .map(|f| (f.label_number(), f.note()))
                    .collect(),
            },
        );
    }
    let (slots, body) = l.finish(called);
    Ok(Function {
        name,
        params: feature.needs.len() as u32,
        slots,
        body,
    })
}

/// Fills in every `StackCheck`: the callee's frame is `8 * (slots + 3)` bytes (a return
/// address, a saved frame pointer, a saved `b` and the slots), plus 64 for the helpers that
/// run below it (M2-R12). The callee's hidden slots are known only after it is lowered.
/// The deeper chains of runtime helpers (a trace build's `json_value` or failure message
/// writing: about 550 bytes of frames and arguments at most, measured in task 6) run in the
/// `STACK_MARGIN` of 64 KiB that `stack_limit` leaves below the checked limit, not in these 64
/// bytes, so the margin needs no change for trace builds.
fn size_stack_checks(module: &mut Module) {
    let slots: BTreeMap<String, u32> = module
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.slots))
        .collect();
    for f in &mut module.functions {
        // A trace build writes the `enter` event between a check and its call, so the check
        // belongs to the next call of a user feature, whatever lies between (runtime calls).
        let mut open: Option<usize> = None;
        for i in 0..f.body.len() {
            match &f.body[i] {
                Inst::StackCheck { .. } => open = Some(i),
                Inst::Call(name) if name.starts_with("f_") => {
                    if let Some(check) = open.take() {
                        let bytes = 8 * (slots[name] + 3) + 64;
                        if let Inst::StackCheck { bytes: b, .. } = &mut f.body[check] {
                            *b = bytes;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// The type of each variable in `vars`. A loop variable gets its type while its loop's body
/// is lowered (`loop_body`), because two loops may reuse a name with different types.
fn variable_types(vars: &[(String, Ty, u32)]) -> BTreeMap<String, Ty> {
    vars.iter()
        .map(|(n, ty, _)| (n.clone(), ty.clone()))
        .collect()
}

/// Slots are numbered from 1: variables first, then loop variables. A name gets one slot, so
/// two loops that use the same name share it; the count is the number of unique variable and
/// loop names, inputs excluded (they are read with `LoadArg`).
fn assign_slots(vars: &[(String, Ty, u32)], loops: &[LoopVar]) -> BTreeMap<String, u32> {
    let mut slots = BTreeMap::new();
    let names = vars
        .iter()
        .map(|v| &v.0)
        .chain(loops.iter().map(|l| &l.name));
    for name in names {
        let next = slots.len() as u32 + 1;
        slots.entry(name.clone()).or_insert(next);
    }
    slots
}

/// `permissions_text`: leaves in `a` the address of text `text`, the program's permission list.
fn permissions_text(text: u32) -> Function {
    Function {
        name: "permissions_text".to_string(),
        params: 0,
        slots: 0,
        body: vec![
            Inst::Enter(0),
            Inst::AddressOf(Reg::A, Data::Text(text)),
            Inst::Return,
        ],
    }
}

/// A program of the one file `program`, read from `src`, as the loader would give it.
fn single(program: &Program, src: &Source) -> Loaded {
    Loaded {
        main_name: "main.gloss".to_string(),
        units: vec![Unit {
            path: None,
            src: src.clone(),
            written: src.clone(),
            program: program.clone(),
        }],
    }
}

/// Lowers a checked program to an IR module, with the runtime it reaches.
pub fn lower(program: &Program, types: &TypeInfo, src: &Source) -> Result<Module, Diagnostic> {
    lower_units(&single(program, src), types)
}

/// `lower` for a program of one or more files.
pub fn lower_units(loaded: &Loaded, types: &TypeInfo) -> Result<Module, Diagnostic> {
    lower_explained_units(loaded, types).map(|(m, _)| m)
}

/// `lower`, and the names `gloss explain` shows: each feature's slots and inputs.
pub fn lower_explained(
    program: &Program,
    types: &TypeInfo,
    src: &Source,
) -> Result<(Module, Notes), Diagnostic> {
    lower_explained_units(&single(program, src), types)
}

/// `lower_explained` for a program of one or more files.
pub fn lower_explained_units(
    loaded: &Loaded,
    types: &TypeInfo,
) -> Result<(Module, Notes), Diagnostic> {
    let mut notes = Notes::default();
    let module = lower_program(loaded, types, Mode::Real, Some(&mut notes))?;
    Ok((module, notes))
}

/// Lowers a checked program for `gloss test`: every feature, and each test body as `t_<i>`.
pub fn lower_tests(
    program: &Program,
    types: &TypeInfo,
    src: &Source,
) -> Result<Module, Diagnostic> {
    lower_tests_units(&single(program, src), types)
}

/// `lower_tests` for a program of one or more files.
pub fn lower_tests_units(loaded: &Loaded, types: &TypeInfo) -> Result<Module, Diagnostic> {
    lower_program(loaded, types, Mode::Test, None)
}

/// Lowers a checked program for `gloss trace`: the real program, with a `_start` of its own.
#[cfg(test)]
pub fn lower_trace(
    program: &Program,
    types: &TypeInfo,
    src: &Source,
) -> Result<Module, Diagnostic> {
    lower_trace_units(&single(program, src), types)
}

/// `lower_trace` for a program of one or more files.
pub fn lower_trace_units(loaded: &Loaded, types: &TypeInfo) -> Result<Module, Diagnostic> {
    lower_program(loaded, types, Mode::Trace, None)
}

/// Lowers `loaded` in `mode`.
fn lower_program(
    loaded: &Loaded,
    types: &TypeInfo,
    mode: Mode,
    mut notes: Option<&mut Notes>,
) -> Result<Module, Diagnostic> {
    let tables = Context::tables_of(&loaded.units);
    let main = Context {
        units: &loaded.units,
        main: &loaded.main_name,
        unit: 0,
        types,
        tables: &tables,
    };
    let mut module = Module::default();
    // A test or trace build has its own `_start`, put in before the runtime's would be.
    let mut called = match mode {
        Mode::Real => vec!["_start".to_string()],
        Mode::Test | Mode::Trace => Vec::new(),
    };
    let context = main;
    for (u, unit) in loaded.units.iter().enumerate() {
        for feature in unit.program.features() {
            let f = lower_feature(
                (&mut module, mode),
                context.in_unit(u),
                feature,
                &mut called,
                notes.as_deref_mut(),
            )?;
            module.functions.push(f);
        }
    }
    match mode {
        Mode::Real => {}
        Mode::Test => {
            let every = loaded.units.iter().enumerate();
            let tests = every.flat_map(|(u, unit)| unit.program.tests().map(move |t| (u, t)));
            for (i, (u, test)) in tests.enumerate() {
                let f = test::lower_test(
                    (&mut module, mode),
                    context.in_unit(u),
                    i,
                    test,
                    &mut called,
                )?;
                module.functions.push(f);
            }
            let driver = test::lower_driver((&mut module, mode), context, &mut called);
            module.functions.extend(driver);
        }
        Mode::Trace => {
            let start = trace::lower_start((&mut module, mode), context, &mut called);
            module.functions.push(start);
        }
    }
    // The runtime's `args_check` is the only caller, and a test or trace executable takes no
    // flags.
    match mode {
        Mode::Real => {
            let list = crate::permissions::render(&crate::permissions::list_units(loaded));
            let text = module.text(list.as_bytes());
            module.functions.push(permissions_text(text));
        }
        Mode::Test | Mode::Trace => {}
    }
    module
        .functions
        .push(table::tables_init(context, &mut called, mode));
    module.table_records = context
        .tables
        .iter()
        .map(|&(u, t)| {
            let record = context.record_key(u, &t.record, t.record_file.as_deref());
            let done = |d: &crate::ir::Desc| matches!(d, crate::ir::Desc::Record { name, .. } if *name == record);
            module.descs.iter().position(done).map(|i| i as u32)
        })
        .collect();
    if loaded.units.len() > 1 {
        let paths: Vec<&str> = loaded.units[1..]
            .iter()
            .map(|u| u.path.as_deref().unwrap_or_default())
            .collect();
        runtime::add_err_file(&mut module, &paths);
        if mode == Mode::Trace {
            runtime::add_trace_source(&mut module, &paths);
        }
    }
    size_stack_checks(&mut module);
    let backend = match mode {
        Mode::Real => runtime::Backend::Real,
        Mode::Test => runtime::Backend::Test,
        Mode::Trace => runtime::Backend::Trace,
    };
    runtime::add_reachable_for(&mut module, &called, backend);
    Ok(module)
}
