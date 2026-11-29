//! Tests of the JSON writers: the exact bytes `json_bytes`, `json_int`, `json_text` and
//! `json_value` write for each kind of input.

use super::Backend;
use super::heap_tests::{Heap, W};
use super::tests::program_for;
use super::tests::{program, run};
use super::trace_state::ESCAPING;
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Desc, Global, Inst, Inst::*, Module};

/// What `json_bytes` writes for `bytes`, flushed to standard output.
fn escaped(bytes: &[u8]) -> Vec<u8> {
    let body = vec![
        AddressOf(A, Data::Text(0)),
        AddImm(A, 8),
        Push(A),
        Const(A, bytes.len() as i64),
        Push(A),
        Call("json_bytes".into()),
        Call("flush".into()),
    ];
    let o = run(&program(body, &[bytes]));
    assert_eq!(o.status, 0);
    o.stdout
}

#[test]
fn json_escape_host_agrees_with_json_bytes() {
    let inputs = [
        "",
        "plain",
        "a\"b\\c",
        "\n\r\t",
        "\u{1}\u{1f}\u{7f}\u{b}\n",
        "é€a😀b",
        "x is \"yes\" and y is at least 1.5",
    ];
    for text in inputs {
        let host = super::json::json_escape_host(text);
        assert_eq!(host.as_bytes(), escaped(text.as_bytes()), "{text:?}");
    }
}

#[test]
fn quote_and_backslash_get_a_backslash() {
    assert_eq!(escaped(b"a\"b\\c"), b"a\\\"b\\\\c");
}

#[test]
fn newline_return_and_tab_have_short_forms() {
    assert_eq!(escaped(b"\n\r\t"), b"\\n\\r\\t");
}

#[test]
fn other_control_bytes_and_delete_are_lower_case_u_escapes() {
    assert_eq!(escaped(&[0x01]), b"\\u0001");
    assert_eq!(escaped(&[0x1f]), b"\\u001f");
    assert_eq!(escaped(&[0x7f]), b"\\u007f");
    assert_eq!(escaped(&[0x0b, 0x0a]), b"\\u000b\\n");
}

#[test]
fn valid_multi_byte_sequences_pass_unchanged() {
    assert_eq!(escaped("é".as_bytes()), "é".as_bytes());
    assert_eq!(escaped("€".as_bytes()), "€".as_bytes());
    assert_eq!(escaped("a😀b".as_bytes()), "a😀b".as_bytes());
}

#[test]
fn each_byte_that_starts_no_valid_sequence_becomes_the_replacement_character() {
    assert_eq!(escaped(&[0x80]), "\u{FFFD}".as_bytes());
    assert_eq!(escaped(b"\xC3A"), "\u{FFFD}A".as_bytes());
    assert_eq!(escaped(&[0xC0, 0x80]), "\u{FFFD}\u{FFFD}".as_bytes());
    assert_eq!(escaped(&[0xE2, 0x82]), "\u{FFFD}\u{FFFD}".as_bytes());
}

#[test]
fn nothing_in_gives_nothing_out() {
    assert_eq!(escaped(b""), b"");
}

#[test]
fn five_thousand_escaped_quotes_arrive_whole() {
    assert_eq!(escaped(&[b'"'; 5000]), b"\\\"".repeat(5000));
}

/// What the runtime routine `name` writes when called with `args` pushed first to last, with
/// `texts` as the module's texts and `d` holding the descriptors; flushed to standard output.
fn written(name: &str, args: Vec<Inst>, texts: &[&[u8]], d: Module) -> String {
    let mut body = Vec::new();
    for a in args {
        body.extend([a, Push(A)]);
    }
    body.extend([Call(name.into()), Call("flush".into())]);
    let mut m = program(body, texts);
    m.descs = d.descs;
    let o = run(&m);
    assert_eq!(o.status, 0);
    String::from_utf8(o.stdout).unwrap()
}

