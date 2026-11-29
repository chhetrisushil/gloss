//! The leak check (P12): every block `alloc` hands out and `free` takes is recorded, and at an
//! exit with status 0 the blocks reached from the roots, walked by descriptor, must be exactly
//! the live ones.

use super::machine::Machine;
use crate::ir::{Data, Desc, Global, Module};
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub struct Heap {
    live: BTreeSet<u64>,
    ever: BTreeSet<u64>,
    double_frees: usize,
    pub verdict: Option<String>,
}

impl Heap {
    pub fn allocated(&mut self, addr: u64) {
        if addr != 0 {
            self.live.insert(addr);
            self.ever.insert(addr);
        }
    }

    pub fn freed(&mut self, addr: u64) {
        if !self.live.remove(&addr) {
            self.double_frees += 1;
        }
    }
}

/// What a word holds, so the walk knows what it points to.
#[derive(Clone)]
enum Kind {
    /// A number or truth: not an address.
    Scalar,
    /// A block with nothing in it to follow: a text, a box, a runtime buffer.
    Block,
    /// A record, by descriptor index.
    Record(u32),
    /// A list (header, items block, items) of this kind.
    List(Box<Kind>),
}

fn kind(m: &Module, desc: u32) -> Kind {
    match &m.descs[desc as usize] {
        Desc::Number | Desc::Truth => Kind::Scalar,
        Desc::Text => Kind::Block,
        Desc::Record { .. } => Kind::Record(desc),
        Desc::List(item) => Kind::List(Box::new(kind(m, *item))),
        // A `Maybe` is its inner block, but a number's or truth's is a one-word box.
        Desc::Maybe(inner) => match kind(m, *inner) {
            Kind::Scalar => Kind::Block,
            other => other,
        },
    }
}

struct Walk<'a> {
    machine: &'a Machine<'a>,
    heap: &'a Heap,
    reached: BTreeSet<u64>,
}

impl Walk<'_> {
    fn word(&self, addr: u64) -> u64 {
        self.machine.memory.read(addr) as u64
    }

    fn known(&self, addr: u64) -> bool {
        self.heap.ever.contains(&addr)
    }

    fn visit(&mut self, root: u64, kind: Kind) {
        let mut pending = vec![(root, kind)];
        while let Some((addr, kind)) = pending.pop() {
            if matches!(kind, Kind::Scalar) || addr == 0 || !self.known(addr) {
                continue;
            }
            // A freed block holds garbage, so it is reached but never followed.
            if !self.reached.insert(addr) || !self.heap.live.contains(&addr) {
                continue;
            }
            match kind {
                Kind::Scalar | Kind::Block => {}
                Kind::Record(d) => {
                    let Desc::Record { fields, .. } = &self.machine.module.descs[d as usize] else {
                        continue;
                    };
                    for (i, (_, field)) in fields.iter().enumerate() {
                        let value = self.word(addr + 8 * i as u64);
                        pending.push((value, super::heap::kind(self.machine.module, *field)));
                    }
                }
                Kind::List(item) => {
                    let (count, items) = (self.word(addr), self.word(addr + 16));
                    pending.push((items, Kind::Block));
                    if self.heap.live.contains(&items) {
                        for i in 0..count.min(1 << 24) {
                            pending.push((self.word(items + 8 * i), (*item).clone()));
                        }
                    }
                }
            }
        }
    }
}

/// Compares the blocks reached from the roots with the live ones.
pub fn heap_check(machine: &Machine) -> Result<(), String> {
    let Some(heap) = &machine.heap else {
        return Ok(());
    };
    let mut walk = Walk {
        machine,
        heap,
        reached: BTreeSet::new(),
    };
    let global = |g| walk.word(machine.memory.address_of(Data::Global(g)));
    let work: Vec<u64> = [
        Global::CopyWork,
        Global::EqualWork,
        Global::ShowWork,
        Global::JsonWork,
        Global::ReleaseWork,
    ]
    .map(global)
    .to_vec();
    let state = machine.memory.address_of(Data::Global(Global::TestState));
    let (shown, answers) = (
        walk.word(state + 8 * u64::from(crate::runtime::SHOWN)),
        walk.word(state + 8 * u64::from(crate::runtime::ANSWERS)),
    );
    for list in work {
        walk.visit(list, Kind::List(Box::new(Kind::Scalar)));
    }
    walk.visit(shown, Kind::Block);
    walk.visit(answers, Kind::List(Box::new(Kind::Block)));
    let leaked = heap.live.difference(&walk.reached).count();
    let held = walk
        .reached
        .iter()
        .filter(|a| !heap.live.contains(a))
        .count();
    let held = held + heap.double_frees;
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
