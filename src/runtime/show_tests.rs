//! `show_value` at depth: what it writes, and what it allocates.

use super::heap_tests::{Heap, W};
use crate::ir::{Desc, Module};

/// Shows the value `build` makes, of the type it makes the descriptor of.
fn shows(build: impl FnOnce(&mut Heap, &mut Module) -> (u32, u32)) -> String {
    let (mut h, mut d) = (Heap::default(), Module::default());
    let (value, desc) = build(&mut h, &mut d);
    h.show(value, desc);
    String::from_utf8(h.finish(d)).unwrap()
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
    // The work list (24 + 16 * 8) is made by the first show; scalars never push an entry.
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
    assert_eq!(out, format!("{record}0.0152{record}0list of {ones}0"));
}
