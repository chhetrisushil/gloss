//! `copy_value` at depth: what a copy shares with its original, and what it does not.

use super::heap_tests::{Heap, W};
use super::tests::{program, run};
use crate::ir::Cond::{Eq, Ge, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Desc, Inst, Inst::*, Label, Module};

/// A number as the runtime holds it: in ten-thousandths, so it prints as `n`.
fn u(n: i64) -> i64 {
    n * 10_000
}

/// `R` of a number and a list of numbers; its descriptor.
fn types() -> (Module, u32) {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let list = d.desc(Desc::List(number));
    let fields = vec![("n".into(), number), ("xs".into(), list)];
    let r = d.desc(Desc::Record {
        name: "R".into(),
        fields,
    });
    (d, r)
}

#[test]
fn a_record_with_a_list_field_is_copied_deep() {
    let (d, r) = types();
    let mut h = Heap::default();
    let xs = h.list(&[W::N(u(1)), W::N(u(2))]);
    let rec = h.block(&[W::N(u(7)), W::S(xs)]);
    let copy = h.copy(rec, r);
    h.poke(xs - 1, 0, u(9));
    h.poke(rec, 0, u(5));
    // The original's item and number changed; the copy's did not.
    h.print(rec, &[8, 16, 0]);
    h.print(copy, &[8, 16, 0]);
    h.print(copy, &[8, 16, 8]);
    h.print(rec, &[0]);
    h.print(copy, &[0]);
    assert_eq!(h.finish(d), b"91257");
}

#[test]
fn a_copied_list_of_lists_is_its_own() {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let inner = d.desc(Desc::List(number));
    let outer = d.desc(Desc::List(inner));
    let mut h = Heap::default();
    let (first, second) = (h.list(&[W::N(u(1)), W::N(u(2))]), h.list(&[W::N(u(3))]));
    let lists = h.list(&[W::S(first), W::S(second)]);
    let copy = h.copy(lists, outer);
    h.poke(first - 1, 0, u(9));
    h.poke(second - 1, 0, u(8));
    // Each inner list's items are those of the copy; the original's changed.
    for item in [0, 8] {
        h.print(lists, &[16, item, 16, 0]);
        h.print(copy, &[16, item, 16, 0]);
    }
    assert_eq!(h.finish(d), b"9183");
}

/// Runs `body` in a program with `slots` slots and the descriptors of `d`; the output.
fn run_body(mut body: Vec<Inst>, slots: u32, d: Module) -> Vec<u8> {
    body.push(Call("flush".into()));
    let mut m = program(body, &[]);
    m.functions[0].slots = slots;
    m.functions[0].body[0] = Enter(slots);
    m.descs = d.descs;
    run(&m).stdout
}

/// Pushes the 3 arguments of `copy_value`: the value in `A`, the descriptor and line 0.
fn copy_args(desc: u32) -> Vec<Inst> {
    vec![
        Push(A),
        AddressOf(A, Data::Desc(desc)),
        Push(A),
        Const(A, 0),
        Push(A),
        Call("copy_value".into()),
    ]
}

#[test]
fn nothing_copies_as_nothing() {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let rec = d.desc(Desc::Record {
        name: "R".into(),
        fields: vec![("n".into(), number)],
    });
    // Reading a record from 0 would fault, so this fails if `nothing` is not kept apart.
    let maybe = d.desc(Desc::Maybe(rec));
    let mut body = vec![Const(A, 0)];
    body.extend(copy_args(maybe));
    body.extend([Push(A), Call("out_number".into())]);
    assert_eq!(run_body(body, 0, d), b"0");
}

#[test]
fn a_record_that_is_there_is_copied_through_its_maybe() {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let list = d.desc(Desc::List(number));
    let rec = d.desc(Desc::Record {
        name: "R".into(),
        fields: vec![("xs".into(), list)],
    });
    let maybe = d.desc(Desc::Maybe(rec));
    let mut h = Heap::default();
    let xs = h.list(&[W::N(u(1))]);
    let record = h.block(&[W::S(xs)]);
    let copy = h.copy(record, maybe);
    h.poke(xs - 1, 0, u(9));
    h.print(record, &[0, 16, 0]);
    h.print(copy, &[0, 16, 0]);
    assert_eq!(h.finish(d), b"91");
}

/// A cell holds a number and the next cell or nothing; the descriptor of a cell and of a
/// `Cell or nothing`.
fn cell_types() -> (Module, [u32; 2]) {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let cell = d.reserve_desc();
    let next = d.desc(Desc::Maybe(cell));
    let fields = vec![("n".into(), number), ("next".into(), next)];
    d.set_desc(
        cell,
        Desc::Record {
            name: "Cell".into(),
            fields,
        },
    );
    (d, [cell, next])
}

