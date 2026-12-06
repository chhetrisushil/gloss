//! The data layout every backend shares: the order and size of the globals.

use crate::ir::{
    EQUAL_WORK_BYTES, FREE_LARGE_BYTES, FREE_LISTS_BYTES, Global, IO_BUF_BYTES, JSON_WORK_BYTES,
    NUMBER_BUF_BYTES, RELEASE_WORK_BYTES, SHOW_WORK_BYTES, TEST_STATE_BYTES, TRACE_STATE_BYTES,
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
