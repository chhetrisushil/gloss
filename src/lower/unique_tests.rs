//! Copy-on-change in lowered programs (P10, P11): a store shares, a change copies what it
//! touches, and no program can tell. Every run is leak-checked, so a program that frees a block
//! still held, or leaks one, fails here too.

use crate::ir::{Inst, Module};
use crate::irsim::{Faults, Files, Outcome, run_with};

/// Runs `text` (a real build) with the files `csv` (name, bytes) and the leak check; the status
/// is 0 and the check clean.
fn run(text: &str, csv: &[(&str, &[u8])]) -> (Module, Outcome) {
    let src = crate::source::Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = crate::check::check(&program, &src).types.expect("checks");
    let m = crate::lower::lower(&program, &types, &src).expect("lowers");
    let files = &mut Files::default();
    for (name, bytes) in csv {
        files.files.insert(name.to_string(), bytes.to_vec());
    }
    let o = run_with(&m, "_start", b"", &[], Faults::default(), files);
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.heap, None, "{text}");
    (m, o)
}

/// What `text` shows, and how many blocks it allocated.
fn shown(text: &str) -> (String, usize) {
    let (_, o) = run(text, &[]);
    (String::from_utf8(o.stdout).unwrap(), o.allocs)
}

/// How many times `f_start` calls `routine`.
fn calls(m: &Module, routine: &str) -> usize {
    let f = m.functions.iter().find(|f| f.name == "f_start").unwrap();
    f.body
        .iter()
        .filter(|i| matches!(i, Inst::Call(c) if c == routine))
        .count()
}

const ORDER: &str = "record Line\n  qty as number\n\nrecord Order\n  lines as list of Line\n\n";

#[test]
fn a_change_calls_unique_on_each_block_it_goes_through_and_a_read_never_does() {
    // `o` (a frame slot), `lines of o` and `item 1 of lines of o` are gone through; the
    // number set is not a block, and the old record is not made unique either.
    let start = "feature start\n  set o to Order with lines (list of (Line with qty 1))\n";
    let deep = "  set qty of item 1 of lines of o to 5\n";
    let (m, _) = run(&format!("{ORDER}{start}{deep}"), &[]);
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (1, 2));
    let (m, _) = run(
        &format!("{ORDER}{start}  show qty of item 1 of lines of o\n"),
        &[],
    );
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (0, 0));
    let item = "feature start\n  set xs to list of 1, 2\n  set item 1 of xs to 0\n";
    let (m, _) = run(item, &[]);
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (1, 0));
}

#[test]
fn append_calls_unique_on_its_list_whatever_names_it() {
    let var = "feature start\n  set xs to list of 1\n  append 2 to xs\n";
    assert_eq!(calls(&run(var, &[]).0, "unique_block"), 1);
    let row = "feature start\n  set g to list of (list of 1)\n  append 2 to item 1 of g\n";
    assert_eq!(calls(&run(row, &[]).0, "unique"), 1);
    let looped =
        "feature start\n  set g to list of (list of 1)\n  for each row in g\n    append 2 to row\n";
    assert_eq!(calls(&run(looped, &[]).0, "unique"), 1);
    let table = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                 feature start\n  append (Row with n 1) to rows\n";
    assert_eq!(calls(&run(table, &[]).0, "unique"), 1);
}

#[test]
fn a_change_to_an_unshared_value_copies_nothing() {
    let build =
        format!("{ORDER}feature start\n  set o to Order with lines (list of (Line with qty 1))\n");
    let changed = format!(
        "{build}  set qty of item 1 of lines of o to 5\n  add 1 to qty of item 1 of lines of o\n  \
         append (Line with qty 9) to lines of o\n  show o\n"
    );
    let (base, changed) = (shown(&format!("{build}  show o\n")), shown(&changed));
    assert_eq!(
        changed.0,
        "Order with lines (list of (Line with qty 6), (Line with qty 9))\n"
    );
    // The appended record is the only new block.
    assert_eq!(changed.1, base.1 + 1);
}

#[test]
fn a_loop_whose_body_changes_walks_a_unique_path_and_one_that_does_not_does_not() {
    let rows = "record Line\n  qty as number\n\nrecord Order\n  lines as list of Line\n\n";
    let head =
        format!("{rows}feature start\n  set o to Order with lines (list of (Line with qty 1))\n");
    let counts = |body: &str| {
        let (m, _) = run(&format!("{head}{body}"), &[]);
        (calls(&m, "unique_block"), calls(&m, "unique"))
    };
    // Reading only: nothing is made unique.
    assert_eq!(
        counts("  for each l in lines of o\n    show qty of l\n"),
        (0, 0)
    );
    // A change through the loop variable: `o` and `lines of o` before the walk, and the item
    // when `l` is gone through.
    assert_eq!(
        counts("  for each l in lines of o\n    add 1 to qty of l\n"),
        (1, 2)
    );
    // The change may be in a nested block.
    let nested = "  for each l in lines of o\n    if qty of l is 1\n      set qty of l to 2\n";
    assert_eq!(counts(nested), (1, 2));
    // A plain variable is replaced, not changed in place.
    let total = "  set n to 0\n  for each l in lines of o\n    add 1 to n\n";
    assert_eq!(counts(total), (0, 0));
    // A table is walked in place too.
    let table = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                 feature start\n  for each r in rows\n    add 1 to n of r\n";
    let (m, _) = run(table, &[("rows.csv", b"n\n1\n")]);
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (0, 2));
}