#[test]
fn a_chain_of_cells_is_copied() {
    const CELLS: i64 = 10_000;
    let (d, [_, next]) = cell_types();
    // Slots: 1 the chain's first cell, 2 the cell number, 3 a new cell, 4 the copy; 5 and 6
    // walk the original and the copy; 7 counts the cells that are new blocks with equal values.
    let (build, built, walk, walked, fail, end) =
        (Label(1), Label(2), Label(3), Label(4), Label(5), Label(6));
    let load = |to, base, offset| Load { to, base, offset };
    let mut body = vec![Const(A, 0), StoreSlot(1, A), StoreSlot(2, A), Mark(build)];
    body.extend([LoadSlot(A, 2), Const(B, CELLS), Compare, JumpIf(Ge, built)]);
    body.extend([
        Const(A, 16),
        Push(A),
        Const(A, 0),
        Push(A),
        Call("alloc".into()),
    ]);
    body.extend([StoreSlot(3, A), LoadSlot(B, 2)]);
    body.extend([
        Store {
            base: A,
            offset: 0,
            from: B,
        },
        LoadSlot(B, 1),
    ]);
    body.extend([
        Store {
            base: A,
            offset: 8,
            from: B,
        },
        StoreSlot(1, A),
    ]);
    body.extend([
        LoadSlot(A, 2),
        AddImm(A, 1),
        StoreSlot(2, A),
        Jump(build),
        Mark(built),
    ]);
    body.push(LoadSlot(A, 1));
    body.extend(copy_args(next));
    body.extend([
        StoreSlot(4, A),
        StoreSlot(6, A),
        LoadSlot(A, 1),
        StoreSlot(5, A),
    ]);
    body.extend([
        Mark(walk),
        LoadSlot(A, 5),
        Const(B, 0),
        Compare,
        JumpIf(Eq, walked),
    ]);
    // The copy's cell is a new block holding the same number.
    body.extend([LoadSlot(B, 6), Compare, JumpIf(Eq, fail)]);
    body.extend([LoadSlot(A, 5), load(A, A, 0), LoadSlot(B, 6), load(B, B, 0)]);
    body.extend([Compare, JumpIf(Ne, fail), LoadSlot(A, 7), AddImm(A, 10_000)]);
    body.extend([
        StoreSlot(7, A),
        LoadSlot(A, 5),
        load(A, A, 8),
        StoreSlot(5, A),
    ]);
    body.extend([LoadSlot(A, 6), load(A, A, 8), StoreSlot(6, A), Jump(walk)]);
    // The copy ends where the original does.
    body.extend([
        Mark(walked),
        LoadSlot(A, 6),
        Const(B, 0),
        Compare,
        JumpIf(Ne, fail),
    ]);
    body.extend([
        LoadSlot(A, 7),
        Push(A),
        Call("out_number".into()),
        Jump(end),
    ]);
    body.extend([Mark(fail), Mark(end)]);
    assert_eq!(run_body(body, 7, d), CELLS.to_string().into_bytes());
}

#[test]
fn a_maybe_number_or_truth_shares_its_box() {
    let mut d = Module::default();
    let (number, truth) = (d.desc(Desc::Number), d.desc(Desc::Truth));
    let (maybe_number, maybe_truth) = (d.desc(Desc::Maybe(number)), d.desc(Desc::Maybe(truth)));
    let mut h = Heap::default();
    let (n, t) = (h.block(&[W::N(u(5))]), h.block(&[W::N(1)]));
    let (copy_n, copy_t) = (h.copy(n, maybe_number), h.copy(t, maybe_truth));
    h.print(copy_n, &[0]);
    h.print(copy_t, &[0]);
    // The boxes are never changed, so the copy is the box itself: a poke shows through.
    h.poke(n, 0, u(6));
    h.poke(t, 0, 0);
    h.print(copy_n, &[0]);
    h.print(copy_t, &[0]);
    assert_eq!(h.finish(d), b"50.000160");
}

#[test]
fn a_list_of_records_with_list_fields_is_copied_deep() {
    let (mut d, r) = types();
    let list = d.desc(Desc::List(r));
    let mut h = Heap::default();
    let (xs, ys) = (h.list(&[W::N(u(1))]), h.list(&[W::N(u(3))]));
    let (a, b) = (h.block(&[W::N(0), W::S(xs)]), h.block(&[W::N(0), W::S(ys)]));
    let records = h.list(&[W::S(a), W::S(b)]);
    let copy = h.copy(records, list);
    h.poke(xs - 1, 0, u(9));
    h.poke(ys - 1, 0, u(8));
    for record in [0, 8] {
        h.print(records, &[16, record, 8, 16, 0]);
        h.print(copy, &[16, record, 8, 16, 0]);
    }
    assert_eq!(h.finish(d), b"9183");
}

/// What the heap grows by for a first and then a second copy of the value `build` makes, as the
/// text of two numbers: bytes in ten-thousandths.
fn growth(build: impl Fn(&mut Heap) -> u32, desc: impl Fn(&mut Module) -> u32) -> Vec<u8> {
    let mut d = Module::default();
    let desc = desc(&mut d);
    let mut h = Heap::default();
    let value = build(&mut h);
    for _ in 0..2 {
        let mark = h.mark();
        h.copy(value, desc);
        h.print_growth(mark);
    }
    h.finish(d)
}

#[test]
fn a_copy_of_scalars_allocates_what_it_copies_plus_the_shared_work_list_once() {
    // A record of 2 numbers is 24 bytes with its header, which the 32-byte class holds; the work
    // list (288 bytes: a 32-byte header block and a 256-byte items block) is made by the first
    // copy.
    let record = growth(
        |h| h.block(&[W::N(1), W::N(2)]),
        |d| {
            let number = d.desc(Desc::Number);
            let fields = vec![("a".into(), number), ("b".into(), number)];
            d.desc(Desc::Record {
                name: "R".into(),
                fields,
            })
        },
    );
    assert_eq!(record, b"0.0320.0032");
    // A list of 100 numbers is a 24-byte header and 800 bytes of items. No triple is pushed for
    // a number, so the work list stays at its first size.
    let numbers = growth(
        |h| h.list(&(0..100).map(W::N).collect::<Vec<_>>()),
        |d| {
            let number = d.desc(Desc::Number);
            d.desc(Desc::List(number))
        },
    );
    assert_eq!(numbers, b"0.13440.1056");
}
