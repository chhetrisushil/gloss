//! `show_value` at depth: what it writes, and what it allocates.

use super::heap_tests::{Heap, W};
use crate::ir::{Desc, Module};

/// Shows the value `build` makes, of the type it makes the descriptor of.
fn shows(build: impl FnOnce(&mut Heap, &mut Module) -> (u32, u32)) -> String {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (value, desc) = build(&mut h, &mut d);
    h.show(value, desc);
    String::from_utf8(h.finish_with(TEXTS, d)).unwrap()
}

/// The texts the values use: `x` is index 2 and `y` index 3.
const TEXTS: &[&[u8]] = &[b"a\"b", b"", b"x", b"y"];

/// A record type `name` with the fields, as a descriptor.
fn record(d: &mut Module, name: &str, fields: &[(&str, u32)]) -> u32 {
    let fields = fields.iter().map(|(n, t)| (n.to_string(), *t)).collect();
    d.desc(Desc::Record {
        name: name.into(),
        fields,
    })
}

#[test]
fn a_record_inside_a_record_is_in_parentheses_and_the_fields_after_it_follow_in_order() {
    let out = shows(|h, d| {
        let (number, text) = (d.desc(Desc::Number), d.desc(Desc::Text));
        let inner = record(d, "Inner", &[("n", number), ("t", text)]);
        let fields = [("a", number), ("inner", inner), ("b", number), ("c", text)];
        let outer = record(d, "Outer", &fields);
        let inside = h.block(&[W::N(20_000), W::T(2)]);
        let words = [W::N(10_000), W::S(inside), W::N(30_000), W::T(3)];
        (h.block(&words), outer)
    });
    let want = "Outer with a 1, inner (Inner with n 2, t \"x\"), b 3, c \"y\"";
    assert_eq!(out, want);
}

#[test]
fn records_three_deep_close_their_parentheses_in_order() {
    let out = shows(|h, d| {
        let number = d.desc(Desc::Number);
        let c = record(d, "C", &[("n", number)]);
        let b = record(d, "B", &[("c", c), ("m", number)]);
        let a = record(d, "A", &[("b", b), ("z", number)]);
        let c1 = h.block(&[W::N(10_000)]);
        let b1 = h.block(&[W::S(c1), W::N(20_000)]);
        (h.block(&[W::S(b1), W::N(30_000)]), a)
    });
    assert_eq!(out, "A with b (B with c (C with n 1), m 2), z 3");
}

/// A list of lists of numbers from the rows (a number is the word times ten thousand).
fn grid(h: &mut Heap, d: &mut Module, rows: &[&[i64]]) -> (u32, u32) {
    let number = d.desc(Desc::Number);
    let inner = d.desc(Desc::List(number));
    let words: Vec<u32> = rows
        .iter()
        .map(|r| h.list(&r.iter().map(|n| W::N(n * 10_000)).collect::<Vec<_>>()))
        .collect();
    let items: Vec<W> = words.into_iter().map(W::S).collect();
    (h.list(&items), d.desc(Desc::List(inner)))
}

#[test]
fn a_grid_shows_in_parentheses() {
    let out = shows(|h, d| grid(h, d, &[&[1, 9, 3, 0], &[4, 5, 6, 7, 0]]));
    assert_eq!(out, "list of (list of 1, 9, 3, 0), (list of 4, 5, 6, 7, 0)");
}

#[test]
fn an_empty_inner_list_is_never_in_parentheses() {
    let out = shows(|h, d| grid(h, d, &[&[1], &[]]));
    assert_eq!(out, "list of (list of 1), empty list of number");
}

#[test]
fn an_empty_list_names_a_nested_item_type_in_full() {
    let out = shows(|h, d| {
        let number = d.desc(Desc::Number);
        let inner = d.desc(Desc::List(number));
        let outer = d.desc(Desc::List(inner));
        (h.list(&[]), outer)
    });
    assert_eq!(out, "empty list of list of number");
}

#[test]
fn a_text_alone_is_bare() {
    let out = shows(|h, d| {
        (
            h.block(&[W::N(1), W::N(i64::from(b'q'))]),
            d.desc(Desc::Text),
        )
    });
    assert_eq!(out, "q");
}

