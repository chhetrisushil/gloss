//! Showing a value by its type descriptor (see `ir::Desc`), on standard output.

use super::asm::Asm;
use super::copy::load;
use super::{
    CLOSE, COMMA_SPACE, EMPTY_LIST, LIST_OF, NO, NUMBER, OPEN, QUOTE, SPACE, TEXT, TRUTH, WITH, YES,
};
use crate::ir::Cond::{Eq, Ge, Le, Lt, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{DESC_LIST, DESC_NUMBER, DESC_RECORD, DESC_TEXT, DESC_TRUTH};
use crate::ir::{Data, Function, Global, Inst::*, IntOp, Shift};

/// Writes the runtime text `n` to standard output.
pub(super) fn out_const(s: &mut Asm, n: u32) {
    s.push_text(n);
    s.call("out_text");
}

/// Writes the bytes of text argument 1 from the run start (slot 3) up to the index (slot 1),
/// when there are any.
fn put_run(s: &mut Asm) {
    let empty = s.label();
    s.i(LoadSlot(A, 1));
    s.i(LoadSlot(B, 3));
    s.jump_if(Le, empty);
    s.i(LoadArg(A, 1));
    s.i(AddImm(A, 8));
    s.i(LoadSlot(B, 3));
    s.i(Int(IntOp::Add));
    s.i(Push(A));
    s.i(LoadSlot(A, 1));
    s.i(Int(IntOp::Sub));
    s.i(Push(A));
    s.call("out_bytes");
    s.i(Mark(empty));
}

/// `out_quoted(text)`: the text in double quotes, each `"` inside it doubled (as in source).
/// Each run of bytes up to and including a quote goes out in one `out_bytes` call, then the
/// doubling quote. Slots: 1 the index, 2 the length, 3 where the pending run starts.
fn out_quoted() -> Function {
    let mut s = Asm::default();
    let (again, done) = (s.label(), s.label());
    out_const(&mut s, QUOTE);
    s.i(LoadArg(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(StoreSlot(2, A));
    s.i(Const(A, 0));
    s.i(StoreSlot(1, A));
    s.i(StoreSlot(3, A));
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    s.i(LoadSlot(B, 2));
    s.jump_if(Ge, done);
    s.i(LoadArg(A, 1));
    s.i(LoadSlot(B, 1));
    s.i(Int(IntOp::Add));
    s.i(LoadByte {
        to: A,
        base: A,
        offset: 8,
    });
    s.i(LoadSlot(B, 1));
    s.i(AddImm(B, 1));
    s.i(StoreSlot(1, B));
    s.i(Const(B, i64::from(b'"')));
    s.jump_if(Ne, again);
    // A quote: write the run with it, write it again, start a new run after it.
    put_run(&mut s);
    out_const(&mut s, QUOTE);
    s.i(LoadSlot(A, 1));
    s.i(StoreSlot(3, A));
    s.i(Jump(again));
    s.i(Mark(done));
    put_run(&mut s);
    out_const(&mut s, QUOTE);
    s.finish("out_quoted", 1, 3)
}

/// `show_in_record(value, desc)`: a number, text or truth as a record shows its field: the
/// source form, so a text is in quotes (a top-level `show` of a text writes none).
fn show_in_record() -> Function {
    let mut s = Asm::default();
    let (number, text, truth, no) = (s.label(), s.label(), s.label(), s.label());
    s.i(LoadArg(A, 2));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Const(B, i64::from(DESC_TEXT)));
    s.jump_if(Eq, text);
    s.i(Const(B, i64::from(DESC_TRUTH)));
    s.jump_if(Eq, truth);
    s.i(Mark(number));
    s.push_arg(1);
    s.call("out_number");
    s.i(Return);
    s.i(Mark(text));
    s.push_arg(1);
    s.call("out_quoted");
    s.i(Return);
    s.i(Mark(truth));
    s.i(LoadArg(A, 1));
    s.i(Const(B, 0));
    s.jump_if(Eq, no);
    out_const(&mut s, YES);
    s.i(Return);
    s.i(Mark(no));
    out_const(&mut s, NO);
    s.finish("show_in_record", 2, 0)
}

/// `show_fields(value, desc)`: a record as `E with f v, g w`. Slots: 1 the field index, 2 the
/// field count. Records hold only scalars, so nothing here recurses.
fn show_fields() -> Function {
    let mut s = Asm::default();
    let (again, done, first) = (s.label(), s.label(), s.label());
    s.i(LoadArg(A, 2));
    s.i(Load {
        to: A,
        base: A,
        offset: 8,
    });
    s.i(Push(A));
    s.call("out_text");
    s.i(LoadArg(A, 2));
    s.i(Load {
        to: A,
        base: A,
        offset: 16,
    });
    s.i(StoreSlot(2, A));
    s.i(Const(B, 0));
    s.jump_if(Eq, done);
    out_const(&mut s, WITH);
    s.i(Const(A, 0));
    s.i(StoreSlot(1, A));
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    s.i(LoadSlot(B, 2));
    s.jump_if(Ge, done);
    s.i(Const(B, 0));
    s.jump_if(Eq, first);
    out_const(&mut s, COMMA_SPACE);
    s.i(Mark(first));
    // The field's name sits at `desc + 24 + 16 * i`, its descriptor 8 bytes on.
    s.i(LoadSlot(A, 1));
    s.i(Shift(Shift::Left, 4));
    s.i(LoadArg(B, 2));
    s.i(Int(IntOp::Add));
    s.i(Load {
        to: B,
        base: A,
        offset: 24,
    });
    s.i(Push(B));
    s.call("out_text");
    out_const(&mut s, SPACE);
    s.i(LoadSlot(A, 1));
    s.i(Shift(Shift::Left, 3));
    s.i(LoadArg(B, 1));
    s.i(Int(IntOp::Add));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Push(A));
    s.i(LoadSlot(A, 1));
    s.i(Shift(Shift::Left, 4));
    s.i(LoadArg(B, 2));
    s.i(Int(IntOp::Add));
    s.i(Load {
        to: A,
        base: A,
        offset: 32,
    });
    s.i(Push(A));
    s.call("show_in_record");
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(1, A));
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("show_fields", 2, 2)
}

