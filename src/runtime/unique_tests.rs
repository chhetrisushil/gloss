//! `unique`: a shared record or list gets a one-level copy that takes the slot; anything else is
//! returned as it is.

use super::count_tests::print_count;
use super::heap_tests::{Heap, W};
use crate::ir::Reg::A;
use crate::ir::{Data, Desc, Inst::*, IntOp, Module};

/// `to = unique(cell, desc)`, where `cell` is a one-word block that plays the slot.
fn unique(h: &mut Heap, cell: u32, desc: u32, to: u32) {
    h.run_code([LoadSlot(A, cell), Push(A), AddressOf(A, Data::Desc(desc))]);
    h.run_code([Push(A), Const(A, 7), Push(A), Call("unique".into())]);
    h.run_code([StoreSlot(to, A)]);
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
    let diff = [
        LoadSlot(A, first),
        LoadSlot(crate::ir::Reg::B, rec),
        Int(IntOp::Sub),
    ];
    h.run_code(diff);
    h.run_code([Push(A), Call("out_number".into())]);
    h.run_code([LoadSlot(A, second), Push(A), Call("out_number".into())]);
    h.print_growth(mark);
    print_count(&mut h, rec);
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0000.0001");
}
