//! The leak check: what it reports at an exit with status 0.

use super::heap::{Heap, heap_check};
use super::{Faults, Files, Outcome, run_with};
use crate::ir::{
    Data, Desc, Function, Global, Inst,
    Inst::*,
    Module, Prim,
    Reg::{A, B},
};

/// `_start` with `slots` slots, running `body`, then exiting with `status`.
fn program(slots: u32, body: Vec<Inst>, status: i64) -> Module {
    let mut code = vec![Enter(slots)];
    code.extend(body);
    code.extend([Const(A, status), Push(A), System(Prim::Exit)]);
    let called: Vec<String> = code
        .iter()
        .filter_map(|i| {
            if let Call(n) = i {
                Some(n.clone())
            } else {
                None
            }
        })
        .collect();
    let mut m = Module::default();
    let start = Function {
        name: "_start".into(),
        params: 0,
        slots,
        body: code,
    };
    m.functions.push(start);
    crate::runtime::add_reachable(&mut m, &called);
    m
}

/// Makes a block with the runtime's `alloc`, keeping it in `slot`.
fn alloc(slot: u32) -> Vec<Inst> {
    let size = [Const(A, 16), Push(A), Const(A, 0), Push(A)];
    let call = [Call("alloc".into()), StoreSlot(slot, A)];
    size.into_iter().chain(call).collect()
}

/// Gives the block in `slot` back with the runtime's `free`.
fn free(slot: u32) -> Vec<Inst> {
    vec![LoadSlot(A, slot), Push(A), Call("free".into())]
}

fn checked(m: &Module, files: &mut Files) -> Outcome {
    run_with(m, "_start", b"", &[], Faults::default(), files)
}

fn heap_of(slots: u32, body: Vec<Inst>, status: i64) -> (i32, Option<String>) {
    let o = checked(&program(slots, body, status), &mut Files::default());
    (o.status, o.heap)
}

#[test]
fn a_program_that_frees_everything_passes() {
    let body = [alloc(1), alloc(2), free(2), free(1)].concat();
    assert_eq!(heap_of(2, body, 0), (0, None));
}

#[test]
fn a_leaked_block_is_reported() {
    let body = [alloc(1), alloc(2), free(2)].concat();
    let want = "heap check: 1 blocks leaked, 0 freed while still held";
    assert_eq!(heap_of(2, body, 0), (0, Some(want.to_string())));
}

#[test]
fn a_block_freed_twice_is_reported() {
    let body = [alloc(1), free(1), free(1)].concat();
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    assert_eq!(heap_of(1, body, 0), (0, Some(want.to_string())));
    // A leak and a double free in one program do not cancel out.
    let body = [alloc(1), alloc(2), free(1), free(1)].concat();
    let want = "heap check: 1 blocks leaked, 1 freed while still held";
    assert_eq!(heap_of(2, body, 0), (0, Some(want.to_string())));
}

/// `release(slot, text descriptor, line 7)`; `desc` is the descriptor's index.
fn release(slot: u32, desc: u32) -> Vec<Inst> {
    let load = [
        LoadSlot(A, slot),
        Push(A),
        AddressOf(A, Data::Desc(desc)),
        Push(A),
    ];
    let line = [Const(A, 7), Push(A), Call("release".into())];
    load.into_iter().chain(line).collect()
}

fn retain(slot: u32) -> Vec<Inst> {
    vec![LoadSlot(A, slot), Push(A), Call("retain".into())]
}

/// Runs `body` in a program that has a text descriptor (and a text constant), whose index
/// `body` is given.
fn with_text_desc(slots: u32, body: impl Fn(u32) -> Vec<Inst>) -> (i32, Option<String>) {
    with_desc(slots, |m| m.desc(Desc::Text), body)
}

fn with_desc(
    slots: u32,
    make: impl Fn(&mut Module) -> u32,
    body: impl Fn(u32) -> Vec<Inst>,
) -> (i32, Option<String>) {
    let mut m = program(slots, body(0), 0);
    m.texts.push(b"c".to_vec());
    let desc = make(&mut m);
    m.functions[0].body = program(slots, body(desc), 0).functions.remove(0).body;
    let o = checked(&m, &mut Files::default());
    (o.status, o.heap)
}