/// Loads the kind word of the descriptor in slot `slot` into `a`.
fn kind_of(s: &mut Asm, slot: u32) {
    s.i(LoadSlot(A, slot));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
}

/// `show_list(list, desc)`: `list of a, b`, with a record item in parentheses. Slots: 1 the index, 2 the count, 3 the item descriptor.
fn show_list() -> Function {
    let mut s = Asm::default();
    let (again, done, first, record, named, shown, scalar) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    s.i(LoadArg(A, 2));
    s.i(Load {
        to: A,
        base: A,
        offset: 8,
    });
    s.i(StoreSlot(3, A));
    s.i(LoadArg(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(StoreSlot(2, A));
    s.i(Const(B, 0));
    s.jump_if(Ne, named);
    out_const(&mut s, EMPTY_LIST);
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Ne, scalar);
    s.i(LoadSlot(A, 3));
    s.i(Load {
        to: A,
        base: A,
        offset: 8,
    });
    s.i(Push(A));
    s.call("out_text");
    s.i(Return);
    // The item type's name: `number`, `text` or `truth` by the descriptor's kind.
    s.i(Mark(scalar));
    for (kind, text) in [(DESC_NUMBER, NUMBER), (DESC_TEXT, TEXT)] {
        let next = s.label();
        s.i(Const(B, i64::from(kind)));
        s.jump_if(Ne, next);
        out_const(&mut s, text);
        s.i(Return);
        s.i(Mark(next));
        kind_of(&mut s, 3);
    }
    out_const(&mut s, TRUTH);
    s.i(Return);
    s.i(Mark(named));
    out_const(&mut s, LIST_OF);
    s.i(Const(A, 0));
    s.i(StoreSlot(1, A));
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    s.i(LoadSlot(B, 2));
    s.jump_if(Ge, done);
    s.i(Const(B, 0));
    s.jump_if(Eq, first);
    out_const(&mut s, COMMA_SPACE);
    s.i(Mark(first));
    // The item is at `items + 8 * i`.
    s.i(LoadSlot(A, 1));
    s.i(Shift(Shift::Left, 3));
    s.i(LoadArg(B, 1));
    s.i(Load {
        to: B,
        base: B,
        offset: 16,
    });
    s.i(Int(IntOp::Add));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Push(A));
    s.push_slot(3);
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Eq, record);
    s.call("show_in_record");
    s.i(Jump(shown));
    s.i(Mark(record));
    out_const(&mut s, OPEN);
    s.call("show_fields");
    out_const(&mut s, CLOSE);
    s.i(Mark(shown));
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(1, A));
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("show_list", 2, 3)
}

