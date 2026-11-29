//! `equal_values` at depth: what it compares, and what it allocates.

use super::heap_tests::{Heap, W};
use crate::ir::{Desc, Module};

const EQUAL: &[u8] = b"0.0001";
const DIFFER: &[u8] = b"0";

/// `equal_values` on the two values `build` makes, by the descriptor `desc` makes.
fn compare(build: impl Fn(&mut Heap) -> [u32; 2], desc: impl Fn(&mut Module) -> u32) -> Vec<u8> {
    let mut d = Module::default();
    let desc = desc(&mut d);
    let mut h = Heap::default();
    let [x, y] = build(&mut h);
    h.call("equal_values", &[x, y], desc, d)
}

/// A list of lists of numbers: `[[1, 2], [3, last]]`.
fn nested(h: &mut Heap, last: i64) -> u32 {
    let first = h.list(&[W::N(1), W::N(2)]);
    let second = h.list(&[W::N(3), W::N(last)]);
    h.list(&[W::S(first), W::S(second)])
}

fn list_of_lists(d: &mut Module) -> u32 {
    let number = d.desc(Desc::Number);
    let inner = d.desc(Desc::List(number));
    d.desc(Desc::List(inner))
}

#[test]
fn nested_lists_compare_deep() {
    let same = compare(|h| [nested(h, 4), nested(h, 4)], list_of_lists);
    assert_eq!(same, EQUAL);
    // Only the last item of the last inner list differs.
    let last = compare(|h| [nested(h, 4), nested(h, 5)], list_of_lists);
    assert_eq!(last, DIFFER);
}

#[test]
fn a_long_list_of_lists_grows_the_work_list_and_still_compares_every_item() {
    // 40 inner lists push 120 words, far past the work list's first 16.
    let build = |last: i64| {
        move |h: &mut Heap| {
            let inner: Vec<W> = (0..40)
                .map(|n| W::S(h.list(&[W::N(n), W::N(last)])))
                .collect();
            h.list(&inner)
        }
    };
    let (a, b) = (build(1), build(1));
    assert_eq!(compare(|h| [a(h), b(h)], list_of_lists), EQUAL);
    let (a, b) = (build(1), build(2));
    assert_eq!(compare(|h| [a(h), b(h)], list_of_lists), DIFFER);
}

/// A record of a number and a list of numbers, and the descriptor of a list of it.
fn with_list(d: &mut Module) -> [u32; 2] {
    let number = d.desc(Desc::Number);
    let numbers = d.desc(Desc::List(number));
    let fields = vec![("n".into(), number), ("l".into(), numbers)];
    let record = d.desc(Desc::Record {
        name: "R".into(),
        fields,
    });
    [record, d.desc(Desc::List(record))]
}

fn record(h: &mut Heap, items: &[i64]) -> u32 {
    let list = h.list(&items.iter().map(|n| W::N(*n)).collect::<Vec<_>>());
    h.block(&[W::N(7), W::S(list)])
}

#[test]
fn records_with_list_fields_compare() {
    let desc = |d: &mut Module| with_list(d)[0];
    let same = compare(|h| [record(h, &[1, 2]), record(h, &[1, 2])], desc);
    assert_eq!(same, EQUAL);
    let item = compare(|h| [record(h, &[1, 2]), record(h, &[1, 3])], desc);
    assert_eq!(item, DIFFER);
    let count = compare(|h| [record(h, &[1, 2]), record(h, &[1, 2, 3])], desc);
    assert_eq!(count, DIFFER);
}

#[test]
fn lists_of_records_with_list_fields_compare() {
    let desc = |d: &mut Module| with_list(d)[1];
    let build = |last: i64| {
        move |h: &mut Heap| {
            let items = [record(h, &[1]), record(h, &[2, last])];
            h.list(&items.map(W::S))
        }
    };
    let (a, b) = (build(3), build(3));
    assert_eq!(compare(|h| [a(h), b(h)], desc), EQUAL);
    let (a, b) = (build(3), build(4));
    assert_eq!(compare(|h| [a(h), b(h)], desc), DIFFER);
}

