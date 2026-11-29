//! Copying a value by its descriptor (see `ir::Desc`): a record gets a new block, a list a new
//! header and items block, and what they hold is copied the same way. `nothing` stays nothing.
//! A text is never copied (it is immutable) and a number or truth is its own copy. Nothing here
//! recurses: `copy_value` keeps its pending work on a work list (`work.rs`).

use super::asm::Asm;
use crate::ir::Cond::{Eq, Ge, Gt, Ne};
use crate::ir::Reg::{self, A, B};
use crate::ir::{Data, Function, Global, Inst::*, IntOp, Shift};

/// Loads the word at `base + offset` into `to`.
pub(super) fn load(s: &mut Asm, to: Reg, base: Reg, offset: i32) {
    s.i(Load { to, base, offset });
}

/// Stores `from` at `base + offset`.
pub(super) fn store(s: &mut Asm, base: Reg, offset: i32, from: Reg) {
    s.i(Store { base, offset, from });
}

/// Pushes the word in `A` on the work list (slot 1), using slot 9 to hold it.
fn push_work(s: &mut Asm) {
    s.i(StoreSlot(9, A));
    s.push_slot(1);
    s.push_slot(9);
    s.push_arg(3);
    s.call("list_push");
}

/// Pops the last word of the work list into `slot`.
fn pop_work(s: &mut Asm, slot: u32) {
    s.push_slot(1);
    s.call("work_pop");
    s.i(StoreSlot(slot, A));
}

/// Puts the address of element `index` (slot 8) of the block in `base_slot` in `A`; `shift` is
/// the log of the element size.
pub(super) fn element(s: &mut Asm, base_slot: u32, shift: u8) {
    s.i(LoadSlot(A, 8));
    s.i(Shift(Shift::Left, shift));
    s.i(LoadSlot(B, base_slot));
    s.i(Int(IntOp::Add));
}

/// Copies element `index` (slot 8) of the block in `from_slot` to the same element of the block
/// in `to_slot`, whose descriptor is in slot 12. A number, text or truth is stored at once, and
/// only a record, list or `T or nothing` goes on the work list as a triple.
fn element_copy(s: &mut Asm, from_slot: u32, to_slot: u32) {
    let (push, next) = (s.label(), s.label());
    s.i(LoadSlot(A, 12));
    load(s, A, A, 0);
    s.i(Const(B, 3));
    s.jump_if(Ge, push);
    element(s, from_slot, 3);
    load(s, A, A, 0);
    s.i(StoreSlot(9, A));
    // A text is shared by the copy, so it takes a reference.
    let share = s.label();
    s.i(LoadSlot(A, 12));
    load(s, A, A, 0);
    s.i(Const(B, 1));
    s.jump_if(Ne, share);
    s.push_slot(9);
    s.call("retain");
    s.i(Mark(share));
    element(s, to_slot, 3);
    s.i(LoadSlot(B, 9));
    store(s, A, 0, B);
    s.i(Jump(next));
    s.i(Mark(push));
    element(s, from_slot, 3);
    load(s, A, A, 0);
    push_work(s);
    s.i(LoadSlot(A, 12));
    push_work(s);
    element(s, to_slot, 3);
    push_work(s);
    s.i(Mark(next));
}

