//! Writing a typed JSON value of any depth, on a work list (D70): the trace twin of `show_value`.

use super::asm::Asm;
use super::copy::load;
use super::values::out_const;
use super::values::{pop_work, push_show};
use super::{JSON_BRACE, JSON_NO, JSON_NUMBER, JSON_NUMBER_END, JSON_TEXT, JSON_YES};
use crate::ir::Cond::{Eq, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{DESC_TEXT, DESC_TRUTH};
use crate::ir::{Data, Function, Global, Inst::*};

/// `json_scalar(value, desc)`: a number, text or truth as a typed JSON value. It never calls
/// another value writer, so a container's items go through it without a nested call.
///
/// Callers must have `ESCAPING` at 0 (see `json_text`).
fn json_scalar() -> Function {
    let mut s = Asm::default();
    let (text, truth, no) = (s.label(), s.label(), s.label());
    s.i(LoadArg(A, 2));
    load(&mut s, A, A, 0);
    s.i(Const(B, i64::from(DESC_TEXT)));
    s.jump_if(Eq, text);
    s.i(Const(B, i64::from(DESC_TRUTH)));
    s.jump_if(Eq, truth);
    out_const(&mut s, JSON_NUMBER);
    s.push_arg(1);
    s.call("out_number");
    out_const(&mut s, JSON_NUMBER_END);
    s.i(Return);
    s.i(Mark(text));
    out_const(&mut s, JSON_TEXT);
    s.push_arg(1);
    s.call("json_text");
    out_const(&mut s, JSON_BRACE);
    s.i(Return);
    s.i(Mark(truth));
    s.i(LoadArg(A, 1));
    s.i(Const(B, 0));
    s.jump_if(Eq, no);
    out_const(&mut s, JSON_YES);
    s.i(Return);
    s.i(Mark(no));
    out_const(&mut s, JSON_NO);
    s.finish("json_scalar", 2, 0)
}

/// `json_walk(value, desc, line)`: the typed JSON value by the kind of the descriptor (see
/// `ir::Desc`), of any depth, written as `show_value` walks it: a stack of entries on a work
/// list on the heap, so nothing recurses. An entry is `show (value, desc)` or `continue
/// (value, desc, index)`, told apart by a tag word. A scalar is written at once and never
/// pushed. A record or list leaves one `continue` entry at index 0; popping it writes the
/// scalar fields or items from the index on, and at one that is not a scalar leaves a `continue`
/// for the rest and a `show` for it on top. So the work list is as deep as the value is, not as
/// wide. A `T or nothing` writes `{"nothing":"T"}` when it is 0 and otherwise its inner value,
/// reading a number's or truth's one-word box first.
///
/// All writes share one work list (`Global::JsonWork`), made by the first and emptied by each
/// one; that is safe only because `json_walk` never calls itself. `line` is the source line an
/// out-of-memory failure names.
///
/// Callers must have `ESCAPING` at 0 (see `json_text`).
///
/// Slots: 1 the work list, 2 the address of `Global::JsonWork`, 3 the descriptor, 4 the value,
/// 5 the tag, 6 the field or item index, 7 the count, 8 a field's or item's value, 9 the word to
/// push, 10 its descriptor, 12 a list's items.
fn json_walk() -> Function {
    let mut s = Asm::default();
    let (reuse, made, again, done) = (s.label(), s.label(), s.label(), s.label());
    s.i(AddressOf(A, Data::Global(Global::JsonWork)));
    s.i(StoreSlot(2, A));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Ne, reuse);
    s.push_const(16);
    s.push_arg(3);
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
    s.i(LoadArg(A, 1));
    s.i(StoreSlot(4, A));
    s.i(LoadArg(A, 2));
    s.i(StoreSlot(3, A));
    s.i(Const(A, 0));
    s.i(StoreSlot(5, A));
    push_show(&mut s, 0, 4, 3);
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Eq, done);
    pop_work(&mut s, 5);
    for slot in [4, 3, 5] {
        pop_work(&mut s, slot);
    }
    s.push_slot(4);
    s.push_slot(3);
    s.call("json_scalar");
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("json_walk", 3, 12)
}

pub(super) fn routines() -> Vec<Function> {
    vec![json_scalar(), json_walk()]
}
