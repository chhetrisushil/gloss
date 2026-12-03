//! The trace events of nested values: whole values, deep `set` and append targets, and the
//! `check` event that never reads through `nothing` (D72).

use crate::check::check;
use crate::lower::lower_trace;
use crate::source::Source;

/// What a trace build of the whole `text` writes.
fn traced(text: &str) -> String {
    let src = Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let m = lower_trace(&program, &types, &src).expect("lowers");
    let o = crate::irsim::run(&m, "_start", b"");
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).expect("utf-8")
}

#[test]
fn a_trace_of_a_nested_program_lowers() {
    // `gloss trace` once refused a program like this one.
    let text = "feature start\n  set g to empty list of list of number\n  show 1\n";
    let src = Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    assert!(lower_trace(&program, &types, &src).is_ok());
}

const GRID: &str = "feature start\n  set grid to list of (list of 1, 2, 3), (list of 4, 5, 6)\n";
const ROWS: &str = r#"{"list":[{"list":[{"number":"1"},{"number":"2"},{"number":"3"}]},{"list":[{"number":"4"},{"number":"5"},{"number":"6"}]}]}"#;

#[test]
fn nested_values_are_written_whole() {
    let want = format!("{{\"line\":2,\"event\":\"set\",\"name\":\"grid\",\"to\":{ROWS}}}\n");
    assert_eq!(traced(GRID), want);
}

#[test]
fn a_deep_set_names_its_target() {
    let out = traced(&format!("{GRID}  set item 2 of item 1 of grid to 9\n"));
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"grid\",\"target\":\"item 2 of item 1 of grid\",\"positions\":[1,2],\
                \"from\":{\"number\":\"2\"},\"to\":{\"number\":\"9\"}}\n";
    assert_eq!(out.lines().nth(1).unwrap(), want.trim_end());
}

#[test]
fn a_set_of_a_v0_shape_has_no_target() {
    let out = traced("feature start\n  set xs to list of 1, 2\n  set item 2 of xs to 5\n");
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"xs\",\"item\":2,\
                \"from\":{\"number\":\"2\"},\"to\":{\"number\":\"5\"}}";
    assert_eq!(out.lines().nth(1).unwrap(), want);
}

#[test]
fn a_deep_add_names_its_target() {
    let out = traced(&format!("{GRID}  add 10 to item 3 of item 2 of grid\n"));
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"grid\",\"target\":\"item 3 of item 2 of grid\",\"positions\":[2,3],\
                \"from\":{\"number\":\"6\"},\"to\":{\"number\":\"16\"}}";
    assert_eq!(out.lines().nth(1).unwrap(), want);
}

#[test]
fn an_append_below_a_variable_names_its_target_and_the_new_count() {
    let out = traced(&format!("{GRID}  append 7 to item 1 of grid\n"));
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"grid\",\"target\":\"item 1 of grid\",\"positions\":[1],\
                \"item\":4,\"to\":{\"number\":\"7\"}}";
    assert_eq!(out.lines().nth(1).unwrap(), want);
}

const CELL: &str = "record Cell\n  value as number\n  next as Cell or nothing\n\n";

#[test]
fn nothing_is_written_with_its_type() {
    let out = traced(&format!(
        "{CELL}feature start\n  set head to nothing as Cell\n"
    ));
    let want = "{\"line\":6,\"event\":\"set\",\"name\":\"head\",\"to\":{\"nothing\":\"Cell\"}}\n";
    assert_eq!(out, want);
}

#[test]
fn a_set_of_a_maybe_field_writes_the_value_or_nothing() {
    let text = format!(
        "{CELL}feature start\n  set c to Cell with value 1, next nothing\n  \
         set next of c to Cell with value 2, next nothing\n  set next of c to nothing\n"
    );
    let out = traced(&text);
    let set = out.lines().nth(1).unwrap();
    assert!(
        set.contains(
            "\"field\":\"next\",\"from\":{\"nothing\":\"Cell\"},\"to\":{\"record\":\"Cell\""
        ),
        "{set}"
    );
    let clear = out.lines().nth(2).unwrap();
    assert!(clear.contains("\"to\":{\"nothing\":\"Cell\"}"), "{clear}");
}

#[test]
fn a_check_does_not_read_through_nothing() {
    let text = format!(
        "{CELL}feature start\n  set c to nothing as Cell\n  \
         if c is not nothing and value of c is 3\n    show \"yes\"\n"
    );
    let out = traced(&text);
    let check = out.lines().find(|l| l.contains("\"check\"")).unwrap();
    let values = check
        .split("\"values\":")
        .nth(1)
        .unwrap()
        .split(",\"result\"")
        .next()
        .unwrap();
    assert_eq!(values, "{\"c\":{\"nothing\":\"Cell\"}}");
}