/// `copy_value(value, desc, line)`: a copy of the value of the type `desc` describes, of any
/// depth. The pending work is a stack of triples (source, descriptor, address of the word that
/// is to hold the copy) on a work list on the heap, so nothing recurses. A record gets a new
/// block and a triple per field; a list a new header and items block and a triple per item; a
/// `T or nothing` that is 0 stays 0 and otherwise is copied as a `T`. Fields and items that are
/// numbers, texts or truths are stored at once, with no triple.
/// Slots: 1 the work list, 2 the address of `Global::CopyWork` (its second word holds the
/// result), 3 the destination, 4 the descriptor, 5 the source, 6 the new block, 7 the field or
/// item count, 8 the index, 9 the word to push, 10 the new items, 11 the source's items, 12 the
/// element's descriptor.
fn copy_value() -> Function {
    let mut s = Asm::default();
    let (
        again,
        done,
        record,
        list,
        fields,
        room,
        items,
        dispatch,
        plain,
        inner,
        bad,
        reuse,
        made,
        plain_store,
    ) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    // All copies share one work list, made by the first copy and emptied by each one. This is
    // safe only because `copy_value` never calls itself, so no copy is under way when another
    // starts. The global's second word receives the copy, so a copy allocates only its own
    // blocks.
    s.i(AddressOf(A, Data::Global(Global::CopyWork)));
    s.i(StoreSlot(2, A));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Ne, reuse);
    s.push_const(16);
    s.push_arg(3);
    s.call("list_new");
    s.i(LoadSlot(B, 2));
    store(&mut s, B, 0, A);
    s.i(Jump(made));
    s.i(Mark(reuse));
    s.i(Const(B, 0));
    store(&mut s, A, 0, B);
    s.i(Mark(made));
    s.i(StoreSlot(1, A));
    for arg in [1, 2] {
        s.i(LoadArg(A, arg));
        push_work(&mut s);
    }
    s.i(LoadSlot(A, 2));
    s.i(AddImm(A, 8));
    push_work(&mut s);
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Eq, done);
    for slot in [3, 4, 5] {
        pop_work(&mut s, slot);
    }
    s.i(Mark(dispatch));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(Const(B, 5));
    s.jump_if(Ne, plain);
    // `nothing` is 0 and stays 0; any other `T or nothing` goes on as a `T`.
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Ne, inner);
    s.i(LoadSlot(B, 3));
    store(&mut s, B, 0, A);
    s.i(Jump(again));
    s.i(Mark(inner));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(4, A));
    // A number's or truth's box is shared by the copy, so it takes a reference.
    load(&mut s, A, A, 0);
    s.i(Const(B, 1));
    s.jump_if(Eq, dispatch);
    s.i(Const(B, 2));
    s.jump_if(Gt, dispatch);
    s.push_slot(5);
    s.call("retain");
    s.i(Jump(plain_store));
    s.i(Mark(plain));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(Const(B, 3));
    s.jump_if(Eq, record);
    s.i(Const(B, 4));
    s.jump_if(Eq, list);
    // A number, text or truth is its own copy; any other kind is a bug, so fail loudly (a read
    // from address 0 faults) rather than share it.
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(Const(B, 2));
    s.jump_if(Gt, bad);
    // A text is shared too, and takes a reference.
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(Const(B, 1));
    s.jump_if(Ne, plain_store);
    s.push_slot(5);
    s.call("retain");
    s.i(Mark(plain_store));
    s.i(LoadSlot(A, 5));
    s.i(LoadSlot(B, 3));
    store(&mut s, B, 0, A);
    s.i(Jump(again));
    s.i(Mark(bad));
    s.i(Const(A, 0));
    load(&mut s, A, A, 0);
    s.i(Mark(list));
    // A list gets a header with room for at least 4 items, so appending to the copy works at
    // once, and a triple per item.
    s.i(LoadSlot(A, 5));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(7, A));
    s.i(Const(B, 4));
    s.jump_if(Ge, room);
    s.i(Const(A, 4));
    s.i(Mark(room));
    s.i(Push(A));
    s.push_arg(3);
    s.call("list_new");
    s.i(StoreSlot(6, A));
    s.i(LoadSlot(B, 7));
    store(&mut s, A, 0, B);
    s.i(LoadSlot(B, 3));
    store(&mut s, B, 0, A);
    load(&mut s, A, A, 16);
    s.i(StoreSlot(10, A));
    s.i(LoadSlot(A, 5));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(11, A));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(12, A));
    s.i(Const(A, 0));
    s.i(StoreSlot(8, A));
    s.i(Mark(items));
    s.i(LoadSlot(A, 8));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, again);
    element_copy(&mut s, 11, 10);
    s.i(LoadSlot(A, 8));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(8, A));
    s.i(Jump(items));
    s.i(Mark(record));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(7, A));
    s.i(Shift(Shift::Left, 3));
    s.i(Push(A));
    s.push_arg(3);
    s.call("alloc");
    s.i(StoreSlot(6, A));
    s.i(LoadSlot(B, 3));
    store(&mut s, B, 0, A);
    s.i(Const(A, 0));
    s.i(StoreSlot(8, A));
    s.i(Mark(fields));
    s.i(LoadSlot(A, 8));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, again);
    // The field's descriptor sits at `desc + 32 + 16 * i`.
    element(&mut s, 4, 4);
    load(&mut s, A, A, 32);
    s.i(StoreSlot(12, A));
    element_copy(&mut s, 5, 6);
    s.i(LoadSlot(A, 8));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(8, A));
    s.i(Jump(fields));
    s.i(Mark(done));
    s.i(LoadSlot(A, 2));
    load(&mut s, A, A, 8);
    s.i(Return);
    s.finish("copy_value", 3, 12)
}

pub(super) fn routines() -> Vec<Function> {
    vec![copy_value()]
}

#[cfg(test)]
mod tests {
    use super::super::heap_tests::{Heap, W};
    use crate::ir::{Desc, Module};

    /// A record of a number, and the descriptors of it and of a list of it.
    fn types() -> (Module, [u32; 2]) {
        let mut d = Module::default();
        let number = d.desc(Desc::Number);
        let fields = vec![("age".into(), number)];
        let record = d.desc(Desc::Record {
            name: "P".into(),
            fields,
        });
        let list = d.desc(Desc::List(record));
        (d, [record, list])
    }

    #[test]
    fn a_copied_record_does_not_change_with_the_original() {
        let (d, [record, _]) = types();
        let mut h = Heap::default();
        let r = h.block(&[W::N(10_000)]);
        let shown = h.copy_then_poke(r, record, (r, 0, 20_000), d);
        assert_eq!(shown, b"P with age 1");
    }

    #[test]
    fn a_copied_list_copies_its_records_too() {
        let (d, [_, list]) = types();
        let mut h = Heap::default();
        let r = h.block(&[W::N(10_000)]);
        let l = h.list(&[W::S(r)]);
        let shown = h.copy_then_poke(l, list, (r, 0, 20_000), d);
        assert_eq!(shown, b"list of (P with age 1)");
    }
}