#[test]
fn a_show_allocates_only_the_shared_work_list_once() {
    // The work list (288 bytes: a 32-byte header block and a 256-byte items block) is made by
    // the first show; scalars never push an entry.
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let fields = vec![("a".into(), number), ("b".into(), number)];
    let name = "R".into();
    let flat = d.desc(Desc::Record { name, fields });
    let list = d.desc(Desc::List(number));
    let mut h = Heap::default();
    let r = h.block(&[W::N(10_000), W::N(20_000)]);
    let items: Vec<W> = (0..100).map(|_| W::N(10_000)).collect();
    let l = h.list(&items);
    for (value, desc) in [(r, flat), (r, flat), (l, list)] {
        let mark = h.mark();
        h.show(value, desc);
        h.print_growth(mark);
    }
    let out = String::from_utf8(h.finish(d)).unwrap();
    let ones = vec!["1"; 100].join(", ");
    let record = "R with a 1, b 2";
    assert_eq!(out, format!("{record}0.0288{record}0list of {ones}0"));
}

/// A cell holds a number and the next cell or nothing: the descriptors of a cell and of a
/// `Cell or nothing`.
fn cells(d: &mut Module) -> (u32, u32) {
    let number = d.desc(Desc::Number);
    let cell = d.reserve_desc();
    let next = d.desc(Desc::Maybe(cell));
    let fields = vec![("value".into(), number), ("next".into(), next)];
    let name = "Cell".into();
    d.set_desc(cell, Desc::Record { name, fields });
    (cell, next)
}

#[test]
fn cells_show_their_source_form() {
    let out = shows(|h, d| {
        let (cell, _) = cells(d);
        let last = h.block(&[W::N(30_000), W::N(0)]);
        let second = h.block(&[W::N(20_000), W::S(last)]);
        (h.block(&[W::N(10_000), W::S(second)]), cell)
    });
    let want =
        "Cell with value 1, next (Cell with value 2, next (Cell with value 3, next nothing))";
    assert_eq!(out, want);
}

#[test]
fn a_lone_nothing() {
    let out = shows(|h, d| {
        let (_, next) = cells(d);
        (h.nothing(), next)
    });
    assert_eq!(out, "nothing");
}

#[test]
fn a_boxed_number_or_truth_shows_its_value() {
    let out = shows(|h, d| {
        let (number, truth) = (d.desc(Desc::Number), d.desc(Desc::Truth));
        let (maybe_number, maybe_truth) = (d.desc(Desc::Maybe(number)), d.desc(Desc::Maybe(truth)));
        let flags = [("n", maybe_number), ("t", maybe_truth), ("m", maybe_number)];
        let both = record(d, "B", &flags);
        let (n, t) = (h.block(&[W::N(30_000)]), h.block(&[W::N(1)]));
        (h.block(&[W::S(n), W::S(t), W::N(0)]), both)
    });
    assert_eq!(out, "B with n 3, t yes, m nothing");
}

#[test]
fn text_is_quoted_inside() {
    let out = shows(|h, d| {
        let text = d.desc(Desc::Text);
        (
            h.list(&[W::T(2), W::T(0), W::T(3)]),
            d.desc(Desc::List(text)),
        )
    });
    assert_eq!(out, "list of \"x\", \"a\"\"b\", \"y\"");
}

#[test]
fn a_record_with_two_list_fields_shows_the_empty_one_without_parentheses() {
    let out = shows(|h, d| {
        let number = d.desc(Desc::Number);
        let list = d.desc(Desc::List(number));
        let rec = record(d, "R", &[("xs", list), ("ys", list), ("n", number)]);
        let xs = h.list(&[W::N(10_000), W::N(20_000)]);
        let ys = h.list(&[]);
        (h.block(&[W::S(xs), W::S(ys), W::N(30_000)]), rec)
    });
    assert_eq!(
        out,
        "R with xs (list of 1, 2), ys empty list of number, n 3"
    );
}

#[test]
fn showing_many_records_with_list_fields_grows_the_heap_by_nothing() {
    // The work list is bounded by how deep the value is, not how many items it has: after the
    // first show makes it, showing 200 records that each hold a list allocates nothing.
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let list = d.desc(Desc::List(number));
    let rec = record(&mut d, "R", &[("xs", list), ("n", number)]);
    let all = d.desc(Desc::List(rec));
    let mut h = Heap::default();
    let xs = h.list(&[W::N(10_000), W::N(20_000)]);
    let one = h.block(&[W::S(xs), W::N(30_000)]);
    let items: Vec<W> = (0..200).map(|_| W::S(one)).collect();
    let many = h.list(&items);
    h.show(one, rec);
    let mark = h.mark();
    h.show(many, all);
    h.print_growth(mark);
    let out = String::from_utf8(h.finish(d)).unwrap();
    let item = "(R with xs (list of 1, 2), n 3)";
    let shown = vec![item; 200].join(", ");
    assert_eq!(
        out,
        format!("R with xs (list of 1, 2), n 3list of {shown}0")
    );
}