/// `Maybe` of a number or of a record of a number, by the descriptor `desc` makes.
fn maybe(d: &mut Module, record: bool) -> u32 {
    let number = d.desc(Desc::Number);
    let fields = vec![("n".into(), number)];
    let cell = d.desc(Desc::Record {
        name: "C".into(),
        fields,
    });
    d.desc(Desc::Maybe(if record { cell } else { number }))
}

/// Whether two values that may be nothing (`None`) are equal: a box holds a number, and a
/// record holds one number, so each is built separately for each side.
fn maybes(x: Option<i64>, y: Option<i64>, record: bool) -> Vec<u8> {
    let build = |h: &mut Heap| {
        [x, y].map(|v| match v {
            Some(n) => h.block(&[W::N(n)]),
            None => h.nothing(),
        })
    };
    compare(build, |d| maybe(d, record))
}

#[test]
fn nothing_equals_only_nothing() {
    for record in [false, true] {
        assert_eq!(maybes(None, None, record), EQUAL);
        assert_eq!(maybes(None, Some(0), record), DIFFER);
        assert_eq!(maybes(Some(0), None, record), DIFFER);
        assert_eq!(maybes(Some(5), Some(5), record), EQUAL);
        assert_eq!(maybes(Some(5), Some(6), record), DIFFER);
    }
}

#[test]
fn boxed_numbers_compare_by_value() {
    // Two separate boxes of 5: equal although their addresses differ.
    assert_eq!(maybes(Some(5), Some(5), false), EQUAL);
    assert_eq!(maybes(Some(5), Some(6), false), DIFFER);
}

#[test]
fn a_list_of_values_that_may_be_nothing_compares_each_item() {
    let desc = |d: &mut Module| {
        let item = maybe(d, false);
        d.desc(Desc::List(item))
    };
    let build = |last: Option<i64>| {
        move |h: &mut Heap| {
            let mut items = vec![h.block(&[W::N(1)]), h.nothing()];
            items.push(match last {
                Some(n) => h.block(&[W::N(n)]),
                None => h.nothing(),
            });
            h.list(&items.into_iter().map(W::S).collect::<Vec<_>>())
        }
    };
    let (a, b) = (build(Some(2)), build(Some(2)));
    assert_eq!(compare(|h| [a(h), b(h)], desc), EQUAL);
    let (a, b) = (build(Some(2)), build(Some(3)));
    assert_eq!(compare(|h| [a(h), b(h)], desc), DIFFER);
    let (a, b) = (build(Some(2)), build(None));
    assert_eq!(compare(|h| [a(h), b(h)], desc), DIFFER);
}

/// What the heap grows by for two compares, as the text of two numbers (ten-thousandths of
/// bytes), of the two values `build` makes.
fn growth(build: impl Fn(&mut Heap) -> [u32; 2], desc: impl Fn(&mut Module) -> u32) -> Vec<u8> {
    let mut d = Module::default();
    let desc = desc(&mut d);
    let mut h = Heap::default();
    let [x, y] = build(&mut h);
    for _ in 0..2 {
        let mark = h.mark();
        h.equal(x, y, desc);
        h.print_growth(mark);
    }
    h.finish(d)
}

#[test]
fn a_compare_allocates_only_the_shared_work_list_once() {
    // The work list (288 bytes: a 32-byte header block and a 256-byte items block) is made by
    // the first compare; scalars never push a triple.
    let records = growth(
        |h| [h.block(&[W::N(1), W::N(2)]), h.block(&[W::N(1), W::N(2)])],
        |d| {
            let number = d.desc(Desc::Number);
            let fields = vec![("a".into(), number), ("b".into(), number)];
            d.desc(Desc::Record {
                name: "R".into(),
                fields,
            })
        },
    );
    assert_eq!(records, b"0.02880");
    // Two lists of 100 numbers: still only the first work list, however long the lists.
    let numbers = growth(
        |h| {
            let items: Vec<W> = (0..100).map(W::N).collect();
            [h.list(&items), h.list(&items)]
        },
        |d| {
            let number = d.desc(Desc::Number);
            d.desc(Desc::List(number))
        },
    );
    assert_eq!(numbers, b"0.02880");
}

