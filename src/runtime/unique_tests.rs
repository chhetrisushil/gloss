//! `unique`: a shared record or list gets a one-level copy that takes the slot; anything else is
//! returned as it is.

use super::count_tests::{print_count, release as release_code};
use super::free_tests::call;
use super::heap_tests::{Heap, W};
use crate::ir::Reg::{A, B};
use crate::ir::{Cond, Data, Desc, Inst::*, IntOp, Label, Module};

/// `to = unique(cell, desc)`, where `cell` is a one-word block that plays the slot.
fn unique(h: &mut Heap, cell: u32, desc: u32, to: u32) {
    h.run_code([LoadSlot(A, cell), Push(A), AddressOf(A, Data::Desc(desc))]);
    h.run_code([Push(A), Const(A, 7), Push(A), Call("unique".into())]);
    h.run_code([StoreSlot(to, A)]);
}

/// Prints 1 when the blocks in slots `x` and `y` differ and 0 when they are the same one;
/// `base` and `base + 1` are labels it uses.
fn print_differs(h: &mut Heap, x: u32, y: u32, base: u32) {
    let (same, done) = (Label(base), Label(base + 1));
    h.run_code([
        LoadSlot(A, x),
        LoadSlot(B, y),
        Compare,
        JumpIf(Cond::Eq, same),
    ]);
    h.run_code([Const(A, 1), Jump(done), Mark(same), Const(A, 0), Mark(done)]);
    h.run_code([Push(A), Call("out_number".into())]);
}

fn release(h: &mut Heap, slot: u32, desc: u32) {
    h.run_code(release_code(slot, desc));
}

/// The descriptors of `E` (a text and a number), `list of E` and `E or nothing`.
fn types(d: &mut Module) -> [u32; 4] {
    let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
    let fields = vec![("a".into(), text), ("n".into(), number)];
    let record = d.desc(Desc::Record {
        name: "E".into(),
        fields,
    });
    let (list, maybe) = (d.desc(Desc::List(record)), d.desc(Desc::Maybe(record)));
    [text, record, list, maybe]
}

#[test]
fn an_unshared_block_and_nothing_are_returned_as_they_are() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (number, text) = (d.desc(Desc::Number), d.desc(Desc::Text));
    let fields = vec![("a".into(), text), ("n".into(), number)];
    let record = d.desc(Desc::Record {
        name: "E".into(),
        fields,
    });
    let (text, none) = (h.block(&[W::N(0)]), h.block(&[W::N(0)]));
    let rec = h.block(&[W::S(text), W::N(5)]);
    let cell = h.block(&[W::S(rec)]);
    let (first, second, mark) = (h.nothing(), h.nothing(), h.mark());
    unique(&mut h, cell, record, first);
    unique(&mut h, none, record, second);
    // The block is the same one (the difference is 0), nothing was returned for nothing (0),
    // the heap did not grow (0) and the count is still 1.
    let diff = [LoadSlot(A, first), LoadSlot(B, rec), Int(IntOp::Sub)];
    h.run_code(diff);
    h.run_code([Push(A), Call("out_number".into())]);
    h.run_code([LoadSlot(A, second), Push(A), Call("out_number".into())]);
    h.print_growth(mark);
    print_count(&mut h, rec);
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0000.0001");
}

#[test]
fn a_shared_record_gets_a_copy_that_retains_its_children() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let [_, record, ..] = types(&mut d);
    let (text, ignored, copy) = (h.block(&[W::N(0)]), h.nothing(), h.nothing());
    let rec = h.block(&[W::S(text), W::N(5)]);
    let cell = h.block(&[W::S(rec)]);
    h.run_code(call("retain", &[Ok(rec)], ignored));
    unique(&mut h, cell, record, copy);
    print_differs(&mut h, copy, rec, 1000);
    for slot in [rec, copy, text] {
        print_count(&mut h, slot);
    }
    h.print(copy, &[8]);
    // Releasing both owners frees the text once: nothing is freed while still held. The
    // cell and the work list's two blocks are what is left.
    release(&mut h, copy, record);
    release(&mut h, rec, record);
    h.live_blocks();
    let want = "0.00010.00010.00010.00020.00050.0003";
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), want);
}