/// R22: a second `release` of a freed block is seen (its count of 0 would otherwise borrow from
/// the size field and make the block immortal, never reaching `free`).
#[test]
fn a_block_released_twice_is_reported() {
    let once = with_text_desc(1, |d| [alloc(1), release(1, d)].concat());
    assert_eq!(once, (0, None));
    let twice = with_text_desc(1, |d| [alloc(1), release(1, d), release(1, d)].concat());
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    assert_eq!(twice, (0, Some(want.to_string())));
}

/// R22: `release` of nothing or of a constant in read-only data is not a block held.
#[test]
fn release_of_nothing_and_of_a_constant_reports_nothing() {
    let none = with_text_desc(1, |d| {
        [vec![Const(A, 0), StoreSlot(1, A)], release(1, d)].concat()
    });
    assert_eq!(none, (0, None));
    let text = [AddressOf(A, Data::Text(0)), StoreSlot(1, A)];
    let constant = with_text_desc(1, |d| [text.to_vec(), release(1, d)].concat());
    assert_eq!(constant, (0, None));
}

/// R22: a pointer into a block, not its start, is no live block: it is flagged (the block itself
/// is freed properly, so the one complaint is the interior pointer).
#[test]
fn an_interior_pointer_retained_or_released_is_reported() {
    let interior = vec![LoadSlot(A, 1), AddImm(A, 8), StoreSlot(2, A)];
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    let by_retain = [alloc(1), interior.clone(), retain(2), free(1)].concat();
    assert_eq!(heap_of(2, by_retain, 0), (0, Some(want.to_string())));
    let by_release = with_text_desc(2, |d| {
        [alloc(1), interior.clone(), release(2, d), free(1)].concat()
    });
    assert_eq!(by_release, (0, Some(want.to_string())));
}

/// R22: a box (a `Maybe` number's one-word block) released twice is flagged once.
#[test]
fn a_box_released_twice_is_reported() {
    let boxed = |m: &mut Module| {
        let number = m.desc(Desc::Number);
        m.desc(Desc::Maybe(number))
    };
    let body = |d| [alloc(1), release(1, d), release(1, d)].concat();
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    assert_eq!(with_desc(1, boxed, body), (0, Some(want.to_string())));
}

/// R22: `retain` of a freed block is a block held after it was freed; nothing, a constant and a
/// live block are not.
#[test]
fn a_freed_block_retained_is_reported() {
    let body = [alloc(1), free(1), retain(1)].concat();
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    assert_eq!(heap_of(1, body, 0), (0, Some(want.to_string())));
    let live = [alloc(1), retain(1), free(1)].concat();
    assert_eq!(heap_of(1, live, 0), (0, None));
    let none = [vec![Const(A, 0), StoreSlot(1, A)], retain(1)].concat();
    assert_eq!(heap_of(1, none, 0), (0, None));
    let constant = [
        vec![AddressOf(A, Data::Text(0)), StoreSlot(1, A)],
        retain(1),
    ]
    .concat();
    let mut m = program(1, constant, 0);
    m.texts.push(b"c".to_vec());
    assert_eq!(checked(&m, &mut Files::default()).heap, None);
}

#[test]
fn a_failing_run_is_not_checked() {
    assert_eq!(heap_of(1, alloc(1), 2), (2, None));
}

/// Lowers `text` for a real build (`tests` false) or a test build, and runs it with the check.
fn lowered(text: &str, tests: bool, files: &mut Files) -> Outcome {
    let src = crate::source::Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = crate::check::check(&program, &src).types.expect("checks");
    let lower = if tests {
        crate::lower::lower_tests
    } else {
        crate::lower::lower
    };
    let module = lower(&program, &types, &src).expect("lowers");
    run_with(&module, "_start", b"", &[], Faults::default(), files)
}

/// The test build of `text`, run with the check, where each test named in `leaks` first makes a
/// block that nothing holds (frames free what they store now, so a program cannot leak one).
fn leaking(text: &str, leaks: &[&str]) -> Option<String> {
    let src = crate::source::Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = crate::check::check(&program, &src).types.expect("checks");
    let mut module = crate::lower::lower_tests(&program, &types, &src).expect("lowers");
    for f in module
        .functions
        .iter_mut()
        .filter(|f| leaks.contains(&f.name.as_str()))
    {
        let at = f.body.iter().rposition(|i| matches!(i, Return));
        let at = at.expect("a test body ends in a Return");
        let make = [
            Const(A, 16),
            Push(A),
            Const(A, 0),
            Push(A),
            Call("alloc".into()),
        ];
        f.body.splice(at..at, make);
    }
    checked(&module, &mut Files::default()).heap
}

