//! Comparing two values of one type by its descriptor (see `ir::Desc`): a record field by
//! field, a list item by item. Nothing here recurses `equal_values` keeps its pending
//! pairs on a work list (`work.rs`).

use super::asm::Asm;
use super::copy::element;
use crate::ir::Cond::{Eq, Ge, Gt, Ne};
use crate::ir::Reg::{self, A, B};
use crate::ir::{Data, Function, Global, Inst::*, IntOp, Label, Shift};

/// Loads the word at `base + offset` into `to`.
fn load(s: &mut Asm, to: Reg, base: Reg, offset: i32) {
    s.i(Load { to, base, offset });
}

/// Pushes the word in `A` on the work list (slot 1), using slot 9 to hold it.
fn push_work(s: &mut Asm) {
    s.i(StoreSlot(9, A));
    s.push_slot(1);
    s.push_slot(9);
    s.push_const(0);
    s.call("list_push");
}

/// Pops the last word of the work list into `slot`.
fn pop_work(s: &mut Asm, slot: u32) {
    s.push_slot(1);
    s.call("work_pop");
    s.i(StoreSlot(slot, A));
}

/// Jumps to `differ` unless the scalars in slots `a` and `b` are equal; `desc` is the slot that
/// holds their descriptor. A text is compared by its bytes, a number or truth by its word.
fn scalar_pair(s: &mut Asm, (a, b, desc): (u32, u32, u32), differ: Label) {
    let (text, next) = (s.label(), s.label());
    s.i(LoadSlot(A, desc));
    load(s, A, A, 0);
    s.i(Const(B, 1));
    s.jump_if(Eq, text);
    s.i(LoadSlot(A, a));
    s.i(LoadSlot(B, b));
    s.jump_if(Ne, differ);
    s.i(Jump(next));
    s.i(Mark(text));
    s.push_slot(a);
    s.push_slot(b);
    s.call("text_equal");
    s.i(Const(B, 0));
    s.jump_if(Eq, differ);
    s.i(Mark(next));
}

/// `equal_scalar(x, y, desc)`: a number or truth by value, a text by its bytes.
fn equal_scalar() -> Function {
    let mut s = Asm::default();
    let text = s.label();
    s.i(LoadArg(A, 3));
    load(&mut s, A, A, 0);
    s.i(Const(B, 1));
    s.jump_if(Eq, text);
    s.i(LoadArg(A, 1));
    s.i(LoadArg(B, 2));
    s.i(Compare);
    s.i(SetIf(Eq));
    s.i(Return);
    s.i(Mark(text));
    s.push_arg(1);
    s.push_arg(2);
    s.call("text_equal");
    s.i(Return);
    s.finish("equal_scalar", 3, 0)
}

/// `equal_fields(x, y, desc)`: two records of one type, field by field. Slots: 1 the field
/// index, 2 the field count.
fn equal_fields() -> Function {
    let mut s = Asm::default();
    let (again, differ, done) = (s.label(), s.label(), s.label());
    s.i(LoadArg(A, 3));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(2, A));
    s.i(Const(A, 0));
    s.i(StoreSlot(1, A));
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    s.i(LoadSlot(B, 2));
    s.jump_if(Ge, done);
    for arg in [1, 2] {
        s.i(LoadSlot(A, 1));
        s.i(Shift(Shift::Left, 3));
        s.i(LoadArg(B, arg));
        s.i(Int(IntOp::Add));
        load(&mut s, A, A, 0);
        s.i(Push(A));
    }
    // The field's descriptor sits at `desc + 32 + 16 * i`.
    s.i(LoadSlot(A, 1));
    s.i(Shift(Shift::Left, 4));
    s.i(LoadArg(B, 3));
    s.i(Int(IntOp::Add));
    load(&mut s, A, A, 32);
    s.i(Push(A));
    s.call("equal_scalar");
    s.i(Const(B, 0));
    s.jump_if(Eq, differ);
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(1, A));
    s.i(Jump(again));
    s.i(Mark(done));
    s.i(Const(A, 1));
    s.i(Return);
    s.i(Mark(differ));
    s.finish("equal_fields", 3, 2)
}

