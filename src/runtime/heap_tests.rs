//! Test support: values built in the heap by IR.

use super::tests::{program, run};
use crate::ir::Cond::{Eq, Ge};
use crate::ir::Reg;
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Global, Inst, Inst::*, IntOp, Label, Module, Prim, Shift};
use crate::irsim::{self, Faults, Files};

/// `to` = the word at the address in `base`.
fn ld(to: Reg, base: Reg) -> Inst {
    Load {
        to,
        base,
        offset: 0,
    }
}

/// A word of a block: a number or truth, a runtime text by index, or the block in a slot.
pub(super) enum W {
    N(i64),
    T(u32),
    S(u32),
}

/// The instructions that build the blocks; slot `n` holds the `n`th block.
#[derive(Default)]
pub(super) struct Heap {
    body: Vec<Inst>,
    slots: u32,
    labels: u32,
    /// The slot of the block `live_blocks` has the program make first (0: none yet).
    probe: u32,
}

impl Heap {
    /// A block of the words, in order; the slot that holds it.
    pub fn block(&mut self, words: &[W]) -> u32 {
        self.slots += 1;
        let slot = self.slots;
        let size = 8 * words.len().max(1) as i64;
        self.body
            .extend([Const(A, size), Push(A), Const(A, 0), Push(A)]);
        self.body.extend([Call("alloc".into()), StoreSlot(slot, A)]);
        for (i, w) in words.iter().enumerate() {
            self.body.push(match w {
                W::N(n) => Const(B, *n),
                W::T(t) => AddressOf(B, Data::Text(*t)),
                W::S(s) => LoadSlot(B, *s),
            });
            let store = Store {
                base: A,
                offset: 8 * i as i32,
                from: B,
            };
            self.body.extend([LoadSlot(A, slot), store]);
        }
        slot
    }

    /// A list: the header `[count, capacity, items]` and its items.
    pub fn list(&mut self, items: &[W]) -> u32 {
        let block = self.block(items);
        let n = items.len() as i64;
        self.block(&[W::N(n), W::N(n), W::S(block)])
    }

    /// Copies the value in slot `value` (type `desc`), then sets word `offset` of the block in
    /// slot `poke` to the number `n`, then shows the copy: the output tells a copy from an alias.
    pub fn copy_then_poke(
        mut self,
        value: u32,
        desc: u32,
        poke: (u32, i32, i64),
        d: Module,
    ) -> Vec<u8> {
        let at = AddressOf(A, Data::Desc(desc));
        self.slots += 1;
        let copy = self.slots;
        self.body
            .extend([LoadSlot(A, value), Push(A), at.clone(), Push(A)]);
        self.body.extend([
            Const(A, 0),
            Push(A),
            Call("copy_value".into()),
            StoreSlot(copy, A),
        ]);
        let (block, offset, n) = poke;
        self.body.extend([Const(B, n), LoadSlot(A, block)]);
        self.body.extend([
            Store {
                base: A,
                offset,
                from: B,
            },
            LoadSlot(A, copy),
            Push(A),
        ]);
        self.body
            .extend([at, Push(A), Const(A, 7), Push(A), Call("show_value".into())]);
        self.call("flush", &[], desc, d)
    }

    /// Copies the value in slot `value` (type `desc`); the slot that holds the copy.
    pub fn copy(&mut self, value: u32, desc: u32) -> u32 {
        self.slots += 1;
        let copy = self.slots;
        self.body.extend([
            LoadSlot(A, value),
            Push(A),
            AddressOf(A, Data::Desc(desc)),
            Push(A),
            Const(A, 0),
            Push(A),
            Call("copy_value".into()),
            StoreSlot(copy, A),
        ]);
        copy
    }

    /// The value `nothing` (the word 0); the slot that holds it.
    pub fn nothing(&mut self) -> u32 {
        self.slots += 1;
        self.body.extend([Const(A, 0), StoreSlot(self.slots, A)]);
        self.slots
    }

    /// Compares the values in slots `x` and `y` (type `desc`) with `equal_values`.
    pub fn equal(&mut self, x: u32, y: u32, desc: u32) {
        self.body.extend([
            LoadSlot(A, x),
            Push(A),
            LoadSlot(A, y),
            Push(A),
            AddressOf(A, Data::Desc(desc)),
            Push(A),
            Const(A, 7),
            Push(A),
            Call("equal_values".into()),
        ]);
    }

