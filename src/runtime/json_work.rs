//! Writing a typed JSON value of any depth, on a work list (D70): the trace twin of `show_value`.

use super::asm::Asm;
use super::copy::load;
use super::values::out_const;
use super::values::{ENTRY_SHOW, kind_of, pop_work, push_resume, push_show};
use super::values::{field, field_name, item};
use super::{
    JSON_BRACE, JSON_COLON, JSON_COMMA, JSON_FIELDS, JSON_LIST, JSON_LIST_END, JSON_NO,
    JSON_NOTHING, JSON_NUMBER, JSON_NUMBER_END, JSON_RECORD, JSON_RECORD_END, JSON_TEXT, JSON_YES,
};
use crate::ir::Cond::{Eq, Ge, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{DESC_LIST, DESC_MAYBE, DESC_NUMBER, DESC_RECORD, DESC_TEXT, DESC_TRUTH};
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

/// `json_value(value, desc, line)`: the typed JSON value by the kind of the descriptor (see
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
/// one; that is safe only because `json_value` never calls itself. `line` is the source line an
/// out-of-memory failure names.
///
/// Callers must have `ESCAPING` at 0 (see `json_text`).
///
/// Slots: 1 the work list, 2 the address of `Global::JsonWork`, 3 the descriptor, 4 the value,
/// 5 the tag, 6 the field or item index, 7 the count, 8 a field's or item's value, 9 the word to
/// push, 10 its descriptor, 12 a list's items.
fn json_value() -> Function {
    let mut s = Asm::default();
    let (again, done, reuse, made, record, list, maybe, some) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    let (boxed, dispatch, resume, resume_record, fields, items, defer, close) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    let (comma, item_comma, record_end, loop_items, end_list) =
        (s.label(), s.label(), s.label(), s.label(), s.label());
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
    s.i(LoadSlot(A, 5));
    s.i(Const(B, ENTRY_SHOW));
    s.jump_if(Ne, resume);
    for slot in [4, 3, 5] {
        pop_work(&mut s, slot);
    }
    s.i(Mark(dispatch));
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_MAYBE)));
    s.jump_if(Eq, maybe);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Eq, record);
    s.i(Const(B, i64::from(DESC_LIST)));
    s.jump_if(Eq, list);
    s.push_slot(4);
    s.push_slot(3);
    s.call("json_scalar");
    s.i(Jump(again));
    // A `T or nothing`: `nothing` is 0; any other is written as a `T`. A number or truth is the
    // address of a one-word box, so its word is read first.
    s.i(Mark(maybe));
    s.i(LoadSlot(A, 4));
    s.i(Const(B, 0));
    s.jump_if(Ne, some);
    out_const(&mut s, JSON_NOTHING);
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 16);
    s.i(Push(A));
    s.call("json_text");
    out_const(&mut s, JSON_BRACE);
    s.i(Jump(again));
    s.i(Mark(some));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(3, A));
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_NUMBER)));
    s.jump_if(Eq, boxed);
    s.i(Const(B, i64::from(DESC_TRUTH)));
    s.jump_if(Ne, dispatch);
    s.i(Mark(boxed));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(4, A));
    s.i(Jump(dispatch));
    s.i(Mark(list));
    out_const(&mut s, JSON_LIST);
    s.i(Jump(items));
    s.i(Mark(record));
    out_const(&mut s, JSON_RECORD);
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(Push(A));
    s.call("json_text");
    out_const(&mut s, JSON_FIELDS);
    // One entry stands for all of a container's elements, from index 0.
    s.i(Mark(items));
    s.i(Const(A, 0));
    s.i(StoreSlot(6, A));
    push_resume(&mut s);
    s.i(Jump(again));
    // `continue container at index`: writes elements from the index on, scalars at once. At the
    // first one that is not a scalar it leaves an entry for the elements after it, then the
    // element itself on top, and goes on from the work list.
    s.i(Mark(resume));
    for slot in [4, 3, 5, 6] {
        pop_work(&mut s, slot);
    }
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Eq, resume_record);
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(7, A));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(12, A));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(10, A));
    s.i(Mark(loop_items));
    s.i(LoadSlot(A, 6));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, close);
    s.i(LoadSlot(A, 6));
    s.i(Const(B, 0));
    s.jump_if(Eq, item_comma);
    out_const(&mut s, JSON_COMMA);
    s.i(Mark(item_comma));
    item(&mut s, 6);
    s.i(Jump(fields));
    s.i(Mark(resume_record));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(7, A));
    s.i(Mark(record_end));
    s.i(LoadSlot(A, 6));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, close);
    field(&mut s, 6);
    s.i(LoadSlot(A, 6));
    s.i(Const(B, 0));
    s.jump_if(Eq, comma);
    out_const(&mut s, JSON_COMMA);
    s.i(Mark(comma));
    field_name(&mut s, 6);
    s.i(Push(A));
    s.call("json_text");
    out_const(&mut s, JSON_COLON);
    s.i(Mark(fields));
    // Slot 8 holds the element and slot 10 its descriptor; a record's field set slot 10 above.
    kind_of(&mut s, 10);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Ge, defer);
    s.push_slot(8);
    s.push_slot(10);
    s.call("json_scalar");
    s.i(LoadSlot(A, 6));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(6, A));
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Eq, record_end);
    s.i(Jump(loop_items));
    s.i(Mark(defer));
    s.i(LoadSlot(A, 6));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(6, A));
    push_resume(&mut s);
    push_show(&mut s, 0, 8, 10);
    s.i(Jump(again));
    // The end of a container: `}}` for a record, `]}` for a list.
    s.i(Mark(close));
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Ne, end_list);
    out_const(&mut s, JSON_RECORD_END);
    s.i(Jump(again));
    s.i(Mark(end_list));
    out_const(&mut s, JSON_LIST_END);
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("json_value", 3, 12)
}

pub(super) fn routines() -> Vec<Function> {
    vec![json_scalar(), json_value()]
}
