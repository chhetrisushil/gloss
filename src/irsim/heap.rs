//! The leak check (P12): every block `alloc` hands out and `free` takes is recorded, and at an
//! exit with status 0 the blocks reached from the roots, walked by descriptor, must be exactly
//! the live ones.

use super::machine::Machine;
use crate::ir::{Data, Desc, Global, Inst, Module};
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

/// How many tables there are and the bytes of an entry, read off `tables_init`: it pushes
/// `entry * n` first and makes one list per table.
fn table_shape(m: &Module) -> Option<(i64, i64)> {
    let body = &m.functions.iter().find(|f| f.name == "tables_init")?.body;
    let lists = body
        .iter()
        .filter(|i| matches!(i, Inst::Call(n) if n == "list_new"));
    let n = lists.count() as i64;
    let first = body.iter().find_map(|i| match i {
        Inst::Const(_, v) => Some(*v),
        _ => None,
    })?;
    (n > 0).then_some((n, first / n))
}

/// The record descriptors a table could hold: those its `load` and `save` pass, or else any.
fn table_records(m: &Module) -> Vec<u32> {
    let table_calls = ["table_read", "pretend_read", "table_save", "pretend_save"];
    let mut found = Vec::new();
    for f in &m.functions {
        let mut last = None;
        for inst in &f.body {
            match inst {
                Inst::AddressOf(_, Data::Desc(d)) => last = Some(*d),
                Inst::Call(n) if table_calls.contains(&n.as_str()) => found.extend(last),
                _ => {}
            }
        }
    }
    if found.is_empty() {
        let record = |(i, d): (usize, &Desc)| matches!(d, Desc::Record { .. }).then_some(i as u32);
        found = m.descs.iter().enumerate().filter_map(record).collect();
    }
    found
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

    /// Whether `row` could be a record of `desc`: it is big enough, and each field that is an
    /// address is 0, a block, or read-only data.
    fn fits(&self, row: u64, desc: u32) -> bool {
        let Desc::Record { fields, .. } = &self.machine.module.descs[desc as usize] else {
            return false;
        };
        let units = self.word(row - 8) >> 32;
        let rodata = |v: u64| (0x1000_0000..0x2000_0000).contains(&v);
        let words = |i: usize| self.word(row + 8 * i as u64);
        units * 8 >= 8 * fields.len() as u64 + 8
            && fields.iter().enumerate().all(|(i, (_, d))| {
                let v = words(i);
                matches!(kind(self.machine.module, *d), Kind::Scalar)
                    || v == 0
                    || self.known(v)
                    || rodata(v)
            })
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

    /// The tables block, each table's list and rows, and in a test build its pretend file.
    fn tables(&mut self) {
        let block = self.word(self.machine.memory.address_of(Data::Global(Global::Tables)));
        let Some((n, entry)) = table_shape(self.machine.module) else {
            return;
        };
        self.visit(block, Kind::Block);
        let candidates = table_records(self.machine.module);
        for i in 0..n as u64 {
            let at = block + entry as u64 * i;
            let list = self.word(at);
            let first = (self.word(list) > 0).then(|| self.word(self.word(list + 16)));
            let row = first
                .and_then(|row| candidates.iter().find(|&&d| self.fits(row, d)))
                .map_or(Kind::Block, |&d| Kind::Record(d));
            self.visit(list, Kind::List(Box::new(row)));
            if entry == 24 {
                self.visit(self.word(at + 16), Kind::Block);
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
    walk.tables();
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
