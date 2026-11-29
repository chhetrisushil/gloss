//! `retain`: the count it leaves in a block's header.

use super::free_tests::call;
use super::heap_tests::{Heap, W};
use crate::ir::Reg::A;
use crate::ir::{Data, Inst::*, Module, Shift};

/// Prints the count (bits 0 to 31) of the header of the block in `slot`.
fn print_count(h: &mut Heap, slot: u32) {
    let load = Load {
        to: A,
        base: A,
        offset: -8,
    };
    h.run_code([
        LoadSlot(A, slot),
        load,
        Shift(Shift::Left, 32),
        Shift(Shift::RightLogical, 32),
    ]);
    h.run_code([Push(A), Call("out_number".into())]);
}

#[test]
fn retain_adds_one_to_the_count() {
    let mut h = Heap::default();
    let (text, ignored) = (h.block(&[W::N(0)]), h.nothing());
    print_count(&mut h, text);
    for _ in 0..2 {
        h.run_code(call("retain", &[Ok(text)], ignored));
        print_count(&mut h, text);
    }
    assert_eq!(
        String::from_utf8(h.finish(Module::default())).unwrap(),
        "0.00010.00020.0003"
    );
}

#[test]
fn retain_of_nothing_and_of_a_constant_does_nothing() {
    // A write to the constant, which is read-only, would stop the run.
    let mut h = Heap::default();
    let (none, constant, ignored) = (h.nothing(), h.nothing(), h.nothing());
    h.run_code([AddressOf(A, Data::Text(0)), StoreSlot(constant, A)]);
    for slot in [none, constant] {
        h.run_code(call("retain", &[Ok(slot)], ignored));
    }
    print_count(&mut h, constant);
    let out = h.finish_with(&[b"c"], Module::default());
    assert_eq!(String::from_utf8(out).unwrap(), "429496.7295");
}
