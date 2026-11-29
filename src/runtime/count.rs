//! Reference counts: `retain` adds one to a block's count and `release` takes one off, freeing
//! the block (and what it holds) at 0. A text constant is `IMMORTAL` and never written, since
//! it is in read-only data. Nothing here recurses: `release` keeps its pending work on a work
//! list (`work.rs`), like `show_value`.

use super::asm::Asm;
use super::copy::{load, store};
use super::core::IMMORTAL;
use super::values::{kind_of, pop_work};
use crate::ir::Cond::{self, Eq, Ge, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{DESC_NUMBER, DESC_RECORD, DESC_TEXT, DESC_TRUTH};
use crate::ir::{Data, Function, Global, HEADER, Inst::*, IntOp, Label, Shift};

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

/// Puts the address of word `index` (a slot) of the block in `base` (a slot), whose words are
/// `1 << shift` bytes, in `A`.
fn word_at(s: &mut Asm, index: u32, shift: u8, base: u32) {
    s.i(LoadSlot(A, index));
    s.i(Shift(Shift::Left, shift));
    s.i(LoadSlot(B, base));
    s.i(Int(IntOp::Add));
}

/// Jumps to `to` when `A cond n` (using `B`).
fn jump_if_const(s: &mut Asm, cond: Cond, n: i64, to: Label) {
    s.i(Const(B, n));
    s.jump_if(cond, to);
}

/// Pushes the word in `A` on the work list (slot 1), using slot 9 to hold it.
fn push_work(s: &mut Asm) {
    s.i(StoreSlot(9, A));
    s.push_slot(1);
    s.push_slot(9);
    s.push_arg(3);
    s.call("list_push");
}

/// `release(value, desc, line)`: takes one reference off `value`, a text, record, or nothing
/// (0) (lists and `Maybe` are not yet handled: such a value is left alone). A block whose
/// count reaches 0 releases what it holds by its descriptor, then is freed. A value that is 0
/// or `IMMORTAL` is skipped before anything is written. The pending work is a stack of
/// entries `resume (value, desc, index)` on a work list, pushed in reverse so they pop in that
/// order: the record `value` goes on from field `index`. A field that is a scalar or 0 is
/// skipped at once; any other leaves one entry for the rest and is released from there, so
/// the work list is as deep as the value is, not as wide. All releases share one work list,
/// made by the first and emptied by each; that is safe only because `release` never calls
/// itself. `line` is the source line an out-of-memory failure names.
/// Slots: 1 the work list, 2 the address of `Global::ReleaseWork`, 3 the descriptor, 4 the
/// value, 5 the index, 6 the field count, 7 a field's value, 8 its descriptor, 9 the word to
/// push, 11 the old header word.
fn release() -> Function {
    let mut s = Asm::default();
    let [
        again,
        done,
        reuse,
        visit,
        leaf,
        record,
        resume,
        next,
        finish,
    ] = [(); 9].map(|()| s.label());
    s.i(AddressOf(A, Data::Global(Global::ReleaseWork)));
    s.i(StoreSlot(2, A));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Ne, 0, reuse);
    s.push_const(16);
    s.push_arg(3);
    s.call("list_new");
    s.i(LoadSlot(B, 2));
    store(&mut s, B, 0, A);
    s.i(Mark(reuse));
    s.i(LoadSlot(A, 2));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(1, A));
    s.i(Const(B, 0));
    store(&mut s, A, 0, B);
    s.i(LoadArg(A, 1));
    s.i(StoreSlot(4, A));
    s.i(LoadArg(A, 2));
    s.i(StoreSlot(3, A));
    s.i(Jump(visit));
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Eq, 0, done);
    for slot in [4, 3, 5] {
        pop_work(&mut s, slot);
    }
    s.i(Jump(resume));
    // Take a reference off the value in slot 4 (descriptor in slot 3).
    s.i(Mark(visit));
    s.i(LoadSlot(A, 4));
    jump_if_const(&mut s, Eq, 0, again);
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Eq, i64::from(DESC_TEXT), leaf);
    jump_if_const(&mut s, Ne, i64::from(DESC_RECORD), again);
    s.i(Mark(leaf));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, -(HEADER as i32));
    s.i(StoreSlot(11, A));
    count_of(&mut s);
    jump_if_const(&mut s, Eq, IMMORTAL, again);
    s.i(LoadSlot(A, 11));
    s.i(AddImm(A, -1));
    s.i(LoadSlot(B, 4));
    store(&mut s, B, -(HEADER as i32), A);
    count_of(&mut s);
    jump_if_const(&mut s, Ne, 0, again);
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Eq, i64::from(DESC_RECORD), record);
    s.push_slot(4);
    s.call("free");
    s.i(Jump(again));
    s.i(Mark(record));
    s.i(Const(A, 0));
    s.i(StoreSlot(5, A));
    // `resume`: release the fields of the record from the index on.
    s.i(Mark(resume));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(6, A));
    s.i(Mark(next));
    s.i(LoadSlot(A, 5));
    s.i(LoadSlot(B, 6));
    s.jump_if(Ge, finish);
    word_at(&mut s, 5, 4, 3);
    load(&mut s, A, A, 32);
    s.i(StoreSlot(8, A));
    word_at(&mut s, 5, 3, 4);
    load(&mut s, A, A, 0);
    s.i(StoreSlot(7, A));
    s.i(LoadSlot(A, 5));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(5, A));
    s.i(LoadSlot(A, 7));
    jump_if_const(&mut s, Eq, 0, next);
    s.i(LoadSlot(A, 8));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Eq, i64::from(DESC_NUMBER), next);
    jump_if_const(&mut s, Eq, i64::from(DESC_TRUTH), next);
    for slot in [5, 3, 4] {
        s.i(LoadSlot(A, slot));
        push_work(&mut s);
    }
    s.i(LoadSlot(A, 7));
    s.i(StoreSlot(4, A));
    s.i(LoadSlot(A, 8));
    s.i(StoreSlot(3, A));
    s.i(Jump(visit));
    s.i(Mark(finish));
    s.push_slot(4);
    s.call("free");
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("release", 3, 11)
}

pub(super) fn routines() -> Vec<Function> {
    vec![retain(), release()]
}
