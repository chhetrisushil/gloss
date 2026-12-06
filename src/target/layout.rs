//! The data layout every backend shares: the order and size of the globals.

use std::collections::HashMap;

use super::Sym;
use super::elf::RODATA_BASE;
use crate::ir::{
    Data, EQUAL_WORK_BYTES, FREE_LARGE_BYTES, FREE_LISTS_BYTES, Global, IO_BUF_BYTES, Inst,
    JSON_WORK_BYTES, Module, NUMBER_BUF_BYTES, RELEASE_WORK_BYTES, SHOW_WORK_BYTES,
    TEST_STATE_BYTES, TRACE_STATE_BYTES,
};

/// The globals in the order the executable lays them out; `irsim` lays them out the same
/// way (a test in `irsim/memory.rs` checks the order and the sizes).
pub(crate) const GLOBALS: [Global; 19] = [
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
    Global::EqualWork,
    Global::ShowWork,
    Global::JsonWork,
    Global::FreeLists,
    Global::FreeLarge,
    Global::ReleaseWork,
];

/// The read-only data, laid out by `ir::rodata` as `irsim` does.
pub(crate) fn rodata(m: &Module) -> (Vec<u8>, HashMap<Sym, usize>) {
    let laid = crate::ir::rodata(m, RODATA_BASE);
    let texts = laid.texts.iter().enumerate();
    let descs = laid.descs.iter().enumerate();
    let mut symbols = HashMap::new();
    symbols.extend(texts.map(|(i, o)| (Sym::Text(i as u32), *o)));
    symbols.extend(descs.map(|(i, o)| (Sym::Desc(i as u32), *o)));
    (laid.bytes, symbols)
}

/// The offset of each global in the zeroed data segment, and the segment's size.
/// `TestState`, `TraceState`, `EqualWork`, `ShowWork`, `JsonWork`, `FreeLists`,
/// `FreeLarge` and `ReleaseWork` are the last globals, so leaving one out moves no other
/// one. Only an executable that uses one lays it out; a program that never compares
/// or shows a record or list stays as M3 laid it out.
pub(crate) fn data_layout(m: &Module) -> (HashMap<Global, usize>, usize) {
    let uses = |global| {
        m.functions
            .iter()
            .flat_map(|f| &f.body)
            .any(|i| matches!(i, Inst::AddressOf(_, Data::Global(g)) if *g == global))
    };
    let mut globals = HashMap::new();
    let mut data_size = 0;
    for g in GLOBALS {
        let optional = matches!(
            g,
            Global::TestState
                | Global::TraceState
                | Global::EqualWork
                | Global::ShowWork
                | Global::JsonWork
                | Global::FreeLists
                | Global::FreeLarge
                | Global::ReleaseWork
        );
        if optional && !uses(g) {
            continue;
        }
        globals.insert(g, data_size);
        data_size += global_size(g);
    }
    (globals, data_size)
}

pub(crate) fn global_size(g: Global) -> usize {
    match g {
        Global::NumBuf => NUMBER_BUF_BYTES,
        Global::TestState => TEST_STATE_BYTES,
        Global::TraceState => TRACE_STATE_BYTES,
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
