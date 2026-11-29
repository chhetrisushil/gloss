//! The blocks the runtime abandons are freed: counted with `Heap::live_blocks`.

use super::heap_tests::{Heap, W};
use crate::ir::Reg::A;
use crate::ir::Reg::B;
use crate::ir::{Data, Desc, Global, Inst::*, Module};
use crate::irsim::Files;

/// Calls `routine` with the pushed `args`, each a slot to load or a constant, and leaves the
/// result in `to`.
pub(super) fn call(routine: &str, args: &[Result<u32, i64>], to: u32) -> Vec<crate::ir::Inst> {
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
    let (list, ignored) = (h.nothing(), h.nothing());
    h.run_code(call("list_new", &[Err(4), Err(7)], list));
    for n in 0..9 {
        h.run_code(call("list_push", &[Ok(list), Err(n), Err(7)], ignored));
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
    h.run_code([AddressOf(A, Data::Text(0)), StoreSlot(constant, A)]);
    h.run_code(call(
        "grow_text",
        &[Ok(constant), Err(0), Err(8), Err(7)],
        constant,
    ));
    h.live_blocks();
    assert_eq!(live(h), 3);
}

/// The descriptors of `Expense` records and of lists of them; the list's.
fn expenses(d: &mut Module) -> (u32, u32) {
    let kinds = [Desc::Text, Desc::Number, Desc::Truth].map(|k| d.desc(k));
    let names = ["name", "amount", "paid"].map(String::from);
    let fields = names.into_iter().zip(kinds).collect();
    let record = d.desc(Desc::Record {
        name: "Expense".into(),
        fields,
    });
    (record, d.desc(Desc::List(record)))
}

const FILE: &[u8] = b"name,amount,paid\nLunch,12.5,yes\nTea,3,no\n";

#[test]
fn reading_a_table_leaves_only_its_rows() {
    let mut d = Module::default();
    let (record, list_desc) = expenses(&mut d);
    let mut h = Heap::default();
    let (list, rows) = (h.nothing(), h.nothing());
    h.run_code(call("list_new", &[Err(4), Err(7)], list));
    for at in [Data::Text(0), Data::Text(1), Data::Desc(record)] {
        h.run_code([AddressOf(A, at), Push(A)]);
    }
    h.run_code([Const(A, 7), Push(A)]);
    h.run_code([
        LoadSlot(A, list),
        Push(A),
        Call("table_rows".into()),
        StoreSlot(rows, A),
    ]);
    // The list's two blocks, two records and the two name texts: the number and truth cells,
    // the cell lists, the scratch text, the header map and the cursor are all freed.
    h.live_blocks();
    // The rows keep their texts: later blocks must not land on them, and the table reads back.
    for n in [8, 24, 100, 5000] {
        h.block(&(0..n / 8).map(|_| W::N(-1)).collect::<Vec<_>>());
    }
    h.show(rows, list_desc);
    let out = String::from_utf8(h.finish_with(&[FILE, b"e.csv"], d)).unwrap();
    let rows = "list of (Expense with name \"Lunch\", amount 12.5, paid yes), \
        (Expense with name \"Tea\", amount 3, paid no)";
    assert_eq!(out, format!("0.0006{rows}"));
}

#[test]
fn saving_a_table_leaves_nothing_behind() {
    let mut d = Module::default();
    let (record, _) = expenses(&mut d);
    let mut h = Heap::default();
    let (list, rows) = (h.nothing(), h.nothing());
    h.run_code(call("list_new", &[Err(4), Err(7)], list));
    for at in [Data::Text(0), Data::Text(1), Data::Desc(record)] {
        h.run_code([AddressOf(A, at), Push(A)]);
    }
    h.run_code([Const(A, 7), Push(A), LoadSlot(A, list), Push(A)]);
    h.run_code([Call("table_rows".into()), StoreSlot(rows, A)]);
    h.live_blocks();
    // `table_save` writes a file and keeps no block of its own.
    h.run_code([
        LoadSlot(A, rows),
        Push(A),
        AddressOf(A, Data::Desc(record)),
        Push(A),
    ]);
    for text in 2..7 {
        h.run_code([AddressOf(A, Data::Text(text)), Push(A)]);
    }
    h.run_code([Const(A, 7), Push(A), Call("table_save".into())]);
    h.live_blocks();
    // `pretend_save` keeps its text in the tables block; a second save replaces the first text.
    let tables = h.block(&[W::N(0), W::N(0), W::N(0)]);
    h.run_code([
        LoadSlot(A, tables),
        AddressOf(B, Data::Global(Global::Tables)),
    ]);
    h.run_code([Store {
        base: B,
        offset: 0,
        from: A,
    }]);
    for _ in 0..2 {
        h.run_code([Const(A, 0), Push(A), LoadSlot(A, rows), Push(A)]);
        h.run_code([
            AddressOf(A, Data::Desc(record)),
            Push(A),
            Const(A, 7),
            Push(A),
        ]);
        h.run_code([Call("pretend_save".into())]);
    }
    h.live_blocks();
    let texts: [&[u8]; 7] = [
        FILE,
        b"e.csv",
        b".\0",
        b"e.csv\0",
        b"e.csv.gloss-new\0",
        b"e.csv",
        b".",
    ];
    let out = String::from_utf8(h.finish_with(&texts, d)).unwrap();
    assert_eq!(out, "0.00060.00060.0008");
}

#[test]
fn table_read_frees_the_text_of_the_file_it_read() {
    let mut d = Module::default();
    let (record, _) = expenses(&mut d);
    let mut h = Heap::default();
    let ignored = h.nothing();
    // The file is read, then a missing one: each gives a list of two blocks, and the rows of
    // the first add four; the file's text is gone, and a missing file has none to free.
    for (path, shown) in [(0, 1), (2, 3)] {
        for at in [Data::Text(path), Data::Text(shown), Data::Desc(record)] {
            h.run_code([AddressOf(A, at), Push(A)]);
        }
        h.run_code([Const(A, 7), Push(A), Call("table_read".into())]);
        h.run_code([StoreSlot(ignored, A)]);
        h.live_blocks();
    }
    let texts: [&[u8]; 4] = [b"e.csv\0", b"e.csv", b"no.csv\0", b"no.csv"];
    let mut files = Files::default();
    files.files.insert("e.csv".into(), FILE.to_vec());
    let out = h.finish_in(&texts, d, &mut files);
    assert_eq!(String::from_utf8(out).unwrap(), "0.00060.0008");
}
