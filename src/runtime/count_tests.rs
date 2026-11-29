//! `retain` and `release`: the count they leave in a block's header, and the live blocks.

use super::free_tests::call;
use super::heap_tests::{Heap, W};
use crate::ir::Cond::Eq;
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Desc, Global, Inst, Inst::*, Label, Module, Shift};

/// Prints the count (bits 0 to 31) of the header of the block in `slot`.
pub(super) fn print_count(h: &mut Heap, slot: u32) {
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
pub(super) fn release(slot: u32, desc: u32) -> Vec<crate::ir::Inst> {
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
    // The first `release` only counts down. The second frees the text and makes the work list.
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.00010.0002");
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

/// Runs `body` `n` times; a loop that uses the labels `base` and `base + 1`.
fn repeat(h: &mut Heap, n: i64, base: u32, body: Vec<Inst>) {
    let (top, end, count) = (Label(base), Label(base + 1), h.nothing());
    h.run_code([Const(A, n), StoreSlot(count, A), Mark(top)]);
    h.run_code([LoadSlot(A, count), Const(B, 0), Compare, JumpIf(Eq, end)]);
    h.run_code(body);
    h.run_code([LoadSlot(A, count), AddImm(A, -1), StoreSlot(count, A)]);
    h.run_code([Jump(top), Mark(end)]);
}

/// Stores the block in slot `value` as word 0 of the block in slot `block`.
fn link(block: u32, value: u32) -> [Inst; 3] {
    let put = Store {
        base: A,
        offset: 0,
        from: B,
    };
    [LoadSlot(A, block), LoadSlot(B, value), put]
}

#[test]
fn a_list_releases_its_items_and_both_of_its_blocks() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
    let fields = vec![("a".into(), text), ("n".into(), number)];
    let item = d.desc(Desc::Record {
        name: "E".into(),
        fields,
    });
    let desc = d.desc(Desc::List(item));
    let (a, b) = (h.block(&[W::N(0)]), h.block(&[W::N(0)]));
    let (r1, r2) = (h.block(&[W::S(a), W::N(1)]), h.block(&[W::S(b), W::N(2)]));
    let list = h.list(&[W::S(r1), W::N(0), W::S(r2)]);
    h.run_code(release(list, desc));
    h.live_blocks();
    // Only the work list's two blocks are left: not the header, items, records or texts.
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.0002");
}

#[test]
fn a_maybe_releases_what_it_holds_and_a_box_has_no_children() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
    let (some_text, some_number) = (d.desc(Desc::Maybe(text)), d.desc(Desc::Maybe(number)));
    let fields = [("t", some_text), ("b", some_number), ("u", some_text)];
    let fields = fields.map(|(name, desc)| (name.into(), desc)).to_vec();
    let desc = d.desc(Desc::Record {
        name: "M".into(),
        fields,
    });
    let (t, b) = (h.block(&[W::N(0)]), h.block(&[W::N(7)]));
    let rec = h.block(&[W::S(t), W::S(b), W::N(0)]);
    h.run_code(release(rec, desc));
    h.live_blocks();
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.0002");
}

#[test]
fn releasing_a_deep_chain_does_not_recurse() {
    // `Cell` holds the next `Cell` or nothing: 100 000 of them are freed, 3 words of work each.
    let (mut h, mut d) = (Heap::default(), Module::default());
    let number = d.desc(Desc::Number);
    let fields = vec![("next".into(), 2), ("n".into(), number)];
    d.desc(Desc::Record {
        name: "Cell".into(),
        fields,
    });
    let desc = d.desc(Desc::Maybe(1));
    let (head, cell) = (h.nothing(), h.nothing());
    let mut body = call("alloc", &[Err(16), Err(0)], cell);
    body.extend(link(cell, head));
    body.extend([LoadSlot(A, cell), StoreSlot(head, A)]);
    repeat(&mut h, 100_000, 1000, body);
    h.run_code(release(head, desc));
    h.live_blocks();
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.0002");
}

#[test]
fn a_wide_list_releases_in_bounded_work() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let text = d.desc(Desc::Text);
    let item = d.desc(Desc::Record {
        name: "R".into(),
        fields: vec![("t".into(), text)],
    });
    let desc = d.desc(Desc::List(item));
    let (list, rec, ignored) = (h.nothing(), h.nothing(), h.nothing());
    h.run_code(call("list_new", &[Err(16), Err(7)], list));
    let mut body = call("alloc", &[Err(8), Err(0)], rec);
    body.extend([LoadSlot(A, rec), AddressOf(B, Data::Text(0))]);
    body.push(Store {
        base: A,
        offset: 0,
        from: B,
    });
    body.extend(call("list_push", &[Ok(list), Ok(rec), Err(7)], ignored));
    repeat(&mut h, 10_000, 2000, body);
    h.run_code(release(list, desc));
    h.live_blocks();
    // The work list is still of its first size, 16 words, however many items there were.
    h.run_code([AddressOf(A, Data::Global(Global::ReleaseWork))]);
    h.run_code([
        Load {
            to: A,
            base: A,
            offset: 0,
        },
        Load {
            to: A,
            base: A,
            offset: 8,
        },
    ]);
    h.run_code([Push(A), Call("out_number".into())]);
    assert_eq!(
        String::from_utf8(h.finish_with(&[b"c"], d)).unwrap(),
        "0.00020.0016"
    );
}

