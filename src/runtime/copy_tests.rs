//! `copy_value` at depth: what a copy shares with its original, and what it does not.

use super::heap_tests::{Heap, W};
use crate::ir::{Desc, Module};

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
