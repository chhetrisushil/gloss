//! `retain` and `release`: the count they leave in a block's header, and the live blocks.

use super::free_tests::call;
use super::heap_tests::{Heap, W};
use crate::ir::Reg::A;
use crate::ir::{Data, Desc, Inst::*, Module, Shift};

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

/// `release(slot, desc)` for the descriptor `desc`.
fn release(slot: u32, desc: u32) -> Vec<crate::ir::Inst> {
    let args = [
        LoadSlot(A, slot),
        Push(A),
        AddressOf(A, Data::Desc(desc)),
        Push(A),
    ];
    args.into_iter()
        .chain([Const(A, 7), Push(A), Call("release".into())])
        .collect()
}

/// A record `E` of two texts and a number, and its descriptor.
fn record(d: &mut Module) -> u32 {
    let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
    let fields = vec![("a".into(), text), ("b".into(), text), ("n".into(), number)];
    d.desc(Desc::Record {
        name: "E".into(),
        fields,
    })
}

#[test]
fn retain_then_release_keeps_the_block() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, ignored) = (h.block(&[W::N(0)]), h.nothing());
    let desc = d.desc(Desc::Text);
    h.run_code(call("retain", &[Ok(text)], ignored));
    h.run_code(release(text, desc));
    h.live_blocks();
    h.run_code(release(text, desc));
    h.live_blocks();
    // The first `release` makes the work list, two blocks that stay.
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.00030.0002");
}

#[test]
fn release_of_nothing_and_of_a_constant_do_nothing() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (none, constant, ignored) = (h.nothing(), h.nothing(), h.nothing());
    h.run_code([AddressOf(A, Data::Text(0)), StoreSlot(constant, A)]);
    let desc = d.desc(Desc::Text);
    for slot in [none, constant] {
        h.run_code(call("retain", &[Ok(slot)], ignored));
        h.run_code(release(slot, desc));
    }
    print_count(&mut h, constant);
    assert_eq!(
        String::from_utf8(h.finish_with(&[b"c"], d)).unwrap(),
        "429496.7295"
    );
}

#[test]
fn release_to_zero_frees_a_record_and_its_texts() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (a, b) = (h.block(&[W::N(0)]), h.block(&[W::N(0)]));
    let rec = h.block(&[W::S(a), W::S(b), W::N(5)]);
    let desc = record(&mut d);
    h.run_code(release(rec, desc));
    h.live_blocks();
    // Only the work list's two blocks are left.
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.0002");
}

#[test]
fn a_shared_child_survives_its_parent() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, ignored) = (h.block(&[W::N(0)]), h.nothing());
    let r1 = h.block(&[W::S(text), W::N(0), W::N(0)]);
    // A text constant in a field is skipped.
    let r2 = h.block(&[W::S(text), W::T(0), W::N(0)]);
    let desc = record(&mut d);
    h.run_code(call("retain", &[Ok(text)], ignored));
    h.run_code(release(r1, desc));
    h.live_blocks();
    h.run_code(release(r2, desc));
    h.live_blocks();
    assert_eq!(
        String::from_utf8(h.finish_with(&[b"c"], d)).unwrap(),
        "0.00040.0002"
    );
}