#[test]
fn a_maybe_number_is_written_through_its_box() {
    let text = "record R\n  score as number or nothing\n\nfeature start\n  set r to R with score 5\n  \
                if score of r is not nothing\n    add 1 to score of r\n";
    let out = traced(text);
    let add = out.lines().nth(2).unwrap();
    let want = "{\"line\":7,\"event\":\"set\",\"name\":\"r\",\"field\":\"score\",\
                \"from\":{\"number\":\"5\"},\"to\":{\"number\":\"6\"}}";
    assert_eq!(add, want, "{out}");
}

#[test]
fn a_maybe_truth_holding_no_is_written_as_no() {
    let text = "record P\n  ok as truth or nothing\n\nfeature start\n  set r to P with ok no\n";
    let out = traced(text);
    assert!(out.contains("\"ok\":{\"truth\":\"no\"}"), "{out}");
}

#[test]
fn a_set_through_a_walked_path_records_only_the_targets_positions() {
    // The walk `students of item 2 of classes` has an item step of its own; the target text
    // `item 1 of marks of s` has one item step, so `positions` is `[1]`, not `[2,1]`.
    let text = "record Student\n  marks as list of number\n\nrecord Class\n  \
                students as list of Student\n\nfeature start\n  \
                set classes to list of (Class with students (list of (Student with marks (list of 5, 6)))), \
                (Class with students (list of (Student with marks (list of 7, 8))))\n  \
                for each s in students of item 2 of classes\n    set item 1 of marks of s to 0\n";
    let out = traced(text);
    let ev = out.lines().find(|l| l.contains("\"target\"")).unwrap();
    let want = "{\"line\":10,\"event\":\"set\",\"name\":\"s\",\"target\":\"item 1 of marks of s\",\
                \"positions\":[1],\"from\":{\"number\":\"7\"},\"to\":{\"number\":\"0\"}}";
    assert_eq!(ev, want, "{out}");
}

const ROW: &str =
    "record Row\n  n as number\n\nrecord Wrap\n  inner as Row\n\nrecord Outer\n  wrap as Wrap\n\n";

#[test]
fn a_path_with_no_item_step_has_no_positions() {
    let text = format!(
        "{ROW}feature start\n  set o to Outer with wrap (Wrap with inner (Row with n 1))\n  \
         set n of inner of wrap of o to 3\n"
    );
    let out = traced(&text);
    let ev = out.lines().nth(1).unwrap();
    let want = "{\"line\":12,\"event\":\"set\",\"name\":\"o\",\"target\":\"n of inner of wrap of o\",\
                \"from\":{\"number\":\"1\"},\"to\":{\"number\":\"3\"}}";
    assert_eq!(ev, want, "{out}");
}

#[test]
fn a_field_of_an_item_of_an_item_records_both_positions() {
    let text = "record Row\n  n as number\n\nfeature start\n  \
                set g to list of (list of (Row with n 1), (Row with n 2))\n  \
                set n of item 2 of item 1 of g to 9\n";
    let out = traced(text);
    let ev = out.lines().nth(1).unwrap();
    let want = "{\"line\":6,\"event\":\"set\",\"name\":\"g\",\"target\":\"n of item 2 of item 1 of g\",\
                \"positions\":[1,2],\"from\":{\"number\":\"2\"},\"to\":{\"number\":\"9\"}}";
    assert_eq!(ev, want, "{out}");
}

#[test]
fn a_position_that_fails_its_range_writes_no_set_event() {
    let text = format!("{GRID}  set item 5 of item 1 of grid to 9\n");
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let m = lower_trace(&program, &types, &src).expect("lowers");
    let o = crate::irsim::run(&m, "_start", b"");
    assert_eq!(o.status, 2);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(!out.contains("\"target\""), "{out}");
    assert!(out.lines().last().unwrap().contains("\"fail\""), "{out}");
}

#[test]
fn appending_to_a_loop_variable_names_no_target() {
    let text = "feature start\n  set grid to list of (list of 1), (list of 2)\n  \
                for each row in grid\n    append 0 to row\n";
    let out = traced(text);
    let ev = out.lines().nth(2).unwrap();
    let want =
        "{\"line\":4,\"event\":\"set\",\"name\":\"row\",\"item\":2,\"to\":{\"number\":\"0\"}}";
    assert_eq!(ev, want, "{out}");
}

/// The `loop` events of a trace of `text`, each cut off before its `value`.
fn walks(text: &str) -> Vec<String> {
    let out = traced(text);
    let cut = |l: &str| l.split(",\"value\"").next().unwrap().to_string();
    let loops: Vec<String> = out
        .lines()
        .filter(|l| l.contains("\"loop\""))
        .map(cut)
        .collect();
    assert!(!loops.is_empty(), "{out}");
    loops
}

const CUBE: &str = "feature make\n  give list of 1, 2\n\nfeature rows\n  give list of (list of 1, 2)\n\nrecord R\n  xs as list of number\n\n\
                    feature start\n  set cube to list of (list of (list of 1, 2), (list of 3, 4))\n  \
                    set i to 2\n  set xs to list of 5, 6\n  set r to R with xs (list of 7, 8)\n  \
                    set rs to list of r, r\n";

