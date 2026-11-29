//! Reference counts: `retain` adds one to a block's count and `release` takes one off, freeing
//! the block (and what it holds) at 0. A text constant is `IMMORTAL` and never written, since
//! it is in read-only data. Nothing here recurses: `release` keeps its pending work on a work
//! list (`work.rs`), like `show_value`.

use super::asm::Asm;
use super::copy::{load, store};
use super::core::IMMORTAL;
use super::values::kind_of;
use crate::ir::Cond::{self, Eq, Ne};
use crate::ir::DESC_TEXT;
use crate::ir::Reg::{A, B};
use crate::ir::{Function, HEADER, Inst::*, Label, Shift};

/// `retain(value)`: adds one to the count of the block, unless the value is 0 or `IMMORTAL`.
/// A leaf: it calls nothing (D70).
fn retain() -> Function {
    let mut s = Asm::default();
    let done = s.label();
    s.i(LoadArg(A, 1));
    jump_if_const(&mut s, Eq, 0, done);
    load(&mut s, A, A, -(HEADER as i32));
    count_of(&mut s);
    jump_if_const(&mut s, Eq, IMMORTAL, done);
    s.i(LoadArg(B, 1));
    load(&mut s, A, B, -(HEADER as i32));
    s.i(AddImm(A, 1));
    store(&mut s, B, -(HEADER as i32), A);
    s.i(Mark(done));
    s.finish("retain", 1, 0)
}

/// Keeps the count (bits 0 to 31) of the header word in `A`.
fn count_of(s: &mut Asm) {
    s.i(Shift(Shift::Left, 32));
    s.i(Shift(Shift::RightLogical, 32));
}

/// Jumps to `to` when `A cond n` (using `B`).
fn jump_if_const(s: &mut Asm, cond: Cond, n: i64, to: Label) {
    s.i(Const(B, n));
    s.jump_if(cond, to);
}

/// `release(value, desc, line)`: takes one reference off `value`, a text or nothing (0) (other
/// types are not yet handled: such a value is left alone). A text whose count reaches 0 is
/// freed. A value that is 0 or `IMMORTAL` is skipped before anything is written.
/// Slots: 3 the descriptor, 4 the value, 11 the old header word.
fn release() -> Function {
    let mut s = Asm::default();
    let [done, leaf] = [(); 2].map(|()| s.label());
    s.i(LoadArg(A, 1));
    s.i(StoreSlot(4, A));
    s.i(LoadArg(A, 2));
    s.i(StoreSlot(3, A));
    s.i(LoadSlot(A, 4));
    jump_if_const(&mut s, Eq, 0, done);
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Ne, i64::from(DESC_TEXT), done);
    s.i(Mark(leaf));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, -(HEADER as i32));
    s.i(StoreSlot(11, A));
    count_of(&mut s);
    jump_if_const(&mut s, Eq, IMMORTAL, done);
    s.i(LoadSlot(A, 11));
    s.i(AddImm(A, -1));
    s.i(LoadSlot(B, 4));
    store(&mut s, B, -(HEADER as i32), A);
    count_of(&mut s);
    jump_if_const(&mut s, Ne, 0, done);
    s.push_slot(4);
    s.call("free");
    s.i(Mark(done));
    s.finish("release", 3, 11)
}

pub(super) fn routines() -> Vec<Function> {
    vec![retain(), release()]
}
