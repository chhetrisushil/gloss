//! The leak check: what it reports at an exit with status 0.

use super::{Faults, Files, Outcome, run_checked};
use crate::ir::{
    Data, Function, Global, Inst,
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
    run_checked(m, "_start", b"", &[], Faults::default(), files)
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
    run_checked(&module, "_start", b"", &[], Faults::default(), files)
}

/// The test runner's parent leaks the two count texts it prints ("0" passed and "0" failed)
/// until lowering releases them, so it always reports 2. A child is checked first and its report
/// is kept: a test that leaks one text (`show 5 as text`) is reported as 1, whether it runs first
/// or second.
#[test]
fn each_test_child_is_checked() {
    let tests = |one: &str, two: &str| {
        let head = "feature start\n  show 1\n\n";
        format!("{head}test \"a\"\n  {one}\n\ntest \"b\"\n  {two}\n")
    };
    let leak = "show 5 as text";
    let clean = tests("show 1", "show 2");
    let first = tests(leak, "show 2");
    let second = tests("show 1", leak);
    let report = |text: &str| lowered(text, true, &mut Files::default()).heap.unwrap();
    assert_eq!(
        report(&clean),
        "heap check: 2 blocks leaked, 0 freed while still held"
    );
    let one = "heap check: 1 blocks leaked, 0 freed while still held";
    assert_eq!((report(&first), report(&second)), (one.into(), one.into()));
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

const ROWS: &str = "record Row\n  n as number\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  load rows\n  show count of rows\n";

/// What a program that only loads a table and shows a count still leaks today: the empty list
/// `tables_init` made (a header and its items), which `load` replaces without releasing. Lowering
/// frees it from Task 6 on, and this becomes `None`. The rows, their texts and every block the
/// reader used are not leaks: the rows are reached from the table's list by its descriptor, and
/// without that walk each row and text would be counted too.
#[test]
fn table_rows_are_roots() {
    let mut files = Files::default();
    let csv = b"n,name\n1,a\n2,b\n3,c\n".to_vec();
    files.files.insert("rows.csv".to_string(), csv);
    let o = lowered(ROWS, false, &mut files);
    assert_eq!((o.status, o.stdout), (0, b"3\n".to_vec()));
    let want = "heap check: 2 blocks leaked, 0 freed while still held";
    assert_eq!(o.heap, Some(want.to_string()));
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
    // The two lists `tables_init` made are replaced by `load` without release (see above).
    let want = "heap check: 4 blocks leaked, 0 freed while still held";
    assert_eq!(o.heap, Some(want.to_string()));
}
