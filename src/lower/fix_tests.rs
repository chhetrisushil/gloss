//! Fix round 1 of the loops task: a borrowed operand held while a sibling runs code (R33), a
//! walk's index worked out once, and the walk routes the first round left untested. Every run is
//! leak-checked, and each test asserts what the program shows.

use crate::ir::Module;
use crate::irsim::{Faults, Files, Outcome, run_with};
use crate::lower::{lower, lower_trace};
use crate::source::Source;

#[derive(Clone, Copy, PartialEq)]
enum Build {
    Real,
    Trace,
}

/// Runs `text` in `build` with the file `rows.csv` and the leak check; the status is 0.
fn go(text: &str, build: Build) -> (Module, Outcome) {
    let src = Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let checked = crate::check::check(&program, &src);
    let types = checked
        .types
        .unwrap_or_else(|| panic!("{:?}", checked.diagnostics));
    let m = match build {
        Build::Real => lower(&program, &types, &src),
        Build::Trace => lower_trace(&program, &types, &src),
    }
    .expect("lowers");
    let files = &mut Files::default();
    files
        .files
        .insert("rows.csv".into(), b"name,n\naa,1\nbb,2\n".to_vec());
    let o = run_with(&m, "_start", b"", &[], Faults::default(), files);
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.heap, None, "{text}");
    (m, o)
}

/// What a real build of `text` shows.
fn shown(text: &str) -> String {
    String::from_utf8(go(text, Build::Real).1.stdout).unwrap()
}

const HEAD: &str = "record Row\n  name as text\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                    feature rename2\n  needs z as number\n  set name of item 1 of rows to \"zz\"\n  give 5 as text\n\n\
                    feature swap\n  set item 1 of rows to Row with name \"x\", n 1\n  give Row with name \"x\", n 1\n\n";

#[test]
fn a_comparison_holds_a_table_operand_while_the_other_runs_code() {
    // The old "aa" is freed by `rename2`, and `5 as text` reuses its block: without the hold the
    // comparison read the new text on both sides and answered `same`.
    let walk = format!(
        "{HEAD}feature start\n  load rows\n  for each r in rows\n    if name of r is (rename2 with 0)\n      show \"same\"\n    show name of r\n"
    );
    assert_eq!(shown(&walk), "zz\nbb\n");
    let plain = format!(
        "{HEAD}feature start\n  load rows\n  if name of item 1 of rows is (rename2 with 0)\n    show \"same\"\n  show name of item 1 of rows\n"
    );
    assert_eq!(shown(&plain), "zz\n");
    let not = plain.replace(" is (rename2", " is not (rename2");
    assert_eq!(shown(&not), "same\nzz\n");
    // A record is compared the same way (`equal_values`).
    let record = format!(
        "{HEAD}feature start\n  load rows\n  if item 1 of rows is (swap)\n    show \"same\"\n  show name of item 1 of rows\n"
    );
    assert_eq!(shown(&record), "x\n");
}

#[test]
fn other_holders_of_a_borrowed_operand_keep_it_while_a_sibling_runs_code() {
    let start = format!(
        "{HEAD}feature two\n  needs a as text, b as text\n  show a\n  show b\n\nfeature start\n  load rows\n"
    );
    // Already safe: each part is shown or retained as it is read.
    let multi = format!("{start}  show name of item 1 of rows, (rename2 with 0)\n");
    assert_eq!(shown(&multi), "aa5\n");
    let run = format!("{start}  run two with name of item 1 of rows, (rename2 with 0)\n");
    assert_eq!(shown(&run), "aa\n5\n");
    let list = format!(
        "{start}  set xs to list of (name of item 1 of rows), (rename2 with 0)\n  show xs\n"
    );
    assert_eq!(shown(&list), "list of \"aa\", \"5\"\n");
    let record = format!(
        "{start}  set r to Row with name (name of item 1 of rows), n ((rename2 with 0) as number)\n  show r\n"
    );
    assert_eq!(shown(&record), "Row with name \"aa\", n 5\n");
    // A trace build evaluates every item before it writes any, so it holds the first one.
    let (_, o) = go(&multi, Build::Trace);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(out.contains("\"text\":\"aa5\""), "{out}");
}
