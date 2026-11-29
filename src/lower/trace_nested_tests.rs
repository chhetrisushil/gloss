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
    // Until Task 20 `gloss trace` refused a program like this one.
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
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"grid\",\"target\":\"item 2 of item 1 of grid\",\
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
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"grid\",\"target\":\"item 3 of item 2 of grid\",\
                \"from\":{\"number\":\"6\"},\"to\":{\"number\":\"16\"}}";
    assert_eq!(out.lines().nth(1).unwrap(), want);
}

#[test]
fn an_append_below_a_variable_names_its_target_and_the_new_count() {
    let out = traced(&format!("{GRID}  append 7 to item 1 of grid\n"));
    let want = "{\"line\":3,\"event\":\"set\",\"name\":\"grid\",\"target\":\"item 1 of grid\",\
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
fn appending_to_a_loop_variable_names_no_target() {
    let text = "feature start\n  set grid to list of (list of 1), (list of 2)\n  \
                for each row in grid\n    append 0 to row\n";
    let out = traced(text);
    let ev = out.lines().nth(2).unwrap();
    let want =
        "{\"line\":4,\"event\":\"set\",\"name\":\"row\",\"item\":2,\"to\":{\"number\":\"0\"}}";
    assert_eq!(ev, want, "{out}");
}
