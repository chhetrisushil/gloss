//! The leak check (P12): every block `alloc` hands out and `free` takes is recorded, and at an
//! exit with status 0 the blocks reached from the roots, walked by descriptor, must be exactly
//! the live ones, and each one's count must be the number of references the walk found to it.
//! A load or store into a block that was freed and not handed out again is an error too.

use super::machine::Machine;
use crate::ir::{Data, Desc, Global, Inst, Module};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
pub struct Heap {
    live: BTreeSet<u64>,
    ever: BTreeSet<u64>,
    /// How many times each block was given back when it was not live.
    double_frees: BTreeMap<u64, usize>,
    /// The blocks freed and not handed out again: the payload's address and the bytes from the
    /// header to the block's end.
    freed_blocks: BTreeMap<u64, u64>,
    /// How many blocks `alloc` handed out.
    pub allocs: usize,
    /// What each run that exited with status 0 got wrong, in the order the runs ended.
    pub complaints: Vec<Complaint>,
}

/// One failed check: the test child it ran in (none for the program itself) and the counts.
#[derive(Clone)]
pub struct Complaint {
    test: Option<String>,
    leaked: usize,
    held: usize,
    miscounted: usize,
}

fn message(leaked: usize, held: usize, miscounted: usize) -> String {
    let base = format!("heap check: {leaked} blocks leaked, {held} freed while still held");
    match miscounted {
        0 => base,
        n => format!("{base}, {n} with a count that is not the number of references"),
    }
}

