//! Reference counts: `retain` adds one to a block's count and `release` takes one off, freeing
//! the block (and what it holds) at 0. A text constant is `IMMORTAL` and never written, since
//! it is in read-only data. Nothing here recurses: `release` keeps its pending work on a work
//! list (`work.rs`), like `show_value`.

use super::asm::Asm;
use super::copy::{load, store};
use super::core::IMMORTAL;
use super::values::{kind_of, pop_work};
use crate::ir::Cond::{self, Eq, Ge, Le, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{DESC_LIST, DESC_MAYBE, DESC_NUMBER, DESC_RECORD, DESC_TEXT, DESC_TRUTH};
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

/// `release(value, desc, line)`: takes one reference off `value`, a text, record, list, a
/// `T or nothing` or nothing (0). A `Maybe` is the block of its `T` (or 0), except that a
/// number's or truth's is a one-word box with nothing in it. A block whose count reaches 0
/// releases what it holds by its descriptor, then is freed; a list releases its items, then
/// frees its items block (count 1, its own, P5), then its header. A value that is 0, a bare
/// scalar or `IMMORTAL` is skipped before anything is written, and a block whose count is above
/// 1 is only counted down: both return before the work list exists, so `ReleaseWork` is made by
/// the first release of a block whose count is 1. The pending work is a stack of entries
/// `resume (value, desc, index)` on a work list, pushed in reverse so they pop in that order:
/// the record or list `value` goes on from field or item `index`. A field or item that is a
/// scalar or 0 is skipped at once; any other leaves one entry for the rest and is released
/// from there, so the work list is as deep as the value is, not as wide. All releases share one
/// work list, made by the first and emptied by each; that is safe only because `release` never
/// calls itself. `line` is the source line an out-of-memory failure names.
/// Slots: 1 the work list, 2 the address of `Global::ReleaseWork`, 3 the descriptor, 4 the
/// value, 5 the index, 6 the field or item count, 7 a field's or item's value, 8 its
/// descriptor, 9 the word to push, 11 the old header word, 12 a list's items.
fn release() -> Function {
    let mut s = Asm::default();
    let [
        again,
        done,
        reuse,
        visit,
        count_down,
        open,
        resume,
        next,
        finish,
        plain,
        list,
        list_child,
        have,
        got,
        free_value,
        slow,
    ] = [(); 16].map(|()| s.label());
    // The fast path: nothing to do, or only a count above 1 to take one off.
    s.i(LoadArg(A, 1));
    jump_if_const(&mut s, Eq, 0, done);
    s.i(LoadArg(A, 2));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Eq, i64::from(DESC_NUMBER), done);
    jump_if_const(&mut s, Eq, i64::from(DESC_TRUTH), done);
    s.i(LoadArg(A, 1));
    load(&mut s, A, A, -(HEADER as i32));
    s.i(StoreSlot(11, A));
    count_of(&mut s);
    jump_if_const(&mut s, Eq, IMMORTAL, done);
    jump_if_const(&mut s, Le, 1, slow);
    s.i(LoadSlot(A, 11));
    s.i(AddImm(A, -1));
    s.i(LoadArg(B, 1));
    store(&mut s, B, -(HEADER as i32), A);
    s.i(Jump(done));
    s.i(Mark(slow));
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
    jump_if_const(&mut s, Ne, i64::from(DESC_MAYBE), plain);
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(3, A));
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Eq, i64::from(DESC_NUMBER), count_down);
    jump_if_const(&mut s, Eq, i64::from(DESC_TRUTH), count_down);
    s.i(Mark(plain));
    jump_if_const(&mut s, Eq, i64::from(DESC_TEXT), count_down);
    jump_if_const(&mut s, Eq, i64::from(DESC_RECORD), count_down);
    jump_if_const(&mut s, Ne, i64::from(DESC_LIST), again);
    s.i(Mark(count_down));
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
    jump_if_const(&mut s, Eq, i64::from(DESC_RECORD), open);
    jump_if_const(&mut s, Eq, i64::from(DESC_LIST), open);
    s.i(Jump(free_value));
    s.i(Mark(open));
    s.i(Const(A, 0));
    s.i(StoreSlot(5, A));
    // `resume`: release the fields or items from the index on.
    s.i(Mark(resume));
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Eq, i64::from(DESC_LIST), list);
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 16);
    s.i(Jump(have));
    s.i(Mark(list));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(12, A));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(Mark(have));
    s.i(StoreSlot(6, A));
    s.i(Mark(next));
    s.i(LoadSlot(A, 5));
    s.i(LoadSlot(B, 6));
    s.jump_if(Ge, finish);
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Eq, i64::from(DESC_LIST), list_child);
    word_at(&mut s, 5, 4, 3);
    load(&mut s, A, A, 32);
    s.i(StoreSlot(8, A));
    word_at(&mut s, 5, 3, 4);
    s.i(Jump(got));
    s.i(Mark(list_child));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(8, A));
    word_at(&mut s, 5, 3, 12);
    s.i(Mark(got));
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
    kind_of(&mut s, 3);
    jump_if_const(&mut s, Ne, i64::from(DESC_LIST), free_value);
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 16);
    s.i(Push(A));
    s.call("free");
    s.i(Mark(free_value));
    s.push_slot(4);
    s.call("free");
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("release", 3, 12)
}