/// A block of `size` payload bytes from `alloc`; the slot that holds it.
fn take(h: &mut Heap, size: i64) -> u32 {
    let slot = h.nothing();
    h.run_code(call("alloc", &[Err(size), Err(0)], slot));
    slot
}

/// Prints 1 when the blocks in slots `x` and `y` are the same block, else 0; `at` is a label.
fn same(h: &mut Heap, x: u32, y: u32, at: u32) {
    let (yes, end) = (Label(at), Label(at + 1));
    h.run_code([LoadSlot(A, x), LoadSlot(B, y), Compare, JumpIf(Eq, yes)]);
    h.run_code([
        Const(A, 0),
        Jump(end),
        Mark(yes),
        Const(A, 10_000),
        Mark(end),
    ]);
    h.run_code([Push(A), Call("out_number".into())]);
}

#[test]
fn a_released_text_is_the_next_block_of_its_class() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, desc) = (h.block(&[W::N(0)]), d.desc(Desc::Text));
    h.run_code(release(text, desc));
    let again = take(&mut h, 8);
    same(&mut h, text, again, 3000);
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "1");
}

#[test]
fn a_released_record_and_its_texts_come_back_from_their_free_lists() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (a, b) = (h.block(&[W::N(0)]), h.block(&[W::N(0)]));
    let rec = h.block(&[W::S(a), W::S(b), W::N(5)]);
    let desc = record(&mut d);
    h.run_code(release(rec, desc));
    // The texts were freed in field order, the record last; each class gives back the last freed.
    let (r, y, x) = (take(&mut h, 24), take(&mut h, 8), take(&mut h, 8));
    for (n, (old, new)) in [(rec, r), (b, y), (a, x)].into_iter().enumerate() {
        same(&mut h, old, new, 3000 + 2 * n as u32);
    }
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "111");
}

#[test]
fn a_released_list_gives_back_its_header_then_its_items_block() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let text = d.desc(Desc::Text);
    let desc = d.desc(Desc::List(text));
    let (a, b) = (h.block(&[W::N(0)]), h.block(&[W::N(0)]));
    let items = h.block(&[W::S(a), W::S(b), W::N(0)]);
    let list = h.block(&[W::N(2), W::N(3), W::S(items)]);
    h.run_code(release(list, desc));
    // The items block is freed first and the header last, and both are 32-byte blocks.
    let (first, second) = (take(&mut h, 24), take(&mut h, 24));
    same(&mut h, list, first, 3000);
    same(&mut h, items, second, 3002);
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "11");
}

#[test]
fn a_shared_child_is_freed_exactly_once_through_two_parents() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (text, ignored) = (h.block(&[W::N(0)]), h.nothing());
    let (r1, r2) = (
        h.block(&[W::S(text), W::N(0), W::N(0)]),
        h.block(&[W::S(text), W::N(0), W::N(0)]),
    );
    let desc = record(&mut d);
    h.run_code(call("retain", &[Ok(text)], ignored));
    h.run_code(release(r1, desc));
    h.run_code(release(r2, desc));
    // A double free would put the text on its free list twice and hand it out twice.
    let (first, second) = (take(&mut h, 8), take(&mut h, 8));
    same(&mut h, text, first, 3000);
    same(&mut h, text, second, 3002);
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "10");
}

#[test]
fn a_list_of_lists_reads_each_lists_items_at_every_resume() {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let text = d.desc(Desc::Text);
    let inner = d.desc(Desc::List(text));
    let desc = d.desc(Desc::List(inner));
    let texts: Vec<u32> = (0..4).map(|_| h.block(&[W::N(0)])).collect();
    let one = h.list(&[W::S(texts[0]), W::S(texts[1])]);
    let two = h.list(&[W::S(texts[2]), W::S(texts[3])]);
    let outer = h.list(&[W::S(one), W::S(two)]);
    h.run_code(release(outer, desc));
    h.live_blocks();
    assert_eq!(String::from_utf8(h.finish(d)).unwrap(), "0.0002");
}