/// The test runner's parent frees the two count texts it prints, so it leaks nothing. Every
/// complaint is kept: a child's names its test, and a sum line follows when more than one run
/// leaked. A stored text no longer leaks (Task 9), so a child leaks a block of its own.
#[test]
fn each_test_child_is_checked() {
    let text = "feature start\n  show 1\n\ntest \"a\"\n  show 1\n\ntest \"b\"\n  show 2\n";
    let line =
        |n: u32, who: &str| format!("heap check{who}: {n} blocks leaked, 0 freed while still held");
    assert_eq!(leaking(text, &[]), None);
    let first = [line(1, " in test \"a\"")];
    assert_eq!(leaking(text, &["t_0"]).unwrap(), first.join("\n"));
    let second = [line(1, " in test \"b\"")];
    assert_eq!(leaking(text, &["t_1"]).unwrap(), second.join("\n"));
    // Both children leak: neither is lost, and the sum counts both.
    let both = [
        line(1, " in test \"a\""),
        line(1, " in test \"b\""),
        line(2, ""),
    ];
    assert_eq!(leaking(text, &["t_0", "t_1"]).unwrap(), both.join("\n"));
}

/// A block freed twice that a root still reaches is one block held, plus the one extra free.
#[test]
fn a_reached_block_freed_twice_counts_once() {
    // TestState's answers word is a root, so the freed block `x` is reached through it.
    let reach = |slot| {
        let state = Data::Global(Global::TestState);
        let at = 8 * i32::try_from(crate::runtime::ANSWERS).unwrap();
        let store = Store {
            base: B,
            offset: at,
            from: A,
        };
        [LoadSlot(A, slot), AddressOf(B, state), store].to_vec()
    };
    let body = [alloc(1), free(1), free(1), reach(1)].concat();
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    assert_eq!(heap_of(1, body, 0), (0, Some(want.to_string())));
}

/// Builds the blocks of one table of `Rec { box: number or nothing, grid: list of list of
/// number }` in memory and runs the check on them: with the table's descriptor recorded, a
/// `Maybe` number's box and every block of the nested lists are reached; a block nothing
/// reaches is the one leak.
#[test]
fn a_box_and_nested_lists_are_reached_by_kind() {
    use crate::irsim::machine::Machine;
    let mut m = Module::default();
    let number = m.desc(Desc::Number);
    let maybe = m.desc(Desc::Maybe(number));
    let row = m.desc(Desc::List(number));
    let grid = m.desc(Desc::List(row));
    let fields = vec![("box".to_string(), maybe), ("grid".to_string(), grid)];
    let rec = m.desc(Desc::Record {
        name: "Rec".into(),
        fields,
    });
    m.table_records = vec![Some(rec)];
    let init = vec![Enter(0), Const(A, 16), Call("list_new".into()), Return];
    let f = Function {
        name: "tables_init".into(),
        params: 0,
        slots: 0,
        body: init,
    };
    m.functions.push(f);
    let mut machine = Machine::new(&m);
    let mut heap = Heap::default();
    // Addresses of the blocks, each at least 64 bytes apart.
    let at = |n: u64| 0x4000_0000_0000 + 64 * n;
    let mut put = |block: u64, words: &[u64]| {
        heap.allocated(block);
        // Each block is held once, so its count is 1.
        machine.memory.write(block - 8, 1);
        for (i, w) in words.iter().enumerate() {
            machine.memory.write(block + 8 * i as u64, *w as i64);
        }
    };
    let (tables, list, items, record, boxed) = (at(1), at(2), at(3), at(4), at(5));
    let (grid_list, grid_items, row_list, row_items) = (at(6), at(7), at(8), at(9));
    put(tables, &[list, 1]);
    put(list, &[1, 4, items]);
    put(items, &[record]);
    put(record, &[boxed, grid_list]);
    put(boxed, &[7]);
    put(grid_list, &[1, 4, grid_items]);
    put(grid_items, &[row_list]);
    put(row_list, &[1, 4, row_items]);
    put(row_items, &[3]);
    let tables_word = machine.memory.address_of(Data::Global(Global::Tables));
    machine.memory.write(tables_word, tables as i64);
    machine.heap = Some(heap);
    assert_eq!(heap_check(&machine), Ok(()));
    machine.heap.as_mut().unwrap().allocated(at(20));
    let want = "heap check: 1 blocks leaked, 0 freed while still held";
    assert_eq!(heap_check(&machine), Err(want.to_string()));
}