/// A text of one byte `b` built on the heap: a length word, then the byte.
fn text(h: &mut Heap, b: i64) -> u32 {
    h.block(&[W::N(1), W::N(b)])
}

#[test]
fn texts_with_the_same_bytes_at_different_addresses_are_equal() {
    let desc = |d: &mut Module| d.desc(Desc::Text);
    assert_eq!(compare(|h| [text(h, 97), text(h, 97)], desc), EQUAL);
    assert_eq!(compare(|h| [text(h, 97), text(h, 98)], desc), DIFFER);
    // The same inside a record inside a list.
    let in_list = |d: &mut Module| {
        let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
        let fields = vec![("t".into(), text), ("n".into(), number)];
        let record = d.desc(Desc::Record {
            name: "T".into(),
            fields,
        });
        d.desc(Desc::List(record))
    };
    let build = |b: i64| {
        move |h: &mut Heap| {
            let t = text(h, b);
            let record = h.block(&[W::S(t), W::N(1)]);
            h.list(&[W::S(record)])
        }
    };
    let (a, b) = (build(97), build(97));
    assert_eq!(compare(|h| [a(h), b(h)], in_list), EQUAL);
    let (a, b) = (build(97), build(98));
    assert_eq!(compare(|h| [a(h), b(h)], in_list), DIFFER);
}

/// Compares values that may be nothing, of the type `desc` makes the `Maybe` of, built by `make`
/// from a number: equal, unequal and one-sided nothing.
fn maybe_cases(desc: fn(&mut Module) -> u32, make: fn(&mut Heap, i64) -> u32) {
    let case = |x: Option<i64>, y: Option<i64>| {
        let build = |h: &mut Heap| {
            [x, y].map(|v| match v {
                Some(n) => make(h, n),
                None => h.nothing(),
            })
        };
        compare(build, |d| {
            let inner = desc(d);
            d.desc(Desc::Maybe(inner))
        })
    };
    assert_eq!(case(None, None), EQUAL);
    assert_eq!(case(Some(1), Some(1)), EQUAL);
    assert_eq!(case(Some(1), Some(2)), DIFFER);
    assert_eq!(case(None, Some(1)), DIFFER);
    assert_eq!(case(Some(1), None), DIFFER);
}

#[test]
fn maybe_truth_list_and_text_compare() {
    maybe_cases(|d| d.desc(Desc::Truth), |h, n| h.block(&[W::N(n)]));
    maybe_cases(
        |d| {
            let number = d.desc(Desc::Number);
            d.desc(Desc::List(number))
        },
        |h, n| h.list(&[W::N(n)]),
    );
    maybe_cases(|d| d.desc(Desc::Text), |h, n| text(h, 96 + n));
}

#[test]
fn a_compare_that_ends_early_leaves_nothing_for_the_next_compare() {
    let mut d = Module::default();
    let desc = list_of_lists(&mut d);
    let mut h = Heap::default();
    let mut lists = |first: i64, last: i64| {
        let a = h.list(&[W::N(first), W::N(2)]);
        let b = h.list(&[W::N(3), W::N(last)]);
        h.list(&[W::S(a), W::S(b)])
    };
    // The two differ in the first and the last inner list: the last is popped first, so the
    // walk ends with the first still pending on the shared work list.
    let (x, y, z, w) = (lists(1, 4), lists(9, 5), lists(1, 4), lists(1, 4));
    h.print_equal(x, y, desc);
    h.print_equal(z, w, desc);
    assert_eq!(h.finish(d), b"00.0001");
}