/// The tag of a work entry that shows a value.
const ENTRY_SHOW: i64 = 0;
/// The tag of a work entry that writes a text.
const ENTRY_WRITE: i64 = 1;

/// Pushes the word in `A` on the work list (slot 1), using slot 9 to hold it.
fn push_work(s: &mut Asm) {
    s.i(StoreSlot(9, A));
    s.push_slot(1);
    s.push_slot(9);
    s.push_arg(3);
    s.call("list_push");
}

/// Pops the last word of the work list into `slot`.
fn pop_work(s: &mut Asm, slot: u32) {
    s.push_slot(1);
    s.call("work_pop");
    s.i(StoreSlot(slot, A));
}

/// Pushes the entry "write the text whose address is in `A`": the address, then the tag.
fn push_write(s: &mut Asm) {
    push_work(s);
    s.i(Const(A, ENTRY_WRITE));
    push_work(s);
}

/// Pushes the entry "show the value in slot `value` of the type in slot `desc`" with the
/// nesting `nested`. The words go on in reverse, so they come out as the tag, the value, the
/// descriptor, the nesting.
fn push_show(s: &mut Asm, nested: i64, value: u32, desc: u32) {
    s.i(Const(A, nested));
    push_work(s);
    s.i(LoadSlot(A, desc));
    push_work(s);
    s.i(LoadSlot(A, value));
    push_work(s);
    s.i(Const(A, ENTRY_SHOW));
    push_work(s);
}

/// Loads field `index` (a slot) of the record in slots 4 (value) and 3 (descriptor): its value
/// into slot 8 and its descriptor into slot 10, which sits at `desc + 32 + 16 * i`.
fn field(s: &mut Asm, index: u32) {
    s.i(LoadSlot(A, index));
    s.i(Shift(Shift::Left, 4));
    s.i(LoadSlot(B, 3));
    s.i(Int(IntOp::Add));
    load(s, A, A, 32);
    s.i(StoreSlot(10, A));
    s.i(LoadSlot(A, index));
    s.i(Shift(Shift::Left, 3));
    s.i(LoadSlot(B, 4));
    s.i(Int(IntOp::Add));
    load(s, A, A, 0);
    s.i(StoreSlot(8, A));
}

/// Puts the name of field `index` (a slot) of the record in slot 3 in `A`.
fn field_name(s: &mut Asm, index: u32) {
    s.i(LoadSlot(A, index));
    s.i(Shift(Shift::Left, 4));
    s.i(LoadSlot(B, 3));
    s.i(Int(IntOp::Add));
    load(s, A, A, 24);
}

/// Loads item `index` (a slot) of the list whose items block is in slot 12 into slot 8.
fn item(s: &mut Asm, index: u32) {
    s.i(LoadSlot(A, index));
    s.i(Shift(Shift::Left, 3));
    s.i(LoadSlot(B, 12));
    s.i(Int(IntOp::Add));
    load(s, A, A, 0);
    s.i(StoreSlot(8, A));
}