const ROWS: &str = "record Row\n  n as number\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  load rows\n  show count of rows\n";

/// A program that only loads a table and shows a count leaks nothing: `load` releases the empty
/// list `tables_init` made (a header and its items) once the new one is
/// stored. The rows, their texts and every block the reader used are not leaks: the rows are
/// reached from the table's list by its descriptor, and without that walk each row and text
/// would be counted too.
#[test]
fn table_rows_are_roots() {
    let mut files = Files::default();
    let csv = b"n,name\n1,a\n2,b\n3,c\n".to_vec();
    files.files.insert("rows.csv".to_string(), csv);
    let o = lowered(ROWS, false, &mut files);
    assert_eq!((o.status, o.stdout), (0, b"3\n".to_vec()));
    assert_eq!(o.heap, None);
}

/// Two tables whose records have the same size but different field types: the second table is
/// loaded first, and the first table's first row has `n` 0, which reads as a null text. A guess
/// from the rows would take `Row2` for the first table and miss its names.
#[test]
fn each_table_walks_its_own_record_descriptor() {
    let text = "record Row\n  n as number\n  name as text\n\nrecord Row2\n  name as text\n  n as number\n\ntable a of Row in \"a.csv\"\ntable b of Row2 in \"b.csv\"\n\nfeature start\n  load b\n  load a\n  show count of a\n";
    let mut files = Files::default();
    files
        .files
        .insert("a.csv".into(), b"n,name\n0,x\n1,y\n".to_vec());
    files
        .files
        .insert("b.csv".into(), b"name,n\nz,5\n".to_vec());
    let o = lowered(text, false, &mut files);
    assert_eq!((o.status, o.stdout), (0, b"2\n".to_vec()));
    // Each `load` released the list `tables_init` made.
    assert_eq!(o.heap, None);
}

/// An entry that returns (no `Exit`) is checked too, like one that exits with status 0.
#[test]
fn an_entry_that_returns_is_checked() {
    let mut m = Module::default();
    let body = [vec![Enter(1)], alloc(1), vec![Return]].concat();
    let start = Function {
        name: "_start".into(),
        params: 0,
        slots: 1,
        body,
    };
    m.functions.push(start);
    crate::runtime::add_reachable(&mut m, &["alloc".to_string()]);
    let o = checked(&m, &mut Files::default());
    let want = "heap check: 1 blocks leaked, 0 freed while still held";
    assert_eq!((o.status, o.heap), (0, Some(want.to_string())));
}

/// A heap of blocks written by hand, each `(address, count, words)`, with the globals in `roots`
/// pointing at blocks; the result of the check over it.
fn hand_built(blocks: &[(u64, u64, &[u64])], roots: &[(Global, u64)]) -> Result<(), String> {
    use crate::irsim::machine::Machine;
    let m = Module::default();
    let mut machine = Machine::new(&m);
    let mut heap = Heap::default();
    for (block, count, words) in blocks {
        heap.allocated(*block);
        machine.memory.write(block - 8, *count as i64);
        for (i, w) in words.iter().enumerate() {
            machine.memory.write(block + 8 * i as u64, *w as i64);
        }
    }
    for (global, block) in roots {
        let word = machine.memory.address_of(Data::Global(*global));
        machine.memory.write(word, *block as i64);
    }
    machine.heap = Some(heap);
    heap_check(&machine)
}

/// A live block whose count is not the number of references that reach it is reported, whether
/// the count is one too high or one too low, and an immortal block is not.
#[test]
fn a_block_whose_count_is_not_its_references_is_reported() {
    let at = |n: u64| 0x4000_0000_0000 + 64 * n;
    let (list, items) = (at(1), at(2));
    let want = "heap check: 0 blocks leaked, 0 freed while still held, \
                1 with a count that is not the number of references";
    let roots = [(Global::EqualWork, list)];
    let list_words = [0, 4, items];
    assert_eq!(
        hand_built(&[(list, 1, &list_words), (items, 1, &[])], &roots),
        Ok(())
    );
    // One too high: a count of 2 with one holder.
    let high = hand_built(&[(list, 2, &list_words), (items, 1, &[])], &roots);
    assert_eq!(high, Err(want.to_string()));
    // One too low: a count of 1 with two holders.
    let roots = [(Global::EqualWork, list), (Global::ShowWork, list)];
    let low = hand_built(&[(list, 1, &list_words), (items, 1, &[])], &roots);
    assert_eq!(low, Err(want.to_string()));
    let two = hand_built(&[(list, 2, &list_words), (items, 1, &[])], &roots);
    assert_eq!(two, Ok(()));
    // An immortal block is never counted.
    let roots = [(Global::EqualWork, list)];
    let forever = hand_built(&[(list, 0xFFFF_FFFF, &list_words), (items, 1, &[])], &roots);
    assert_eq!(forever, Ok(()));
}