/// Compares element `index` (slot 8) of the blocks in `a_slot` and `b_slot`, whose descriptor is
/// in slot 12. A number, text or truth is compared at once (jumping to `differ` if unequal); a
/// record, list or `T or nothing` goes on the work list as a triple.
fn element_equal(s: &mut Asm, (a_slot, b_slot): (u32, u32), differ: Label) {
    let (push, next) = (s.label(), s.label());
    s.i(LoadSlot(A, 12));
    load(s, A, A, 0);
    s.i(Const(B, 3));
    s.jump_if(Ge, push);
    for (from, to) in [(a_slot, 13), (b_slot, 14)] {
        element(s, from, 3);
        load(s, A, A, 0);
        s.i(StoreSlot(to, A));
    }
    scalar_pair(s, (13, 14, 12), differ);
    s.i(Jump(next));
    s.i(Mark(push));
    for from in [a_slot, b_slot] {
        element(s, from, 3);
        load(s, A, A, 0);
        push_work(s);
    }
    s.i(LoadSlot(A, 12));
    push_work(s);
    s.i(Mark(next));
}

/// `equal_values(x, y, desc)`: 1 when the two values of the type `desc` describes are equal. The
/// pending work is a stack of triples (x, y, descriptor) on a work list on the heap. A number,
/// text or truth is compared at once, and so is each scalar item of a list; a record is still
/// compared by `equal_fields`. A list is equal when it has the same count and every item is equal;
/// the first difference ends the walk with 0.
/// All compares share one work list, made by the first and emptied by each one; that is safe
/// only because `equal_values` never calls itself. It is separate from the copies' work list.
/// Slots: 1 the work list, 2 the address of `Global::EqualWork`, 3 y, 4 the descriptor, 5 x,
/// 7 the item count, 8 the index, 9 the word to push, 10 and 11 the items of y and x, 12 the
/// item descriptor, 13 and 14 an item of x and of y.
fn equal_values() -> Function {
    let mut s = Asm::default();
    let (again, done, differ, record, list, items, bad, reuse, made) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    s.i(AddressOf(A, Data::Global(Global::EqualWork)));
    s.i(StoreSlot(2, A));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Ne, reuse);
    s.push_const(16);
    s.push_const(0);
    s.call("list_new");
    s.i(LoadSlot(B, 2));
    s.i(Store {
        base: B,
        offset: 0,
        from: A,
    });
    s.i(Jump(made));
    s.i(Mark(reuse));
    s.i(Const(B, 0));
    s.i(Store {
        base: A,
        offset: 0,
        from: B,
    });
    s.i(Mark(made));
    s.i(StoreSlot(1, A));
    for arg in [1, 2, 3] {
        s.i(LoadArg(A, arg));
        push_work(&mut s);
    }
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Eq, done);
    for slot in [4, 3, 5] {
        pop_work(&mut s, slot);
    }
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(Const(B, 3));
    s.jump_if(Eq, record);
    s.i(Const(B, 4));
    s.jump_if(Eq, list);
    // Any other kind than a number, text or truth is a bug: fail loudly (a read from address 0
    // faults) rather than call two values equal.
    s.i(Const(B, 2));
    s.jump_if(Gt, bad);
    scalar_pair(&mut s, (5, 3, 4), differ);
    s.i(Jump(again));
    s.i(Mark(bad));
    s.i(Const(A, 0));
    load(&mut s, A, A, 0);
    s.i(Mark(list));
    s.i(LoadSlot(A, 5));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(7, A));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 0);
    s.i(LoadSlot(B, 7));
    s.jump_if(Ne, differ);
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(10, A));
    s.i(LoadSlot(A, 5));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(11, A));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(12, A));
    s.i(Const(A, 0));
    s.i(StoreSlot(8, A));
    s.i(Mark(items));
    s.i(LoadSlot(A, 8));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, again);
    element_equal(&mut s, (11, 10), differ);
    s.i(LoadSlot(A, 8));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(8, A));
    s.i(Jump(items));
    s.i(Mark(record));
    for slot in [5, 3, 4] {
        s.push_slot(slot);
    }
    s.call("equal_fields");
    s.i(Const(B, 0));
    s.jump_if(Ne, again);
    s.i(Jump(differ));
    s.i(Mark(done));
    s.i(Const(A, 1));
    s.i(Return);
    s.i(Mark(differ));
    s.finish("equal_values", 3, 14)
}

pub(super) fn routines() -> Vec<Function> {
    vec![equal_scalar(), equal_fields(), equal_values()]
}