    /// `equal`, then prints its answer as a number.
    pub fn print_equal(&mut self, x: u32, y: u32, desc: u32) {
        self.equal(x, y, desc);
        self.body.extend([Push(A), Call("out_number".into())]);
    }

    /// Sets word `offset` of the block in slot `block` to the number `n`.
    pub fn poke(&mut self, block: u32, offset: i32, n: i64) {
        let store = Store {
            base: A,
            offset,
            from: B,
        };
        self.body.extend([Const(B, n), LoadSlot(A, block), store]);
    }

    /// Prints the number reached from the block in slot `from` by loading each offset of `path`
    /// in turn.
    pub fn print(&mut self, from: u32, path: &[i32]) {
        self.body.push(LoadSlot(A, from));
        for offset in path {
            self.body.push(Load {
                to: A,
                base: A,
                offset: *offset,
            });
        }
        self.body.extend([Push(A), Call("out_number".into())]);
    }

    /// Shows the value in slot `value` (type `desc`) with `show_value`.
    pub fn show(&mut self, value: u32, desc: u32) {
        self.body.extend([
            LoadSlot(A, value),
            Push(A),
            AddressOf(A, Data::Desc(desc)),
            Push(A),
            Const(A, 7),
            Push(A),
            Call("show_value".into()),
        ]);
    }

    /// Writes the value in slot `value` (type `desc`) with `json_value`.
    pub fn json(&mut self, value: u32, desc: u32) {
        self.body.extend([
            LoadSlot(A, value),
            Push(A),
            AddressOf(A, Data::Desc(desc)),
            Push(A),
            Const(A, 7),
            Push(A),
            Call("json_value".into()),
        ]);
    }

    /// Puts the heap pointer in a new slot; the slot.
    pub fn mark(&mut self) -> u32 {
        self.slots += 1;
        self.body.extend([
            AddressOf(A, Data::Global(Global::HeapNext)),
            Load {
                to: A,
                base: A,
                offset: 0,
            },
            StoreSlot(self.slots, A),
        ]);
        self.slots
    }

    /// Adds `code` to what the program runs.
    pub fn run_code(&mut self, code: impl IntoIterator<Item = Inst>) {
        self.body.extend(code);
    }

    /// Prints how many live blocks the heap holds (a number: that many ten-thousandths). The
    /// program first makes and frees a block, whose header is the start of the first piece
    /// `alloc` maps; the walk goes from there to `HeapNext`, each header giving the block's size
    /// in units of 8 bytes (0 marks the unused tail) and a block whose count is 0 being free.
    /// A walk that stops short of `HeapNext` means the heap has a second piece, which it cannot
    /// follow: the program then exits with status 99 and `finish_with` panics.
    pub fn live_blocks(&mut self) {
        if self.probe == 0 {
            (self.slots, self.probe) = (self.slots + 1, self.slots + 1);
        }
        let (cursor, size, live) = (self.slots + 1, self.slots + 2, self.slots + 3);
        let (top, skip, end) = (self.labels + 1, self.labels + 2, self.labels + 3);
        let ok = Label(self.labels + 4);
        (self.slots, self.labels) = (self.slots + 3, self.labels + 4);
        let (top, skip, end) = (Label(top), Label(skip), Label(end));
        let global = |to, g| [AddressOf(to, Data::Global(g)), ld(to, to)];
        let next = Global::HeapNext;
        self.body
            .extend([LoadSlot(A, self.probe), AddImm(A, -8), StoreSlot(cursor, A)]);
        self.body.extend([
            Const(A, 0),
            StoreSlot(live, A),
            Mark(top),
            LoadSlot(A, cursor),
        ]);
        self.body.extend(global(B, next));
        self.body
            .extend([Compare, JumpIf(Ge, end), LoadSlot(A, cursor), ld(A, A)]);
        self.body
            .extend([Shift(Shift::RightLogical, 32), StoreSlot(size, A)]);
        self.body.extend([
            Const(B, 0),
            Compare,
            JumpIf(Eq, end),
            LoadSlot(A, cursor),
            ld(A, A),
        ]);
        self.body
            .extend([Shift(Shift::Left, 32), Shift(Shift::RightLogical, 32)]);
        self.body.extend([Const(B, 0), Compare, JumpIf(Eq, skip)]);
        self.body.extend([
            LoadSlot(A, live),
            AddImm(A, 1),
            StoreSlot(live, A),
            Mark(skip),
        ]);
        self.body.extend([
            LoadSlot(A, size),
            Shift(Shift::Left, 3),
            LoadSlot(B, cursor),
        ]);
        self.body
            .extend([Int(IntOp::Add), StoreSlot(cursor, A), Jump(top), Mark(end)]);
        self.body.extend([LoadSlot(A, cursor)]);
        self.body.extend(global(B, next));
        self.body
            .extend([Compare, JumpIf(Eq, ok), Const(A, 99), Push(A)]);
        self.body.extend([System(Prim::Exit), Mark(ok)]);
        self.body
            .extend([LoadSlot(A, live), Push(A), Call("out_number".into())]);
    }

