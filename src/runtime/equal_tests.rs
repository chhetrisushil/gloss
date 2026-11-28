//! `equal_values` at depth: what it compares, and what it allocates.

use super::heap_tests::{Heap, W};
use crate::ir::{Desc, Module};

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
    // The work list (24 + 16 * 8) is made by the first compare; scalars never push a triple.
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
    assert_eq!(records, b"0.01520");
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
    assert_eq!(numbers, b"0.01520");
}