#[test]
fn a_shared_list_gets_a_new_header_and_items_with_each_item_retained() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let [_, _, list, _] = types(&mut d);
    let (text, ignored, copy) = (h.block(&[W::N(0)]), h.nothing(), h.nothing());
    let r1 = h.block(&[W::S(text), W::N(1)]);
    let r2 = h.block(&[W::S(text), W::N(2)]);
    h.run_code(call("retain", &[Ok(text)], ignored));
    let l = h.list(&[W::S(r1), W::S(r2)]);
    let cell = h.block(&[W::S(l)]);
    h.run_code(call("retain", &[Ok(l)], ignored));
    unique(&mut h, cell, list, copy);
    print_differs(&mut h, copy, l, 1000);
    // The copy is in the cell, keeps the count 2 and has room for 4.
    h.print(copy, &[0]);
    h.print(copy, &[8]);
    for slot in [l, copy, r1, r2] {
        print_count(&mut h, slot);
    }
    h.print(copy, &[16, 8, 8]);
    release(&mut h, copy, list);
    release(&mut h, l, list);
    h.live_blocks();
    let want = "0.00010.00020.00040.00010.00010.00020.00020.00020.0003";
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), want);
}

#[test]
fn a_maybe_of_a_shared_record_is_made_unique_like_the_record() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let [_, _, _, maybe] = types(&mut d);
    let (text, ignored, copy) = (h.block(&[W::N(0)]), h.nothing(), h.nothing());
    let rec = h.block(&[W::S(text), W::N(5)]);
    let cell = h.block(&[W::S(rec)]);
    h.run_code(call("retain", &[Ok(rec)], ignored));
    unique(&mut h, cell, maybe, copy);
    print_differs(&mut h, copy, rec, 1000);
    print_count(&mut h, text);
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.00010.0002");
}

#[test]
fn a_change_copies_only_the_path() {
    // `a` is Outer { left: Mid, right: Mid } and `b` shares it. A change to `b`'s left leaf
    // makes unique the outer record, then the left one: the right one stays shared.
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
    let mid_fields = vec![("n".into(), number), ("t".into(), text)];
    let mid = d.desc(Desc::Record {
        name: "Mid".into(),
        fields: mid_fields,
    });
    let outer_fields = vec![("left".into(), mid), ("right".into(), mid)];
    let outer = d.desc(Desc::Record {
        name: "Outer".into(),
        fields: outer_fields,
    });
    let (t, ignored) = (h.block(&[W::N(0)]), h.nothing());
    let (left, right) = (
        h.block(&[W::N(10_000), W::S(t)]),
        h.block(&[W::N(20_000), W::S(t)]),
    );
    h.run_code(call("retain", &[Ok(t)], ignored));
    let a = h.block(&[W::S(left), W::S(right)]);
    let cell = h.block(&[W::S(a)]);
    h.run_code(call("retain", &[Ok(a)], ignored));
    let (b, b_left, b_right) = (h.nothing(), h.nothing(), h.nothing());
    unique(&mut h, cell, outer, b);
    // `b`'s outer record is the slot's first word, the address of its `left` field.
    unique(&mut h, b, mid, b_left);
    h.run_code([
        LoadSlot(A, b),
        Load {
            to: A,
            base: A,
            offset: 8,
        },
        StoreSlot(b_right, A),
    ]);
    h.poke(b_left, 0, 90_000);
    // Both outer records and both left ones differ; the right one is the same block.
    for (x, y) in [(a, b), (left, b_left), (right, b_right)] {
        print_differs(&mut h, x, y, 1000 + 2 * x);
    }
    h.print(left, &[0]);
    h.print(b_left, &[0]);
    // The counts: a, b (1 each), left (1: only a), right (2), b's left (1), the text (3).
    for slot in [a, b, left, right, b_left, t] {
        print_count(&mut h, slot);
    }
    // Different (1), different (1), same (0); the old leaf is 1 and the new one 9; then counts.
    let want = "0.00010.000101".to_string() + "9" + "0.00010.00010.00010.00020.00010.0003";
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), want);
}
