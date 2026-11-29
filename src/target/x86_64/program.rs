//! Builds a whole executable from an IR module.

use std::collections::HashMap;

use super::arith;
use super::encode::encode;
use super::inst::{Sym, X};
use super::lower::lower_function;
use crate::ir::{
    self, COPY_WORK_BYTES, EQUAL_WORK_BYTES, FREE_LARGE_BYTES, FREE_LISTS_BYTES, Global,
    IO_BUF_BYTES, JSON_WORK_BYTES, Module, NUMBER_BUF_BYTES, RELEASE_WORK_BYTES, SHOW_WORK_BYTES,
    TEST_STATE_BYTES, TRACE_STATE_BYTES,
};
use crate::target::elf::{Image, RODATA_BASE, write};

/// The globals in the order the executable lays them out; `irsim` lays them out the same
/// way (a test in `irsim/memory.rs` checks the order and the sizes).
pub(crate) const GLOBALS: [Global; 20] = [
    Global::HeapNext,
    Global::HeapEnd,
    Global::StackLimit,
    Global::OutLen,
    Global::OutBuf,
    Global::InLen,
    Global::InPos,
    Global::InBuf,
    Global::EntrySp,
    Global::Tables,
    Global::NumBuf,
    Global::TestState,
    Global::TraceState,
    Global::CopyWork,
    Global::EqualWork,
    Global::ShowWork,
    Global::JsonWork,
    Global::FreeLists,
    Global::FreeLarge,
    Global::ReleaseWork,
];

pub(crate) fn global_size(g: Global) -> usize {
    match g {
        Global::NumBuf => NUMBER_BUF_BYTES,
        Global::TestState => TEST_STATE_BYTES,
        Global::TraceState => TRACE_STATE_BYTES,
        Global::CopyWork => COPY_WORK_BYTES,
        Global::EqualWork => EQUAL_WORK_BYTES,
        Global::ShowWork => SHOW_WORK_BYTES,
        Global::JsonWork => JSON_WORK_BYTES,
        Global::FreeLists => FREE_LISTS_BYTES,
        Global::FreeLarge => FREE_LARGE_BYTES,
        Global::ReleaseWork => RELEASE_WORK_BYTES,
        Global::OutBuf | Global::InBuf => IO_BUF_BYTES,
        Global::HeapNext
        | Global::HeapEnd
        | Global::StackLimit
        | Global::EntrySp
        | Global::Tables
        | Global::OutLen
        | Global::InLen
        | Global::InPos => 8,
    }
}

/// The read-only data, laid out by `ir::rodata` as `irsim` does.
fn rodata(m: &Module) -> (Vec<u8>, HashMap<Sym, usize>) {
    let laid = ir::rodata(m, RODATA_BASE);
    let texts = laid.texts.iter().enumerate();
    let descs = laid.descs.iter().enumerate();
    let mut symbols = HashMap::new();
    symbols.extend(texts.map(|(i, o)| (Sym::Text(i as u32), *o)));
    symbols.extend(descs.map(|(i, o)| (Sym::Desc(i as u32), *o)));
    (laid.bytes, symbols)
}

/// One function or helper of the executable, in layout order.
pub struct Assembled {
    pub name: String,
    pub code: Vec<X>,
}

/// Every routine of the executable in the order `executable` encodes them: the module's
/// functions, then the arithmetic helpers.
pub struct Assembly {
    pub routines: Vec<Assembled>,
}

impl Assembly {
    /// The routines' instructions, one after another, as they are encoded.
    pub fn code(&self) -> Vec<X> {
        self.routines
            .iter()
            .flat_map(|r| r.code.iter().cloned())
            .collect()
    }
}

/// Lowers each function and appends the helpers, without encoding anything.
pub fn assemble(m: &Module) -> Result<Assembly, String> {
    let params: HashMap<String, u32> = m
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.params))
        .collect();
    if let Some(f) = m
        .functions
        .iter()
        .find(|f| f.name.starts_with(arith::PREFIX))
    {
        return Err(format!(
            "function {} uses the reserved {} prefix",
            f.name,
            arith::PREFIX
        ));
    }
    let mut routines = Vec::new();
    for f in &m.functions {
        routines.push(Assembled {
            name: f.name.clone(),
            code: lower_function(f, &params)?,
        });
    }
    let mut helpers: Vec<Assembled> = Vec::new();
    for x in arith::helpers() {
        match &x {
            X::Label(l) if arith::ENTRIES.contains(&l.as_str()) => helpers.push(Assembled {
                name: l.clone(),
                code: Vec::new(),
            }),
            _ => {}
        }
        helpers
            .last_mut()
            .ok_or("the arithmetic helpers do not start with a label")?
            .code
            .push(x);
    }
    routines.extend(helpers);
    Ok(Assembly { routines })
}

pub fn executable(m: &Module) -> Result<Vec<u8>, String> {
    image(m, &assemble(m)?.code())
}

/// Encodes `xs` and lays the executable out around them: rodata, globals and the ELF.
pub(super) fn image(m: &Module, xs: &[X]) -> Result<Vec<u8>, String> {
    let code = encode(xs)?;
    let entry = *code
        .labels
        .get("_start")
        .ok_or("the module has no _start function")?;
    let (rodata, symbols) = rodata(m);
    // `TestState`, `TraceState`, `CopyWork`, `EqualWork`, `ShowWork`, `JsonWork`, `FreeLists` and
    // `FreeLarge` and `ReleaseWork` are the last globals, so leaving one out moves no other one. Only an
    // executable that uses one lays it out; a program that never copies, compares or shows a
    // record or list stays as M3 laid it out.
    let uses = |global| {
        m.functions
            .iter()
            .flat_map(|f| &f.body)
            .any(|i| matches!(i, ir::Inst::AddressOf(_, ir::Data::Global(g)) if *g == global))
    };
    let (uses_test_state, uses_trace_state) = (uses(Global::TestState), uses(Global::TraceState));
    let (uses_copy_work, uses_equal_work) = (uses(Global::CopyWork), uses(Global::EqualWork));
    let (uses_show_work, uses_json_work) = (uses(Global::ShowWork), uses(Global::JsonWork));
    let (uses_free_lists, uses_free_large) = (uses(Global::FreeLists), uses(Global::FreeLarge));
    let uses_release_work = uses(Global::ReleaseWork);
    let mut globals = HashMap::new();
    let mut data_size = 0;
    for g in GLOBALS {
        let unused = match g {
            Global::TestState => !uses_test_state,
            Global::TraceState => !uses_trace_state,
            Global::CopyWork => !uses_copy_work,
            Global::EqualWork => !uses_equal_work,
            Global::ShowWork => !uses_show_work,
            Global::JsonWork => !uses_json_work,
            Global::FreeLists => !uses_free_lists,
            Global::FreeLarge => !uses_free_large,
            Global::ReleaseWork => !uses_release_work,
            _ => false,
        };
        if unused {
            continue;
        }
        globals.insert(g, data_size);
        data_size += global_size(g);
    }
    write(&Image {
        code: code.bytes,
        entry,
        fixups: code.fixups,
        rodata,
        symbols,
        data_size,
        globals,
    })
}
