//! The blocks the runtime abandons are freed: counted with `Heap::live_blocks`.

use super::heap_tests::Heap;
use crate::ir::Reg::A;
use crate::ir::{Inst::*, Module};

/// Calls `routine` with the pushed `args`, each a slot to load or a constant, and leaves the
/// result in `to`.
fn call(routine: &str, args: &[Result<u32, i64>], to: u32) -> Vec<crate::ir::Inst> {
    let mut code = vec![];
    for arg in args {
        code.push(match arg {
            Ok(slot) => LoadSlot(A, *slot),
            Err(n) => Const(A, *n),
        });
        code.push(Push(A));
    }
    code.extend([Call(routine.into()), StoreSlot(to, A)]);
    code
}

/// The live blocks counted at the end of a run: the number printed, in whole numbers.
fn live(h: Heap) -> i64 {
    let out = String::from_utf8(h.finish_with(&[b"x"], Module::default())).unwrap();
    (out.parse::<f64>().unwrap() * 10_000.0).round() as i64
}

#[test]
fn growing_a_list_keeps_one_items_block() {
    // 9 items need room 4, 8 and then 16: two growths. The list is a header and its items.
    let mut h = Heap::default();
    let list = h.nothing();
    h.run_code(call("list_new", &[Err(4), Err(7)], list));
    for n in 0..9 {
        h.run_code(call("list_push", &[Ok(list), Err(n), Err(7)], list + 1));
    }
    h.live_blocks();
    assert_eq!(live(h), 2);
}

#[test]
fn growing_a_text_keeps_one_block() {
    // A text of room 16 grown three times, from a block `alloc` made, is still one block; the
    // growth from 0 (the start of a builder) and from a text constant frees nothing.
    let mut h = Heap::default();
    let text = h.nothing();
    h.run_code(call("alloc", &[Err(24), Err(7)], text));
    for room in [16, 32, 64] {
        h.run_code(call(
            "grow_text",
            &[Ok(text), Err(0), Err(room), Err(7)],
            text,
        ));
    }
    let (empty, constant) = (h.nothing(), h.nothing());
    h.run_code(call("grow_text", &[Err(0), Err(0), Err(8), Err(7)], empty));
    h.run_code([
        AddressOf(A, crate::ir::Data::Text(0)),
        StoreSlot(constant, A),
    ]);
    h.run_code(call(
        "grow_text",
        &[Ok(constant), Err(0), Err(8), Err(7)],
        constant,
    ));
    h.live_blocks();
    assert_eq!(live(h), 3);
}