impl Heap {
    /// The complaints, a line each (a test child's names its test), and when there are several a
    /// last line with the counts summed. `None` when the check passed everywhere.
    pub fn report(&self) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        for c in &self.complaints {
            let line = message(c.leaked, c.held, c.miscounted);
            lines.push(match &c.test {
                Some(name) => {
                    line.replacen("heap check", &format!("heap check in test \"{name}\""), 1)
                }
                None => line,
            });
        }
        if self.complaints.len() > 1 {
            let sum = |f: fn(&Complaint) -> usize| self.complaints.iter().map(f).sum();
            lines.push(message(
                sum(|c| c.leaked),
                sum(|c| c.held),
                sum(|c| c.miscounted),
            ));
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

impl Heap {
    pub fn allocated(&mut self, addr: u64) {
        if addr != 0 {
            self.allocs += 1;
            self.live.insert(addr);
            self.ever.insert(addr);
            self.freed_blocks.remove(&addr);
        }
    }

    /// `allocated`, for a block whose header says it is `bytes` long with its header: when it was
    /// carved off the front of a bigger freed block, the rest is a freed block of its own.
    pub fn allocated_sized(&mut self, addr: u64, bytes: u64) {
        let old = self.freed_blocks.get(&addr).copied();
        self.allocated(addr);
        if let Some(old) = old.filter(|&old| addr != 0 && old > bytes) {
            self.freed_blocks.insert(addr + bytes, old - bytes);
        }
    }

    /// Notes that the block at `addr`, `bytes` long with its header, is freed.
    pub fn freed_range(&mut self, addr: u64, bytes: u64) {
        if addr != 0 && bytes > 0 {
            self.freed_blocks.insert(addr, bytes);
        }
    }

    /// Whether the `len` bytes at `addr` touch a block that is freed and not handed out again.
    pub fn touches_freed(&self, addr: u64, len: u64) -> bool {
        let end = addr.saturating_add(len);
        // A block's header lies before its address, so the nearest block above `addr` may start
        // at it.
        let above = self.freed_blocks.range(addr..).next();
        let below = self.freed_blocks.range(..=addr).next_back();
        let hit = |(&at, &bytes): (&u64, &u64)| at - 8 < end && addr < at - 8 + bytes;
        above.is_some_and(hit) || below.is_some_and(hit)
    }

    pub fn freed(&mut self, addr: u64) {
        if !self.live.remove(&addr) {
            *self.double_frees.entry(addr).or_default() += 1;
        }
    }

    /// A `retain` or `release` of a heap block that is not live: held after it was freed.
    pub fn used(&mut self, addr: u64) {
        if !self.live.contains(&addr) {
            *self.double_frees.entry(addr).or_default() += 1;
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

/// The bytes of a table's entry in the tables block, read off `tables_init` (the first
/// constant it pushes is `entry * n`).
fn entry_bytes(m: &Module) -> Option<u64> {
    let body = &m.functions.iter().find(|f| f.name == "tables_init")?.body;
    let first = body.iter().find_map(|i| match i {
        Inst::Const(_, v) => Some(*v),
        _ => None,
    })?;
    u64::try_from(first / m.table_records.len().max(1) as i64).ok()
}

struct Walk<'a> {
    machine: &'a Machine<'a>,
    heap: &'a Heap,
    reached: BTreeSet<u64>,
    /// How many references to each block the walk found, before it dropped repeats.
    refs: BTreeMap<u64, u64>,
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
            *self.refs.entry(addr).or_default() += 1;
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

    /// The tables block, each table's list and rows (by the descriptor lowering recorded for it),
    /// and in a test build its pretend file.
    fn tables(&mut self) {
        let block = self.word(self.machine.memory.address_of(Data::Global(Global::Tables)));
        let module = self.machine.module;
        let Some(entry) = entry_bytes(module).filter(|_| !module.table_records.is_empty()) else {
            return;
        };
        self.visit(block, Kind::Block);
        for (i, record) in module.table_records.iter().enumerate() {
            let at = block + entry * i as u64;
            let row = record.map_or(Kind::Block, Kind::Record);
            self.visit(self.word(at), Kind::List(Box::new(row)));
            if entry == 24 {
                self.visit(self.word(at + 16), Kind::Block);
            }
        }
    }
}

/// Compares the blocks reached from the roots with the live ones: how many live blocks nothing
/// reaches, and how many blocks are held after being freed (each counted once, however it was
/// found, with a double free counted for each time).
fn counts(machine: &Machine, heap: &Heap) -> (usize, usize, usize) {
    let mut walk = Walk {
        machine,
        heap,
        reached: BTreeSet::new(),
        refs: BTreeMap::new(),
    };
    let global = |g| walk.word(machine.memory.address_of(Data::Global(g)));
    let work: Vec<u64> = [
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
    let freed_reached = |a: &u64| !heap.live.contains(a);
    let held = walk.reached.iter().filter(|a| freed_reached(a)).count();
    let twice: usize = (heap.double_frees.iter())
        .filter(|(a, _)| !(walk.reached.contains(a) && freed_reached(a)))
        .map(|(_, n)| n)
        .sum();
    // A live block's count is its references, except an immortal one, which is never counted.
    let miscounted = (walk.refs.iter())
        .filter(|(a, _)| heap.live.contains(a))
        .filter(|(a, n)| {
            let count = walk.word(**a - 8) & 0xFFFF_FFFF;
            count != crate::runtime::IMMORTAL as u64 && count != **n
        })
        .count();
    (leaked, held + twice, miscounted)
}

/// Fails with the P12 message when the live blocks are not the reached ones.
pub fn heap_check(machine: &Machine) -> Result<(), String> {
    let Some(heap) = &machine.heap else {
        return Ok(());
    };
    match counts(machine, heap) {
        (0, 0, 0) => Ok(()),
        (leaked, held, miscounted) => Err(message(leaked, held, miscounted)),
    }
}

impl Machine<'_> {
    /// The name of the test this process is running: the text in `TestState`'s title word.
    fn test_title(&self) -> Option<String> {
        let state = self.memory.address_of(Data::Global(Global::TestState));
        let title = self
            .memory
            .read(state + 8 * u64::from(crate::runtime::TITLE)) as u64;
        if title == 0 {
            return None;
        }
        let len = self.memory.read(title);
        let bytes = (0..len as u64).map(|i| self.memory.read_byte(title + 8 + i));
        Some(String::from_utf8_lossy(&bytes.collect::<Vec<u8>>()).into_owned())
    }

    /// Runs the check at an exit with status 0 and keeps its complaint, if any.
    pub fn finish_heap(&mut self) {
        let Some(heap) = &self.heap else { return };
        let (leaked, held, miscounted) = counts(self, heap);
        if (leaked, held, miscounted) == (0, 0, 0) {
            return;
        }
        let test = self.test_title();
        if let Some(heap) = &mut self.heap {
            heap.complaints.push(Complaint {
                test,
                leaked,
                held,
                miscounted,
            });
        }
    }
}

/// The instructions that take a block nothing holds.
#[cfg(test)]
fn leak_code(m: &mut Module) -> Vec<Inst> {
    use crate::ir::Reg::A;
    crate::runtime::add_reachable(m, &["alloc".to_string()]);
    let (size, zero) = (Inst::Const(A, 16), Inst::Const(A, 0));
    vec![
        size,
        Inst::Push(A),
        zero,
        Inst::Push(A),
        Inst::Call("alloc".into()),
    ]
}

/// Makes `_start` take a block that nothing holds, so a run that exits with status 0 fails the
/// check: the sweeps' proof that they look at `Outcome::heap`.
#[cfg(test)]
pub(super) fn leak_a_block(m: &mut Module) {
    let make = leak_code(m);
    let start = m.functions.iter_mut().find(|f| f.name == "_start").unwrap();
    start.body.splice(1..1, make);
}

/// Makes every test body (`t_0`, `t_1`, ...) take a block nothing holds before it returns, so
/// the leak is in a forked child and its complaint names the test.
#[cfg(test)]
pub(super) fn leak_in_test_children(m: &mut Module) {
    let make = leak_code(m);
    for f in &mut m.functions {
        let is_test = f
            .name
            .strip_prefix("t_")
            .is_some_and(|n| n.parse::<u32>().is_ok());
        if let (true, Some(at)) = (
            is_test,
            f.body.iter().rposition(|i| matches!(i, Inst::Return)),
        ) {
            f.body.splice(at..at, make.clone());
        }
    }
}