/// Retains the word in slot 8 unless the descriptor in slot 6 says it is a number or truth,
/// which hold no block. `retain` itself skips 0 and `IMMORTAL`.
fn retain_child(s: &mut Asm, skip: Label) {
    s.i(LoadSlot(A, 6));
    load(s, A, A, 0);
    jump_if_const(s, Eq, i64::from(DESC_NUMBER), skip);
    jump_if_const(s, Eq, i64::from(DESC_TRUTH), skip);
    s.push_slot(8);
    s.call("retain");
    s.i(Mark(skip));
}

/// `unique_block(block, desc, line)`: `block`, a record or list (`desc` is a record's, a list's,
/// or a `Maybe` of one), made safe to change in place (P10). A block that is 0 or whose count is
/// 1 is returned as it is. Any other is shared, so it gets a one-level copy, with each field or
/// item retained and nothing deeper copied; the old block loses the reference the caller held
/// (its count was above 1, so it only counts down) and the copy is returned, for the caller to
/// store where the block was. A list's copy keeps the length and has room for at least 4 items,
/// so an append to it needs no growth at once. Not a work-list routine: it calls `retain`,
/// `release`, `alloc` and `list_new`, which never call it. `unique` is this for a block in
/// memory, and lowering calls this for a variable, whose frame slot has no address.
/// Slots: 1 the block, 2 the descriptor, 3 the copy, 4 the field or item count, 5 the index,
/// 6 the element descriptor, 7 the old items (or block), 8 the word being copied, 9 the new items.
fn unique_block() -> Function {
    let mut s = Asm::default();
    let [same, list, copy, next, copied, record_desc] = [(); 6].map(|()| s.label());
    let [top, end, have, fixed] = [(); 4].map(|()| s.label());
    s.i(LoadArg(A, 1));
    s.i(StoreSlot(1, A));
    jump_if_const(&mut s, Eq, 0, same);
    load(&mut s, A, A, -(HEADER as i32));
    count_of(&mut s);
    jump_if_const(&mut s, Le, 1, same);
    s.i(LoadArg(A, 2));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Ne, i64::from(DESC_MAYBE), record_desc);
    s.i(LoadArg(A, 2));
    load(&mut s, A, A, 8);
    s.i(Jump(copied));
    s.i(Mark(record_desc));
    s.i(LoadArg(A, 2));
    s.i(Mark(copied));
    s.i(StoreSlot(2, A));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Eq, i64::from(DESC_LIST), list);
    // A record: a block of the same size; each field has its own descriptor.
    s.i(LoadSlot(A, 2));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(4, A));
    s.i(Shift(Shift::Left, 3));
    s.i(Push(A));
    s.push_arg(3);
    s.call("alloc");
    s.i(StoreSlot(3, A));
    s.i(StoreSlot(9, A));
    s.i(LoadSlot(A, 1));
    s.i(StoreSlot(7, A));
    s.i(Jump(copy));
    s.i(Mark(list));
    // A list: a header and items block; the element descriptor is the same for every item.
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(4, A));
    s.i(Const(B, 4));
    s.jump_if(Ge, next);
    s.i(Const(A, 4));
    s.i(Mark(next));
    s.i(Push(A));
    s.push_arg(3);
    s.call("list_new");
    s.i(StoreSlot(3, A));
    s.i(LoadSlot(B, 4));
    store(&mut s, A, 0, B);
    load(&mut s, A, A, 16);
    s.i(StoreSlot(9, A));
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(7, A));
    s.i(LoadSlot(A, 2));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(6, A));
    s.i(Mark(copy));
    s.i(Const(A, 0));
    s.i(StoreSlot(5, A));
    s.i(Mark(top));
    s.i(LoadSlot(A, 5));
    s.i(LoadSlot(B, 4));
    s.jump_if(Ge, end);
    // A record's field has its own descriptor, at `desc + 32 + 16 * i`; a list's is in slot 6.
    s.i(LoadSlot(A, 2));
    load(&mut s, A, A, 0);
    jump_if_const(&mut s, Eq, i64::from(DESC_LIST), have);
    word_at(&mut s, 5, 4, 2);
    load(&mut s, A, A, 32);
    s.i(StoreSlot(6, A));
    s.i(Mark(have));
    word_at(&mut s, 5, 3, 7);
    load(&mut s, A, A, 0);
    s.i(StoreSlot(8, A));
    word_at(&mut s, 5, 3, 9);
    s.i(LoadSlot(B, 8));
    store(&mut s, A, 0, B);
    retain_child(&mut s, fixed);
    s.i(LoadSlot(A, 5));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(5, A));
    s.i(Jump(top));
    s.i(Mark(end));
    s.push_slot(1);
    s.push_arg(2);
    s.push_arg(3);
    s.call("release");
    s.i(LoadSlot(A, 3));
    s.i(Return);
    s.i(Mark(same));
    s.i(LoadSlot(A, 1));
    s.i(Return);
    s.finish("unique_block", 3, 9)
}

/// `unique(slot_address, desc, line)`: the record or list in the word at `slot_address`, made
/// safe to change in place by `unique_block`; the copy, if there is one, takes the slot.
/// Slot 1: the block.
fn unique() -> Function {
    let mut s = Asm::default();
    s.i(LoadArg(A, 1));
    load(&mut s, A, A, 0);
    s.i(Push(A));
    s.push_arg(2);
    s.push_arg(3);
    s.call("unique_block");
    s.i(StoreSlot(1, A));
    s.i(LoadArg(B, 1));
    store(&mut s, B, 0, A);
    s.i(Return);
    s.finish("unique", 3, 1)
}

pub(super) fn routines() -> Vec<Function> {
    vec![retain(), release(), unique_block(), unique()]
}
