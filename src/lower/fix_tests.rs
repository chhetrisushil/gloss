//! Fix round 1 of the loops task: a borrowed operand held while a sibling runs code (R33), a
//! walk's index worked out once, and the walk routes the first round left untested. Every run is
//! leak-checked, and each test asserts what the program shows.

use crate::ir::{Inst, Module};
use crate::irsim::{Faults, Files, Outcome, run_with};
use crate::lower::{lower, lower_tests, lower_trace};
use crate::source::Source;

#[derive(Clone, Copy, PartialEq)]
enum Build {
    Real,
    Test,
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
        Build::Test => lower_tests(&program, &types, &src),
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

/// How many times `f_start` calls `routine`.
fn calls(m: &Module, routine: &str) -> usize {
    let f = m.functions.iter().find(|f| f.name == "f_start").unwrap();
    f.body
        .iter()
        .filter(|i| matches!(i, Inst::Call(c) if c == routine))
        .count()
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

const GRID: &str = "feature one\n  show \"one\"\n  give 1\n\nfeature start\n  set g to list of (list of 1, 2), (list of 10, 20)\n  set i to 1\n";

#[test]
fn a_walks_index_is_worked_out_once() {
    // `i` changes inside the body, but the walk keeps item 1.
    let fixed = format!("{GRID}  for each x in item i of g\n    show x\n    set i to 2\n");
    assert_eq!(shown(&fixed), "1\n2\n");
    // A call index runs once, not at each turn or each use of the loop variable.
    let call = format!("{GRID}  for each x in item (one) of g\n    show x\n    show x\n");
    assert_eq!(shown(&call), "one\n1\n1\n2\n2\n");
}

const MAKE: &str = "feature make\n  give list of 1, 2, 3\n\n";

#[test]
fn a_walk_over_shown_in_test_mode_and_skip_over_a_call_result() {
    let text = "feature start\n  show 1\n\ntest \"t\"\n  show \"a\"\n  show \"b\"\n  set n to 0\n  \
                set latest to \"\"\n  for each line in shown\n    add 1 to n\n    set latest to line\n  \
                expect n is 2\n  expect latest is \"b\"\n";
    let (_, o) = go(text, Build::Test);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("1 passed, 0 failed"), "{out}");
    let skip = format!(
        "{MAKE}feature start\n  for each n in make\n    if n is 2\n      skip\n    show n\n"
    );
    assert_eq!(shown(&skip), "1\n3\n");
}

const LINES: &str = "record Line\n  qty as number\n\nrecord Order\n  lines as list of Line\n\n\
                     feature same\n  needs o as Order\n  give o\n\n";

#[test]
fn a_trace_of_a_walk_over_a_call_result_changes_through_the_loop_variable() {
    let text = format!(
        "{LINES}feature start\n  set o to Order with lines (list of (Line with qty 1), (Line with qty 2))\n  \
         for each l in lines of (same with o)\n    add 1 to qty of l\n  show o\n"
    );
    let (_, o) = go(&text, Build::Trace);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.contains("\"field\":\"qty\",\"from\":{\"number\":\"1\"},\"to\":{\"number\":\"2\"}"),
        "{out}"
    );
    // The order shown last is the original: the change went to a copy.
    assert!(out.contains("qty 1), (Line with qty 2)"), "{out}");
    assert!(!out.contains("qty 3"), "{out}");
}

#[test]
fn nested_walks_over_call_results_stop_skip_and_give() {
    let order = "feature start\n  set o to Order with lines (list of (Line with qty 1), (Line with qty 2), (Line with qty 3), (Line with qty 4))\n";
    let scan = |inner: &str| {
        format!(
            "{LINES}feature scan\n  needs o as Order\n  for each a in lines of (same with o)\n    \
             for each b in lines of (same with o)\n{inner}      show qty of b\n  give 0\n\n\
             {order}  show (scan with o)\n  show o\n"
        )
    };
    let whole = "Order with lines (list of (Line with qty 1), (Line with qty 2), (Line with qty 3), (Line with qty 4))";
    let skip = scan("      if qty of b is 2\n        skip\n");
    let want = ["1\n3\n4\n"; 4].concat();
    assert_eq!(shown(&skip), format!("{want}0\n{whole}\n"));
    let stop = scan("      if qty of b is 3\n        stop\n");
    assert_eq!(
        shown(&stop),
        format!("{}0\n{whole}\n", ["1\n2\n"; 4].concat())
    );
    let give = scan("      if qty of b is 3\n        give qty of a * 10 + qty of b\n");
    assert_eq!(shown(&give), format!("1\n2\n13\n{whole}\n"));
}

const ROW: &str = "record Row\n  name as text\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                   feature wipe\n  clear rows\n  append (Row with name \"w\", n 7) to rows\n  give 1\n\n\
                   feature g\n  needs row as Row\n  set k to wipe\n  show n of row\n\n";

#[test]
fn a_first_row_argument_outlives_a_call_that_replaces_the_table() {
    let text = format!(
        "{ROW}feature start\n  load rows\n  run g with first of rows\n  show n of item 1 of rows\n"
    );
    assert_eq!(shown(&text), "1\n7\n");
}

#[test]
fn an_argument_borrowed_from_a_local_is_not_retained() {
    let local = format!(
        "{ROW}feature start\n  set o to Row with name \"a\", n 1\n  run g with o\n  show n of o\n"
    );
    let (m, o) = go(&local, Build::Real);
    assert_eq!(o.stdout, b"1\n1\n");
    assert_eq!(calls(&m, "retain"), 0);
    let table = format!("{ROW}feature start\n  load rows\n  run g with first of rows\n");
    assert_eq!(calls(&go(&table, Build::Real).0, "retain"), 1);
}

/// A walk whose list shrinks under it, which the checker keeps a program from doing (T12 N1):
/// the lowered walk's count loads are patched to read 1, so the second turn is past the end.
fn walk_past_the_count() -> (i32, String, String) {
    use crate::ir::{Cond, Reg};
    let text = "feature start\n  set xs to list of 7, 8\n  for each x in xs\n    show x\n";
    let src = Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = crate::check::check(&program, &src).types.expect("checks");
    let mut m = lower(&program, &types, &src).expect("lowers");
    let f = m
        .functions
        .iter_mut()
        .find(|f| f.name == "f_start")
        .unwrap();
    // The loop's own end test has the same shape and comes first; the walk's check is the second.
    let mut found = Vec::new();
    for i in 0..f.body.len().saturating_sub(2) {
        let at_check = matches!(f.body[i + 1], Inst::Compare)
            && matches!(f.body[i + 2], Inst::JumpIf(Cond::Ge | Cond::Gt, _));
        if at_check
            && matches!(
                f.body[i],
                Inst::Load {
                    to: Reg::B,
                    offset: 0,
                    ..
                }
            )
        {
            found.push(i);
        }
    }
    assert_eq!(found.len(), 2, "the loop test and the position check");
    f.body[found[1]] = Inst::Const(Reg::B, 1);
    let o = run_with(
        &m,
        "_start",
        b"",
        &[],
        Faults::default(),
        &mut Files::default(),
    );
    (
        o.status,
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

#[test]
fn a_walk_past_the_end_of_its_list_fails_as_item_failure_2() {
    let (status, out, err) = walk_past_the_count();
    assert_eq!(out, "7\n");
    assert_eq!(
        err,
        "line 4: failure 2: there is no item 2 in xs; it has 2 items\n"
    );
    assert_eq!(status, 2);
}
