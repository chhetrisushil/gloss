//! The leak check (P12): every block `alloc` hands out and `free` takes is recorded, and at an
//! exit with status 0 the live blocks must be exactly the ones reached from the roots.

use super::machine::Machine;
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub struct Heap {
    live: BTreeSet<u64>,
    double_frees: usize,
    pub verdict: Option<String>,
}

impl Heap {
    pub fn allocated(&mut self, addr: u64) {
        if addr != 0 {
            self.live.insert(addr);
        }
    }

    /// A block given back that is not live was freed before.
    pub fn freed(&mut self, addr: u64) {
        if !self.live.remove(&addr) {
            self.double_frees += 1;
        }
    }
}

/// Compares the blocks reached from the roots with the live ones. No root is walked yet, so
/// every live block counts as leaked.
pub fn heap_check(machine: &Machine) -> Result<(), String> {
    let Some(heap) = &machine.heap else {
        return Ok(());
    };
    let (leaked, held) = (heap.live.len(), heap.double_frees);
    if leaked == 0 && held == 0 {
        return Ok(());
    }
    Err(format!(
        "heap check: {leaked} blocks leaked, {held} freed while still held"
    ))
}

impl Machine<'_> {
    /// Runs the check at an exit with status 0; the first complaint is kept.
    pub fn finish_heap(&mut self) {
        if let Err(message) = heap_check(self) {
            if let Some(heap) = &mut self.heap {
                heap.verdict.get_or_insert(message);
            }
        }
    }
}