    /// Prints the bytes the heap has grown by since `mark` (a number: that many ten-thousandths).
    pub fn print_growth(&mut self, mark: u32) {
        self.body.extend([
            AddressOf(A, Data::Global(Global::HeapNext)),
            Load {
                to: A,
                base: A,
                offset: 0,
            },
            LoadSlot(B, mark),
            Int(IntOp::Sub),
            Push(A),
            Call("out_number".into()),
        ]);
    }

    /// Calls `routine` on the block in slot `block` and prints its result as a number.
    pub fn print_call(&mut self, routine: &str, block: u32) {
        self.body.extend([
            LoadSlot(A, block),
            Push(A),
            Call(routine.into()),
            Push(A),
            Call("out_number".into()),
        ]);
    }

    /// Runs what was built, then flushes; the output.
    pub fn finish(self, d: Module) -> Vec<u8> {
        self.finish_with(&[], d)
    }

    /// `finish`, with `texts` as the module's texts.
    pub fn finish_with(self, texts: &[&[u8]], d: Module) -> Vec<u8> {
        self.finish_in(texts, d, &mut Files::default())
    }

    /// `finish_with`, with `files` as the files the program sees.
    pub fn finish_in(mut self, texts: &[&[u8]], d: Module, files: &mut Files) -> Vec<u8> {
        self.body.push(Call("flush".into()));
        if self.probe != 0 {
            let make = [
                Const(A, 8),
                Push(A),
                Const(A, 0),
                Push(A),
                Call("alloc".into()),
            ];
            let free = [StoreSlot(self.probe, A), Push(A), Call("free".into())];
            self.body.splice(0..0, make.into_iter().chain(free));
        }
        let mut m = program(self.body, texts);
        m.functions[0].slots = self.slots;
        m.functions[0].body[0] = Enter(self.slots);
        m.descs = d.descs;
        let o = irsim::run_with(&m, "_start", b"", &[], Faults::default(), files);
        assert_ne!(
            o.status, 99,
            "live_blocks: the heap has more than one piece"
        );
        o.stdout
    }

    /// Calls `routine` on the blocks in `slots` and the descriptor `desc`; the output.
    pub fn call(self, routine: &str, slots: &[u32], desc: u32, descs: Module) -> Vec<u8> {
        self.call_with(&[b"a\"b", b"", b"x", b"y"], routine, slots, desc, descs)
    }

    /// `call`, with `texts` as the module's texts.
    pub fn call_with(
        mut self,
        texts: &[&[u8]],
        routine: &str,
        slots: &[u32],
        desc: u32,
        descs: Module,
    ) -> Vec<u8> {
        for s in slots {
            self.body.extend([LoadSlot(A, *s), Push(A)]);
        }
        self.body.extend([AddressOf(A, Data::Desc(desc)), Push(A)]);
        if matches!(routine, "equal_values" | "show_value" | "json_value") {
            self.body.extend([Const(A, 7), Push(A)]);
        }
        self.body.push(Call(routine.into()));
        if routine == "equal_values" {
            self.body.extend([Push(A), Call("out_number".into())]);
        }
        self.body.push(Call("flush".into()));
        let mut m = program(self.body, texts);
        m.functions[0].slots = self.slots;
        m.functions[0].body[0] = Enter(self.slots);
        m.descs = descs.descs;
        run(&m).stdout
    }
}