fn line(n: u32, turn: u32, name: &str, positions: &str) -> String {
    format!("{{\"line\":{n},\"event\":\"loop\",\"name\":\"{name}\",\"turn\":{turn}{positions}")
}

#[test]
fn a_loop_over_an_item_records_its_name_position() {
    let got = walks(&format!(
        "{CUBE}  for each c in item i of item 1 of cube\n    show c\n"
    ));
    let want = [
        line(16, 1, "c", ",\"positions\":[1,2]"),
        line(16, 2, "c", ",\"positions\":[1,2]"),
    ];
    assert_eq!(got, want);
}

#[test]
fn a_parenthesised_position_is_recorded_as_evaluated() {
    let got = walks(&format!(
        "{CUBE}  for each c in item (count of xs) of item 1 of cube\n    show c\n"
    ));
    assert_eq!(got[0], line(16, 1, "c", ",\"positions\":[1,2]"));
}

#[test]
fn a_nested_list_writes_the_outer_position_first() {
    let text = format!("{CUBE}  for each c in item 2 of item 1 of cube\n    show c\n");
    assert_eq!(walks(&text)[0], line(16, 1, "c", ",\"positions\":[1,2]"));
    let text = format!("{CUBE}  for each c in item 1 of item 1 of cube\n    show c\n");
    assert_eq!(walks(&text)[1], line(16, 2, "c", ",\"positions\":[1,1]"));
}

#[test]
fn a_field_path_without_an_item_step_has_no_positions() {
    let got = walks(&format!("{CUBE}  for each x in xs of r\n    show x\n"));
    assert_eq!(got[0], line(16, 1, "x", ""));
    let got = walks(&format!(
        "{CUBE}  for each x in xs of item 2 of rs\n    show x\n"
    ));
    assert_eq!(got[0], line(16, 1, "x", ",\"positions\":[2]"));
}

#[test]
fn a_call_result_and_a_range_have_no_positions() {
    let got = walks(&format!("{CUBE}  for each x in make\n    show x\n"));
    assert_eq!(got[0], line(16, 1, "x", ""));
    let got = walks(&format!(
        "{CUBE}  for each x in item 1 of rows\n    show x\n"
    ));
    assert_eq!(got[0], line(16, 1, "x", ""));
    let got = walks(&format!("{CUBE}  for each x from 1 to 2\n    show x\n"));
    assert_eq!(got[0], line(16, 1, "x", ""));
}

#[test]
fn positions_stay_the_walked_values_when_a_variable_changes() {
    let text = format!("{CUBE}  for each c in item i of item 1 of cube\n    set i to 1\n");
    let got = walks(&text);
    assert_eq!(
        got,
        [
            line(16, 1, "c", ",\"positions\":[1,2]"),
            line(16, 2, "c", ",\"positions\":[1,2]")
        ]
    );
}

#[test]
fn a_position_that_calls_a_feature_runs_once_and_is_recorded() {
    let text = format!(
        "feature one\n  give 1\n\n{CUBE}  for each c in item (one) of item 1 of cube\n    show c\n"
    );
    let out = traced(&text);
    let lines: Vec<&str> = out.lines().collect();
    let enters: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].contains("\"event\":\"enter\""))
        .collect();
    let leaves = lines
        .iter()
        .filter(|l| l.contains("\"event\":\"leave\""))
        .count();
    assert_eq!((enters.len(), leaves), (1, 1), "{out}");
    assert!(lines[enters[0]].contains("\"feature\":\"one\""), "{out}");
    let loops: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].contains("\"event\":\"loop\""))
        .collect();
    assert_eq!(loops.len(), 2, "{out}");
    assert!(enters[0] < loops[0], "{out}");
    for i in loops {
        assert!(lines[i].contains("\"positions\":[1,1],"), "{out}");
    }
}

#[test]
fn parentheses_around_a_list_path_are_walked_through() {
    let got = walks(&format!(
        "{CUBE}  for each c in item 2 of (item 1 of cube)\n    show c\n"
    ));
    assert_eq!(got[0], line(16, 1, "c", ",\"positions\":[1,2]"));
    let got = walks(&format!(
        "{CUBE}  for each c in (item 2 of item 1 of cube)\n    show c\n"
    ));
    assert_eq!(got[0], line(16, 1, "c", ",\"positions\":[1,2]"));
}

#[test]
fn a_loop_position_that_fails_its_range_writes_no_loop_event() {
    let text = format!("{CUBE}  for each c in item 3 of item 1 of cube\n    show c\n");
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let m = lower_trace(&program, &types, &src).expect("lowers");
    let o = crate::irsim::run(&m, "_start", b"");
    assert_eq!(o.status, 2);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(!out.contains("\"event\":\"loop\""), "{out}");
    assert!(out.lines().last().unwrap().contains("\"fail\""), "{out}");
}