/// `out_type_name(desc)`: the name of the type `desc` describes, as `empty list of` writes it
/// after the words: `number`, `text`, `truth`, a record's name, or `list of` and the item
/// type's name, to any depth. A list never holds a maybe, so none is named here. Slot 1 is the
/// descriptor being named.
fn out_type_name() -> Function {
    let mut s = Asm::default();
    let (again, base) = (s.label(), s.label());
    s.i(LoadArg(A, 1));
    s.i(StoreSlot(1, A));
    s.i(Mark(again));
    kind_of(&mut s, 1);
    s.i(Const(B, i64::from(DESC_LIST)));
    s.jump_if(Ne, base);
    out_const(&mut s, LIST_OF);
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(1, A));
    s.i(Jump(again));
    s.i(Mark(base));
    for (kind, text) in [
        (DESC_NUMBER, NUMBER),
        (DESC_TEXT, TEXT),
        (DESC_TRUTH, TRUTH),
    ] {
        let next = s.label();
        kind_of(&mut s, 1);
        s.i(Const(B, i64::from(kind)));
        s.jump_if(Ne, next);
        out_const(&mut s, text);
        s.i(Return);
        s.i(Mark(next));
    }
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 8);
    s.i(Push(A));
    s.call("out_text");
    s.finish("out_type_name", 1, 1)
}