/// What `json_value` writes for the scalar `value` of the type `kind` (descriptor 0).
fn scalar(value: Inst, kind: Desc, texts: &[&[u8]]) -> String {
    let mut d = Module::default();
    d.desc(kind);
    written(
        "json_value",
        vec![value, AddressOf(A, Data::Desc(0)), Const(A, 7)],
        texts,
        d,
    )
}

#[test]
fn a_number_is_its_show_form_in_a_string() {
    let number = |n| scalar(Const(A, n), Desc::Number, &[]);
    assert_eq!(number(1_205_000), r#"{"number":"120.5"}"#);
    assert_eq!(number(-30_000), r#"{"number":"-3"}"#);
    assert_eq!(number(0), r#"{"number":"0"}"#);
}

#[test]
fn a_text_is_escaped_not_doubled() {
    let text = scalar(AddressOf(A, Data::Text(0)), Desc::Text, &[b"say \"hi\""]);
    assert_eq!(text, r#"{"text":"say \"hi\""}"#);
}

#[test]
fn a_truth_is_yes_or_no() {
    let truth = |n| scalar(Const(A, n), Desc::Truth, &[]);
    assert_eq!(truth(1), r#"{"truth":"yes"}"#);
    assert_eq!(truth(0), r#"{"truth":"no"}"#);
}

#[test]
fn json_int_writes_a_whole_number_in_decimal() {
    let int = |n| written("json_int", vec![Const(A, n)], &[], Module::default());
    assert_eq!(int(0), "0");
    assert_eq!(int(7), "7");
    assert_eq!(int(1_234_567), "1234567");
    assert_eq!(int(-10), "-10");
}

/// The descriptors of an `Expense` (a text `name`, a number `amount`, a truth `paid`) and of
/// lists of numbers and of expenses: `[expense, numbers, expenses]`.
fn types() -> (Module, [u32; 3]) {
    let mut d = Module::default();
    let (number, text, truth) = (
        d.desc(Desc::Number),
        d.desc(Desc::Text),
        d.desc(Desc::Truth),
    );
    let fields = vec![
        ("name".into(), text),
        ("amount".into(), number),
        ("paid".into(), truth),
    ];
    let expense = d.desc(Desc::Record {
        name: "Expense".into(),
        fields,
    });
    let (numbers, expenses) = (d.desc(Desc::List(number)), d.desc(Desc::List(expense)));
    (d, [expense, numbers, expenses])
}

/// What `json_value` writes for the value in slot `value` of `h`, of the type `desc`; the
/// module's texts are `tea` and `rent`.
fn json_of(h: Heap, value: u32, desc: u32, d: Module) -> String {
    let out = h.call_with(&[b"tea", b"rent"], "json_value", &[value], desc, d);
    String::from_utf8(out).unwrap()
}

const TEA: &str = r#"{"record":"Expense","fields":{"name":{"text":"tea"},"amount":{"number":"2.5"},"paid":{"truth":"no"}}}"#;
const RENT: &str = r#"{"record":"Expense","fields":{"name":{"text":"rent"},"amount":{"number":"900"},"paid":{"truth":"yes"}}}"#;

#[test]
fn a_record_has_its_fields_in_declaration_order() {
    let (d, [expense, ..]) = types();
    let mut h = Heap::default();
    let tea = h.block(&[W::T(0), W::N(25_000), W::N(0)]);
    assert_eq!(json_of(h, tea, expense, d), TEA);
}

#[test]
fn a_list_of_numbers_has_a_number_for_each_item() {
    let (d, [_, numbers, _]) = types();
    let mut h = Heap::default();
    let list = h.list(&[W::N(10_000), W::N(20_000)]);
    let want = r#"{"list":[{"number":"1"},{"number":"2"}]}"#;
    assert_eq!(json_of(h, list, numbers, d), want);
}

#[test]
fn an_empty_list_is_an_empty_array() {
    let (d, [_, numbers, _]) = types();
    let mut h = Heap::default();
    let list = h.list(&[]);
    assert_eq!(json_of(h, list, numbers, d), r#"{"list":[]}"#);
}

#[test]
fn a_list_of_records_has_a_record_for_each_item() {
    let (d, [.., expenses]) = types();
    let mut h = Heap::default();
    let tea = h.block(&[W::T(0), W::N(25_000), W::N(0)]);
    let rent = h.block(&[W::T(1), W::N(9_000_000), W::N(1)]);
    let list = h.list(&[W::S(tea), W::S(rent)]);
    let want = format!(r#"{{"list":[{TEA},{RENT}]}}"#);
    assert_eq!(json_of(h, list, expenses, d), want);
}

#[test]
fn json_text_with_escaping_off_quotes_plainly_and_leaves_it_off() {
    let body = vec![
        AddressOf(A, Data::Text(0)),
        Push(A),
        Call("json_text".into()),
        AddressOf(B, Data::Global(Global::TraceState)),
        Load {
            to: A,
            base: B,
            offset: ESCAPING,
        },
        Push(A),
        Call("out_number".into()),
        Call("flush".into()),
    ];
    let o = run(&program_for(Backend::Trace, body, &[b"a\"b"]));
    // The quotes are bare, the inner quote has one backslash, and ESCAPING reads 0 after.
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "\"a\\\"b\"0");
}

#[test]
fn a_quote_in_a_record_field_text_is_escaped() {
    let (d, [expense, ..]) = types();
    let mut h = Heap::default();
    let tea = h.block(&[W::T(0), W::N(25_000), W::N(0)]);
    let out = h.call_with(&[b"say \"hi\""], "json_value", &[tea], expense, d);
    let want = TEA.replace("tea", r#"say \"hi\""#);
    assert_eq!(String::from_utf8(out).unwrap(), want);
}

#[test]
fn a_quote_in_a_list_text_item_is_escaped() {
    let mut d = Module::default();
    let text = d.desc(Desc::Text);
    let texts = d.desc(Desc::List(text));
    let mut h = Heap::default();
    let list = h.list(&[W::T(0)]);
    let out = h.call_with(&[b"say \"hi\""], "json_value", &[list], texts, d);
    let want = r#"{"list":[{"text":"say \"hi\""}]}"#;
    assert_eq!(String::from_utf8(out).unwrap(), want);
}

/// The descriptors of a `Cell` (a number `n` and a `next` that is a `Cell or nothing`), of
/// `Cell or nothing`, and of a number that may be nothing: `[cell, maybe_cell, maybe_number]`.
fn cells() -> (Module, [u32; 3]) {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let cell = d.reserve_desc();
    let next = d.desc(Desc::Maybe(cell));
    d.set_desc(
        cell,
        Desc::Record {
            name: "Cell".into(),
            fields: vec![("n".into(), number), ("next".into(), next)],
        },
    );
    let maybe_number = d.desc(Desc::Maybe(number));
    (d, [cell, next, maybe_number])
}

#[test]
fn nothing_is_written_with_its_type() {
    let (d, [_, maybe_cell, _]) = cells();
    let mut h = Heap::default();
    let none = h.nothing();
    assert_eq!(json_of(h, none, maybe_cell, d), r#"{"nothing":"Cell"}"#);
}

#[test]
fn a_maybe_number_is_unboxed_or_nothing() {
    let (d, [.., maybe_number]) = cells();
    let mut h = Heap::default();
    let boxed = h.block(&[W::N(25_000)]);
    assert_eq!(json_of(h, boxed, maybe_number, d), r#"{"number":"2.5"}"#);
    let (d, [.., maybe_number]) = cells();
    let mut h = Heap::default();
    let none = h.nothing();
    assert_eq!(json_of(h, none, maybe_number, d), r#"{"nothing":"number"}"#);
}

#[test]
fn nested_values_are_written_whole() {
    // A cell holds a cell that holds nothing: records inside records, nothing at the end.
    let (d, [cell, ..]) = cells();
    let mut h = Heap::default();
    let last = h.block(&[W::N(20_000), W::N(0)]);
    let first = h.block(&[W::N(10_000), W::S(last)]);
    let inner = r#"{"record":"Cell","fields":{"n":{"number":"2"},"next":{"nothing":"Cell"}}}"#;
    let want = format!(r#"{{"record":"Cell","fields":{{"n":{{"number":"1"}},"next":{inner}}}}}"#);
    assert_eq!(json_of(h, first, cell, d), want);
}

#[test]
fn a_grid_and_the_fields_after_a_nested_one_come_out_in_order() {
    let mut d = Module::default();
    let number = d.desc(Desc::Number);
    let row = d.desc(Desc::List(number));
    let grid = d.desc(Desc::List(row));
    let fields = vec![
        ("a".into(), number),
        ("g".into(), grid),
        ("b".into(), number),
    ];
    let board = d.desc(Desc::Record {
        name: "Board".into(),
        fields,
    });
    let mut h = Heap::default();
    let (r1, r2) = (h.list(&[W::N(10_000), W::N(20_000)]), h.list(&[]));
    let g = h.list(&[W::S(r1), W::S(r2)]);
    let b = h.block(&[W::N(30_000), W::S(g), W::N(40_000)]);
    let n = |x: &str| format!(r#"{{"number":"{x}"}}"#);
    let rows = format!(r#"{{"list":[{},{}]}}"#, n("1"), n("2"));
    let grid = format!(r#"{{"list":[{rows},{{"list":[]}}]}}"#);
    let want = format!(
        r#"{{"record":"Board","fields":{{"a":{},"g":{grid},"b":{}}}}}"#,
        n("3"),
        n("4")
    );
    assert_eq!(json_of(h, b, board, d), want);
}

#[test]
fn writing_a_flat_record_and_a_long_list_allocates_only_the_work_list_once() {
    // The work list (288 bytes: a 32-byte header block and a 256-byte items block) is made by
    // the first write; scalars never push an entry.
    let (d, [expense, numbers, _]) = types();
    let mut h = Heap::default();
    let tea = h.block(&[W::T(0), W::N(25_000), W::N(0)]);
    let items: Vec<W> = (0..100).map(|_| W::N(10_000)).collect();
    let long = h.list(&items);
    for (value, desc) in [(tea, expense), (tea, expense), (long, numbers)] {
        let mark = h.mark();
        h.json(value, desc);
        h.print_growth(mark);
    }
    let out = String::from_utf8(h.finish_with(&[b"tea"], d)).unwrap();
    let number = r#"{"number":"1"}"#;
    let list = format!(r#"{{"list":[{}]}}"#, vec![number; 100].join(","));
    assert_eq!(out, format!("{TEA_ONLY}0.0288{TEA_ONLY}0{list}0"));
}

#[test]
fn writing_a_long_list_of_records_with_list_fields_does_not_grow_the_work_list() {
    // One resume entry per container, not one entry per item: 100 records, each holding a list.
    let mut d = Module::default();
    let (number, text) = (d.desc(Desc::Number), d.desc(Desc::Text));
    let tags = d.desc(Desc::List(number));
    let fields = vec![("name".into(), text), ("tags".into(), tags)];
    let row = d.desc(Desc::Record {
        name: "Row".into(),
        fields,
    });
    let rows = d.desc(Desc::List(row));
    let mut h = Heap::default();
    let tag_list = h.list(&[W::N(10_000)]);
    let one = h.block(&[W::T(0), W::S(tag_list)]);
    let items: Vec<W> = (0..100).map(|_| W::S(one)).collect();
    let long = h.list(&items);
    for (value, desc) in [(one, row), (long, rows)] {
        let mark = h.mark();
        h.json(value, desc);
        h.print_growth(mark);
    }
    let out = String::from_utf8(h.finish_with(&[b"tea"], d)).unwrap();
    let one =
        r#"{"record":"Row","fields":{"name":{"text":"tea"},"tags":{"list":[{"number":"1"}]}}}"#;
    let list = format!(r#"{{"list":[{}]}}"#, vec![one; 100].join(","));
    assert_eq!(out, format!("{one}0.0288{list}0"));
}

const TEA_ONLY: &str = r#"{"record":"Expense","fields":{"name":{"text":"tea"},"amount":{"number":"2.5"},"paid":{"truth":"no"}}}"#;