/// A load or a store into a freed block that was not handed out again stops the run, but a block
/// handed out again may be read, and `alloc` and `free` may write the blocks they manage.
#[test]
#[should_panic(expected = "touches a heap block that was freed and not handed out again")]
fn a_load_from_a_freed_block_fails() {
    let read = [
        LoadSlot(A, 1),
        Load {
            to: B,
            base: A,
            offset: 8,
        },
    ];
    heap_of(1, [alloc(1), free(1), read.to_vec()].concat(), 0);
}

#[test]
#[should_panic(expected = "touches a heap block that was freed and not handed out again")]
fn a_store_into_a_freed_block_fails() {
    let write = [
        LoadSlot(A, 1),
        Const(B, 7),
        Store {
            base: A,
            offset: 8,
            from: B,
        },
    ];
    heap_of(1, [alloc(1), free(1), write.to_vec()].concat(), 0);
}

#[test]
fn a_block_handed_out_again_may_be_read_and_written() {
    let touch = [
        LoadSlot(A, 2),
        Const(B, 7),
        Store {
            base: A,
            offset: 8,
            from: B,
        },
        Load {
            to: B,
            base: A,
            offset: 8,
        },
    ];
    let body = [alloc(1), free(1), alloc(2), touch.to_vec(), free(2)].concat();
    assert_eq!(heap_of(2, body, 0), (0, None));
}

/// R41: `release` may read the header word of the block it was passed, even a freed one, and
/// nothing else of a freed block: a child freed while its record still holds it fails.
#[test]
#[should_panic(expected = "touches a heap block that was freed and not handed out again")]
fn release_reading_a_freed_child_fails() {
    let record = |m: &mut Module| {
        let text = m.desc(Desc::Text);
        let fields = vec![("t".to_string(), text)];
        m.desc(Desc::Record {
            name: "R".into(),
            fields,
        })
    };
    let hold = vec![
        LoadSlot(A, 2),
        LoadSlot(B, 1),
        Store {
            base: B,
            offset: 0,
            from: A,
        },
    ];
    let body = |d| [alloc(1), alloc(2), hold.clone(), free(2), release(1, d)].concat();
    with_desc(2, record, body);
}

/// `alloc` of `bytes` into `slot`.
fn alloc_of(slot: u32, bytes: i64) -> Vec<Inst> {
    let size = [Const(A, bytes), Push(A), Const(A, 0), Push(A)];
    let call = [Call("alloc".into()), StoreSlot(slot, A)];
    size.into_iter().chain(call).collect()
}

/// R41: a freed block split by `alloc` makes the front a live block and the tail a freed one: the
/// tail is handed out whole later, and the run is clean.
#[test]
fn a_split_block_is_a_live_front_and_a_freed_tail() {
    let body = [
        alloc_of(1, 1 << 20),
        free(1),
        alloc_of(2, 8_200),
        alloc_of(3, 600_000),
        free(2),
        free(3),
    ]
    .concat();
    assert_eq!(heap_of(3, body, 0), (0, None));
    // A split whose front is freed again leaves nothing live.
    let body = [alloc_of(1, 1 << 20), free(1), alloc_of(2, 8_200), free(2)].concat();
    assert_eq!(heap_of(2, body, 0), (0, None));
}

/// R41: the tail of a split block is a freed block: touching its payload beyond the link fails.
#[test]
#[should_panic(expected = "touches a heap block that was freed and not handed out again")]
fn a_split_blocks_tail_may_not_be_touched() {
    let touch = [
        LoadSlot(A, 2),
        AddImm(A, 8_208 + 8),
        Load {
            to: B,
            base: A,
            offset: 0,
        },
    ];
    let body = [
        alloc_of(1, 1 << 20),
        free(1),
        alloc_of(2, 8_200),
        touch.to_vec(),
    ]
    .concat();
    heap_of(2, body, 0);
}