/// `show_value(value, desc, line)`: a record, a list, or a scalar, of any depth. The pending
/// work is a stack of entries on a work list on the heap, so nothing recurses. An entry is
/// either `show (value, desc, nested)` or `write text`, told apart by a tag word. A scalar is
/// written at once. A record writes its leading scalar fields at once, then pushes the rest in
/// reverse so they come out in order; a list does the same with its items. A nested record or
/// non-empty list is in parentheses, an empty list never, and a text is in quotes unless it is
/// the whole value shown.
/// All shows share one work list, made by the first and emptied by each one; that is safe only
/// because `show_value` never calls itself. It is separate from the copies' and compares'.
/// `line` is the source line an out-of-memory failure names.
/// Slots: 1 the work list, 2 the address of `Global::ShowWork`, 3 the descriptor, 4 the value,
/// 5 nested (and the tag), 6 the field or item index, 7 the count, 8 a field's or item's value,
/// 9 the word to push, 10 its descriptor, 11 the index while pushing, 12 a list's items.
fn show_value() -> Function {
    let mut s = Asm::default();
    let (again, done, plain, reuse, made, record, list, quoted) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    let (open, fields, first, defer, last, backward, no_comma, close) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    let (filled, bare, items, one, behind, from_last, back, no_separator) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    s.i(AddressOf(A, Data::Global(Global::ShowWork)));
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
    push_show(&mut s, 0, 4, 3);
    s.i(Mark(again));
    s.i(LoadSlot(A, 1));
    load(&mut s, A, A, 0);
    s.i(Const(B, 0));
    s.jump_if(Eq, done);
    pop_work(&mut s, 5);
    s.i(LoadSlot(A, 5));
    s.i(Const(B, ENTRY_WRITE));
    s.jump_if(Ne, plain);
    pop_work(&mut s, 4);
    s.push_slot(4);
    s.call("out_text");
    s.i(Jump(again));
    s.i(Mark(plain));
    for slot in [4, 3, 5] {
        pop_work(&mut s, slot);
    }
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Eq, record);
    s.i(Const(B, i64::from(DESC_LIST)));
    s.jump_if(Eq, list);
    // A text that is the whole value is written bare; every other scalar by its source form.
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Ne, quoted);
    kind_of(&mut s, 3);
    s.i(Const(B, i64::from(DESC_TEXT)));
    s.jump_if(Ne, quoted);
    s.push_slot(4);
    s.call("out_text");
    s.i(Jump(again));
    s.i(Mark(quoted));
    s.push_slot(4);
    s.push_slot(3);
    s.call("show_in_record");
    s.i(Jump(again));
    s.i(Mark(list));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 0);
    s.i(StoreSlot(7, A));
    s.i(LoadSlot(A, 4));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(12, A));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(StoreSlot(10, A));
    s.i(LoadSlot(A, 7));
    s.i(Const(B, 0));
    s.jump_if(Ne, filled);
    // An empty list is never in parentheses: `empty list of` and the item type's name.
    out_const(&mut s, EMPTY_LIST);
    s.push_slot(10);
    s.call("out_type_name");
    s.i(Jump(again));
    s.i(Mark(filled));
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Eq, bare);
    out_const(&mut s, OPEN);
    s.i(Mark(bare));
    out_const(&mut s, LIST_OF);
    s.i(Const(A, 0));
    s.i(StoreSlot(6, A));
    s.i(Mark(items));
    s.i(LoadSlot(A, 6));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, close);
    kind_of(&mut s, 10);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Ge, behind);
    s.i(LoadSlot(A, 6));
    s.i(Const(B, 0));
    s.jump_if(Eq, one);
    out_const(&mut s, COMMA_SPACE);
    s.i(Mark(one));
    item(&mut s, 6);
    s.push_slot(8);
    s.push_slot(10);
    s.call("show_in_record");
    s.i(LoadSlot(A, 6));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(6, A));
    s.i(Jump(items));
    // An item that is not a scalar: it and every item after it go on the work list, last
    // first, each with its comma.
    s.i(Mark(behind));
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Eq, from_last);
    s.i(AddressOf(A, Data::Text(CLOSE)));
    push_write(&mut s);
    s.i(Mark(from_last));
    s.i(LoadSlot(A, 7));
    s.i(AddImm(A, -1));
    s.i(StoreSlot(11, A));
    s.i(Mark(back));
    s.i(LoadSlot(A, 11));
    s.i(LoadSlot(B, 6));
    s.jump_if(Lt, again);
    item(&mut s, 11);
    push_show(&mut s, 1, 8, 10);
    s.i(LoadSlot(A, 11));
    s.i(Const(B, 0));
    s.jump_if(Eq, no_separator);
    s.i(AddressOf(A, Data::Text(COMMA_SPACE)));
    push_write(&mut s);
    s.i(Mark(no_separator));
    s.i(LoadSlot(A, 11));
    s.i(AddImm(A, -1));
    s.i(StoreSlot(11, A));
    s.i(Jump(back));
    s.i(Mark(record));
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Eq, open);
    out_const(&mut s, OPEN);
    s.i(Mark(open));
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 8);
    s.i(Push(A));
    s.call("out_text");
    s.i(LoadSlot(A, 3));
    load(&mut s, A, A, 16);
    s.i(StoreSlot(7, A));
    s.i(Const(B, 0));
    s.jump_if(Eq, close);
    out_const(&mut s, WITH);
    s.i(Const(A, 0));
    s.i(StoreSlot(6, A));
    s.i(Mark(fields));
    s.i(LoadSlot(A, 6));
    s.i(LoadSlot(B, 7));
    s.jump_if(Ge, close);
    field(&mut s, 6);
    kind_of(&mut s, 10);
    s.i(Const(B, i64::from(DESC_RECORD)));
    s.jump_if(Ge, defer);
    s.i(LoadSlot(A, 6));
    s.i(Const(B, 0));
    s.jump_if(Eq, first);
    out_const(&mut s, COMMA_SPACE);
    s.i(Mark(first));
    field_name(&mut s, 6);
    s.i(Push(A));
    s.call("out_text");
    out_const(&mut s, SPACE);
    s.push_slot(8);
    s.push_slot(10);
    s.call("show_in_record");
    s.i(LoadSlot(A, 6));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(6, A));
    s.i(Jump(fields));
    // A field that is not a scalar: it and every field after it go on the work list, last
    // first, each with the text before it.
    s.i(Mark(defer));
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Eq, last);
    s.i(AddressOf(A, Data::Text(CLOSE)));
    push_write(&mut s);
    s.i(Mark(last));
    s.i(LoadSlot(A, 7));
    s.i(AddImm(A, -1));
    s.i(StoreSlot(11, A));
    s.i(Mark(backward));
    s.i(LoadSlot(A, 11));
    s.i(LoadSlot(B, 6));
    s.jump_if(Lt, again);
    field(&mut s, 11);
    push_show(&mut s, 1, 8, 10);
    s.i(AddressOf(A, Data::Text(SPACE)));
    push_write(&mut s);
    field_name(&mut s, 11);
    push_write(&mut s);
    s.i(LoadSlot(A, 11));
    s.i(Const(B, 0));
    s.jump_if(Eq, no_comma);
    s.i(AddressOf(A, Data::Text(COMMA_SPACE)));
    push_write(&mut s);
    s.i(Mark(no_comma));
    s.i(LoadSlot(A, 11));
    s.i(AddImm(A, -1));
    s.i(StoreSlot(11, A));
    s.i(Jump(backward));
    s.i(Mark(close));
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Eq, again);
    out_const(&mut s, CLOSE);
    s.i(Jump(again));
    s.i(Mark(done));
    s.finish("show_value", 3, 12)
}