#[cfg(test)]
mod tests {
    use super::super::heap_tests::{Heap, W};
    use super::super::tests::{program, run};
    use crate::ir::Reg::A;
    use crate::ir::{Data, Desc, Inst::*, Module};

    /// Whether `equal_values` finds texts `x` and `y` equal.
    fn texts_equal(x: &[u8], y: &[u8]) -> bool {
        let body = vec![
            AddressOf(A, Data::Text(0)),
            Push(A),
            AddressOf(A, Data::Text(u32::from(x != y))),
            Push(A),
            AddressOf(A, Data::Desc(0)),
            Push(A),
            Call("equal_values".into()),
            Push(A),
            Call("out_number".into()),
            Call("flush".into()),
        ];
        let texts: &[&[u8]] = if x == y { &[x] } else { &[x, y] };
        let mut m = program(body, texts);
        m.desc(Desc::Text);
        run(&m).stdout == b"0.0001"
    }

    #[test]
    fn texts_are_equal_by_their_bytes() {
        assert!(texts_equal(b"Asha", b"Asha"));
        assert!(!texts_equal(b"Asha", b"Ashe"));
        assert!(!texts_equal(b"Asha", b"Ash"));
    }

    /// A record of a text, a number and a truth, and the descriptors of its type and lists.
    fn types() -> (Module, [u32; 3]) {
        let mut d = Module::default();
        let (number, text, truth) = (
            d.desc(Desc::Number),
            d.desc(Desc::Text),
            d.desc(Desc::Truth),
        );
        let fields = vec![
            ("n".into(), text),
            ("a".into(), number),
            ("t".into(), truth),
        ];
        let record = d.desc(Desc::Record {
            name: "E".into(),
            fields,
        });
        let (numbers, records) = (d.desc(Desc::List(number)), d.desc(Desc::List(record)));
        (d, [record, numbers, records])
    }

    fn records(a: [i64; 3], b: [i64; 3]) -> bool {
        let (d, [record, ..]) = types();
        let mut h = Heap::default();
        let mut make = |x: [i64; 3]| h.block(&[W::T(x[0] as u32), W::N(x[1]), W::N(x[2])]);
        let (x, y) = (make(a), make(b));
        h.call("equal_values", &[x, y], record, d) == b"0.0001"
    }

    #[test]
    fn records_are_equal_field_by_field() {
        assert!(records([2, 9, 1], [2, 9, 1]));
        assert!(!records([2, 9, 1], [2, 9, 0]));
        assert!(!records([2, 9, 1], [2, 8, 1]));
    }

    fn numbers(a: &[i64], b: &[i64]) -> bool {
        let (d, [_, list, _]) = types();
        let mut h = Heap::default();
        let items = |v: &[i64]| v.iter().map(|n| W::N(*n)).collect::<Vec<_>>();
        let (x, y) = (h.list(&items(a)), h.list(&items(b)));
        h.call("equal_values", &[x, y], list, d) == b"0.0001"
    }

    #[test]
    fn lists_are_equal_by_count_then_every_item() {
        assert!(numbers(&[1, 2, 3], &[1, 2, 3]));
        assert!(numbers(&[], &[]));
        assert!(!numbers(&[1, 2, 3], &[1, 2]));
        assert!(!numbers(&[1, 2], &[1, 2, 3]));
        assert!(!numbers(&[1, 2, 3], &[1, 2, 4]));
    }

    fn record_lists(a: [[i64; 3]; 2], b: [[i64; 3]; 2]) -> bool {
        let (d, [_, _, list]) = types();
        let mut h = Heap::default();
        let mut make = |l: [[i64; 3]; 2]| {
            let items: Vec<W> = l
                .iter()
                .map(|r| W::S(h.block(&[W::T(r[0] as u32), W::N(r[1]), W::N(r[2])])))
                .collect();
            h.list(&items)
        };
        let (x, y) = (make(a), make(b));
        h.call("equal_values", &[x, y], list, d) == b"0.0001"
    }

    #[test]
    fn lists_of_records_compare_every_field_of_every_record() {
        let base = [[2, 1, 1], [3, 2, 0]];
        assert!(record_lists(base, base));
        assert!(!record_lists(base, [[2, 1, 1], [3, 2, 1]]));
        assert!(!record_lists(base, [[2, 1, 1], [3, 5, 0]]));
    }
}