pub(super) fn routines() -> Vec<Function> {
    vec![
        out_quoted(),
        show_in_record(),
        show_fields(),
        show_list(),
        show_value(),
        out_type_name(),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::heap_tests::{Heap, W};
    use super::super::tests::{program, run};
    use crate::ir::Reg::{A, B};
    use crate::ir::{Data, Desc, Inst::*, Module};

    /// A field of a record under test: its name, type and value (a text is an index into
    /// the texts; a number or truth is the word itself).
    enum F {
        Number(i64),
        Text(u32),
        Truth(i64),
    }

    /// Shows a record `E` with the named fields, built in the heap, and gives the output.
    fn shown(texts: &[&[u8]], fields: &[(&str, F)]) -> String {
        let mut descs = Module::default();
        let mut list = Vec::new();
        for (name, f) in fields {
            let d = match f {
                F::Number(_) => Desc::Number,
                F::Text(_) => Desc::Text,
                F::Truth(_) => Desc::Truth,
            };
            list.push((name.to_string(), descs.desc(d)));
        }
        let record = Desc::Record {
            name: "E".into(),
            fields: list,
        };
        let at = descs.desc(record);
        let mut body = vec![Const(A, 8 * fields.len() as i64), Push(A)];
        body.extend([Const(A, 0), Push(A), Call("alloc".into()), StoreSlot(1, A)]);
        for (i, (_, f)) in fields.iter().enumerate() {
            match f {
                F::Number(n) | F::Truth(n) => body.push(Const(B, *n)),
                F::Text(t) => body.push(AddressOf(B, Data::Text(*t))),
            }
            let store = Store {
                base: A,
                offset: 8 * i as i32,
                from: B,
            };
            body.extend([LoadSlot(A, 1), store]);
        }
        body.extend([
            LoadSlot(A, 1),
            Push(A),
            AddressOf(A, Data::Desc(at)),
            Push(A),
        ]);
        body.extend([Const(A, 7), Push(A)]);
        body.extend([Call("show_value".into()), Call("flush".into())]);
        let mut m = program(body, texts);
        m.functions[0].slots = 1;
        m.functions[0].body[0] = Enter(1);
        m.descs = descs.descs;
        String::from_utf8(run(&m).stdout).unwrap()
    }

    #[test]
    fn a_record_shows_its_fields_in_source_form() {
        let out = shown(
            &[b"say \"hi\"", b""],
            &[
                ("name", F::Text(0)),
                ("amount", F::Number(-15000)),
                ("paid", F::Truth(0)),
                ("e", F::Text(1)),
                ("ok", F::Truth(1)),
            ],
        );
        assert_eq!(
            out,
            "E with name \"say \"\"hi\"\"\", amount -1.5, paid no, e \"\", ok yes"
        );
    }

    #[test]
    fn a_record_with_one_field_has_no_comma() {
        assert_eq!(shown(&[], &[("n", F::Number(10000))]), "E with n 1");
    }

    #[test]
    fn a_long_text_with_quotes_is_doubled_run_by_run() {
        let mut text = vec![b'x'; 5000];
        for at in [0, 1, 2, 2500, 4999] {
            text[at] = b'"';
        }
        let want: String = text
            .iter()
            .flat_map(|&b| if b == b'"' { vec![b'"'; 2] } else { vec![b] })
            .map(char::from)
            .collect();
        let out = shown(&[&text], &[("t", F::Text(0))]);
        assert_eq!(out, format!("E with t \"{want}\""));
    }

    /// Shows a list of numbers with `words` as its items, built in the heap: a header
    /// `[count, capacity, items]` with the items right after it.
    fn shown_list(words: &[i64]) -> String {
        let mut descs = Module::default();
        let item = descs.desc(Desc::Number);
        let list = descs.desc(Desc::List(item));
        let size = 24 + 8 * words.len() as i64;
        let mut body = vec![Const(A, size), Push(A), Const(A, 0), Push(A)];
        body.extend([Call("alloc".into()), StoreSlot(1, A)]);
        let stores = [(0, words.len() as i64), (8, words.len() as i64)];
        for (offset, word) in stores
            .into_iter()
            .chain((24..).step_by(8).zip(words.iter().copied()))
        {
            body.extend([Const(B, word), LoadSlot(A, 1)]);
            body.push(Store {
                base: A,
                offset,
                from: B,
            });
        }
        body.extend([LoadSlot(B, 1), AddImm(B, 24), LoadSlot(A, 1)]);
        body.push(Store {
            base: A,
            offset: 16,
            from: B,
        });
        body.extend([
            LoadSlot(A, 1),
            Push(A),
            AddressOf(A, Data::Desc(list)),
            Push(A),
        ]);
        body.extend([Const(A, 7), Push(A)]);
        body.extend([Call("show_value".into()), Call("flush".into())]);
        let mut m = program(body, &[]);
        m.functions[0].slots = 1;
        m.functions[0].body[0] = Enter(1);
        m.descs = descs.descs;
        String::from_utf8(run(&m).stdout).unwrap()
    }

    #[test]
    fn a_list_shows_its_items_and_an_empty_one_names_its_type() {
        assert_eq!(shown_list(&[40000, 90000]), "list of 4, 9");
        assert_eq!(shown_list(&[]), "empty list of number");
    }

    fn shown_heap(build: impl FnOnce(&mut Heap, &mut Module) -> (u32, u32)) -> String {
        let (mut h, mut d) = (Heap::default(), Module::default());
        let (list, desc) = build(&mut h, &mut d);
        String::from_utf8(h.call("show_value", &[list], desc, d)).unwrap()
    }

    #[test]
    fn a_text_list_shows_quotes_doubled_and_an_empty_text() {
        let out = shown_heap(|h, d| {
            let text = d.desc(Desc::Text);
            (h.list(&[W::T(0), W::T(1)]), d.desc(Desc::List(text)))
        });
        assert_eq!(out, "list of \"a\"\"b\", \"\"");
    }

    /// A record `E` of a text and a number, and the list type of it.
    fn records(d: &mut Module) -> u32 {
        let (text, number) = (d.desc(Desc::Text), d.desc(Desc::Number));
        let fields = vec![("name".into(), text), ("n".into(), number)];
        let record = d.desc(Desc::Record {
            name: "E".into(),
            fields,
        });
        d.desc(Desc::List(record))
    }

    #[test]
    fn a_list_of_records_shows_each_in_parentheses() {
        let out = shown_heap(|h, d| {
            let a = h.block(&[W::T(2), W::N(10000)]);
            let b = h.block(&[W::T(3), W::N(20000)]);
            (h.list(&[W::S(a), W::S(b)]), records(d))
        });
        assert_eq!(
            out,
            "list of (E with name \"x\", n 1), (E with name \"y\", n 2)"
        );
    }

    #[test]
    fn an_empty_list_names_its_record_item_type() {
        assert_eq!(
            shown_heap(|h, d| (h.list(&[]), records(d))),
            "empty list of E"
        );
    }
}
