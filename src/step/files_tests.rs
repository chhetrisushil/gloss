//! The step engine over a program in several files.

use super::*;
use crate::program::folder::MemFolder;

const MAIN: &str = "use \"greet.gloss\"\n\nfeature start\n  run hello of greet.gloss\n";
const GREET: &str = "feature hello\n  show \"hi\"\n";
const ENTER: &str = r#"{"line":4,"event":"enter","feature":"hello of greet.gloss","inputs":{}}"#;
const LEAVE: &str = r#"{"line":4,"event":"leave","feature":"hello of greet.gloss"}"#;

fn timeline(trace: &[&str]) -> Result<Timeline, StepError> {
    let folder = MemFolder::new(&[("greet.gloss", GREET)]);
    let (_, checked) = crate::check_files("main.gloss", MAIN, &folder);
    checked
        .expect("the program checks")
        .timeline(&trace.join("\n"))
}

fn show(line: u32, source: &str) -> String {
    format!(r#"{{"line":{line},"source":"{source}","event":"show","text":"hi"}}"#)
}

#[test]
fn steps_follow_a_call_into_a_used_file() {
    let t = timeline(&[ENTER, &show(2, "greet.gloss"), LEAVE]).unwrap();
    assert_eq!(t.features.len(), 2);
    assert_eq!(
        (t.features[1].name.as_str(), t.features[1].unit),
        ("hello of greet.gloss", 1)
    );
    assert_eq!(
        t.used,
        vec![(
            "greet.gloss".to_string(),
            vec!["feature hello".to_string(), "  show \"hi\"".to_string(),]
        )]
    );
    let mut m = t.initial();
    for c in t.steps[0].changes.iter() {
        m.apply(c).unwrap();
    }
    assert_eq!(m.cursor.feature, "hello of greet.gloss");
    assert_eq!(m.cursor.line, 1);
    assert_eq!(m.frames[1].call_line, Some(4));
    assert_eq!(t.steps[1].line, 2);
}

#[test]
fn a_used_files_line_must_fit_that_file() {
    let e = timeline(&[ENTER, &show(3, "greet.gloss")]).unwrap_err();
    assert_eq!((e.line, e.kind), (2, ErrorKind::NoFit));
    assert_eq!(e.why, "line 3 is not in greet.gloss");
}

#[test]
fn step_data_lists_used_files_only_when_there_are_some() {
    let t = timeline(&[ENTER, &show(2, "greet.gloss"), LEAVE]).unwrap();
    let data = t.data_json();
    assert!(data.contains(
        r#""files":[{"path":"greet.gloss","source":["feature hello","  show \"hi\""]}]"#
    ));
    assert!(data.contains(r#"{"name":"hello of greet.gloss","line":1,"unit":1}"#));
    assert!(data.contains(r#"{"name":"start","line":3}"#));
    let (_, one) = crate::check_program("feature start\n  show 1\n");
    let one = one.unwrap().timeline("").unwrap().data_json();
    assert!(!one.contains("files") && !one.contains("unit"));
}

#[test]
fn a_step_in_a_used_file_carries_its_unit_in_the_data_and_the_others_do_not() {
    let t = timeline(&[ENTER, &show(2, "greet.gloss"), LEAVE]).unwrap();
    let data = t.data_json();
    // The leave step shows the call line, which is the main file's: no "u".
    assert_eq!(data.matches(r#""u":"#).count(), 1, "{data}");
    assert!(data.contains(r#""d":1,"u":1,"ch":["#), "{data}");
}

const WHY: &str = "hello of greet.gloss is in greet.gloss but the event is in the program";

#[test]
fn an_event_in_another_file_than_the_running_feature_is_refused() {
    let plain = r#"{"line":3,"event":"show","text":"hi"}"#;
    let e = timeline(&[ENTER, plain]).unwrap_err();
    assert_eq!((e.line, e.kind, e.why.as_str()), (2, ErrorKind::NoFit, WHY));
}

#[test]
fn an_enter_must_be_in_the_callers_file() {
    let enter = r#"{"line":2,"source":"greet.gloss","event":"enter","feature":"hello of greet.gloss","inputs":{}}"#;
    let e = timeline(&[enter]).unwrap_err();
    let why = "start is in the program but the event is in greet.gloss";
    assert_eq!((e.line, e.kind, e.why.as_str()), (1, ErrorKind::NoFit, why));
}

#[test]
fn a_leave_must_be_in_the_callers_file() {
    let leave =
        r#"{"line":2,"source":"greet.gloss","event":"leave","feature":"hello of greet.gloss"}"#;
    let e = timeline(&[ENTER, &show(2, "greet.gloss"), leave]).unwrap_err();
    let why = "start is in the program but the event is in greet.gloss";
    assert_eq!((e.line, e.kind, e.why.as_str()), (3, ErrorKind::NoFit, why));
}

#[test]
fn steps_dump_names_a_used_files_lines() {
    let t = timeline(&[ENTER, &show(2, "greet.gloss"), LEAVE]).unwrap();
    let dump = t.steps_dump();
    let heads: Vec<&str> = dump.lines().filter(|l| l.starts_with("step ")).collect();
    assert!(heads[0].starts_with("step 1 depth 0 line 4:"), "{heads:?}");
    assert!(
        heads[1].starts_with("step 2 depth 1 greet.gloss line 2:"),
        "{heads:?}"
    );
    assert!(heads[2].starts_with("step 3 depth 0 line 4:"), "{heads:?}");
}

#[test]
fn a_source_the_program_does_not_have_is_refused() {
    let e = timeline(&[ENTER, &show(2, "other.gloss")]).unwrap_err();
    assert_eq!((e.line, e.kind), (2, ErrorKind::NoFit));
    assert_eq!(e.why, "the program has no file other.gloss");
}

#[test]
fn two_files_with_a_loop_at_the_same_line_keep_their_own_bodies() {
    // Both loops start on line 5; the main file's body ends on line 6, the used file's on 7.
    let main = "use \"loops.gloss\"\n\nfeature start\n  set xs to list of 1, 2\n  for each a in xs\n    run go of loops.gloss\n";
    let used = "feature go\n  set ys to list of 7, 8\n  show 0\n  show 0\n  for each b in ys\n    show 1\n    show 2\n";
    let folder = MemFolder::new(&[("loops.gloss", used)]);
    let (_, checked) = crate::check_files("main.gloss", main, &folder);
    let set = |line: u32, source: &str, name: &str, a: &str, b: &str| {
        format!(
            r#"{{"line":{line}{source},"event":"set","name":"{name}","to":{{"list":[{{"number":"{a}"}},{{"number":"{b}"}}]}}}}"#
        )
    };
    let at = |line: u32| format!(r#"{line},"source":"loops.gloss""#);
    let lp = |line: &str, name: &str, value: i32| {
        format!(
            r#"{{"line":{line},"event":"loop","name":"{name}","turn":1,"value":{{"number":"{value}"}}}}"#
        )
    };
    let show = |line: u32, text: &str| {
        format!(r#"{{"line":{},"event":"show","text":"{text}"}}"#, at(line))
    };
    let trace = [
        set(4, "", "xs", "1", "2"),
        lp("5", "a", 1),
        r#"{"line":6,"event":"enter","feature":"go of loops.gloss","inputs":{}}"#.to_string(),
        set(2, r#","source":"loops.gloss""#, "ys", "7", "8"),
        show(3, "0"),
        show(4, "0"),
        lp(&at(5), "b", 7),
        show(6, "1"),
        show(7, "2"),
    ];
    let t = checked.unwrap().timeline(&trace.join("\n")).unwrap();
    // After the last show, line 7, both loops are still open: line 7 is in the used file's body.
    assert_eq!(after(&t, trace.len()).marks.len(), 2);
}

/// The timeline of a recorded case of `tests/multi_cases`, replayed from its own `main.trace`.
fn case(name: &str) -> Timeline {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases");
    let dir = dir.join(name);
    let main = std::fs::read_to_string(dir.join("main.gloss")).unwrap();
    let folder = crate::program::folder::StdFolder::new(&dir);
    let (diagnostics, checked) = crate::check_files("main.gloss", &main, &folder);
    let checked = checked.unwrap_or_else(|| panic!("{name}: {diagnostics:?}"));
    let trace = std::fs::read_to_string(dir.join("main.trace")).unwrap();
    checked
        .timeline(&trace)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// The model after the first `p` steps.
fn after(t: &Timeline, p: usize) -> Model {
    let mut m = t.initial();
    for c in t.steps[..p].iter().flat_map(|s| &s.changes) {
        m.apply(c).unwrap();
    }
    m
}

fn rows(m: &Model, table: usize) -> usize {
    match &m.tables[table].1 {
        Value::List(items) => items.len(),
        other => panic!("not a list: {other:?}"),
    }
}

#[test]
fn tables_across_files_replays_its_append_and_its_loop_marker() {
    let t = case("tables_across_files");
    assert_eq!(t.tables, ["people of data/people.gloss"]);
    // Trace line 4 is the first turn of `for each p in people` in the used file.
    let marked = after(&t, 4);
    assert_eq!(marked.marks.len(), 1, "{:?}", marked.marks);
    assert_eq!(
        (marked.marks[0].at.root.clone(), marked.marks[0].item),
        (Root::Table(0), 1)
    );
    // Trace line 14 appends Cy to the used file's table.
    assert_eq!((rows(&after(&t, 13), 0), rows(&after(&t, 14), 0)), (2, 3));
}

#[test]
fn two_files_with_a_table_each_named_people_keep_them_apart() {
    let t = case("tables_same_name");
    assert_eq!(t.tables, ["people", "people of data/people.gloss"]);
    let both = |p: usize| (rows(&after(&t, p), 0), rows(&after(&t, p), 1));
    // Trace line 2: the main file appends Rex to its own table; line 5: the used file's
    // feature appends Cy to its own; line 9: the main file appends Di to the used one.
    assert_eq!((both(1), both(2)), ((1, 0), (2, 0)));
    assert_eq!((both(4), both(5)), ((2, 1), (2, 2)));
    assert_eq!((both(8), both(9)), ((2, 1), (2, 2)));
}

#[test]
fn a_used_file_appends_to_a_main_table_through_of_main() {
    // Line 12 of the used file is `append (Pet of main.gloss ...) to people of main.gloss`: the
    // event names `people` and its target keeps the spelling `people of main.gloss`.
    let t = shop(&[&shop_set(
        12,
        r#""name":"people","target":"people of main.gloss","item":1"#,
        PET,
    )]);
    assert_eq!(t.tables, ["people", "orders of shop.gloss"]);
    assert_eq!((rows(&after(&t, 1), 0), rows(&after(&t, 2), 0)), (0, 1));
}

const SHOP_MAIN: &str = "use \"shop.gloss\"\n\nrecord Pet\n  name as text\n\ntable people of Pet in \"pets.csv\"\n\nfeature start\n  run fill of shop.gloss\n";
const SHOP: &str = "use \"main.gloss\"\n\nrecord Order\n  qty as number\n\ntable orders of Order in \"orders.csv\"\n\nfeature fill\n  load orders\n  append Order with qty 3 to orders\n  add 1 to qty of item 1 of orders\n  append (Pet of main.gloss with name \"Rex\") to people of main.gloss\n";
const PET: &str = r#"{"record":"Pet","fields":{"name":{"text":"Rex"}}}"#;
const ORDER: &str = r#"{"record":"Order","fields":{"qty":{"number":"3"}}}"#;

/// The timeline of `fill` in `shop.gloss`, called from the main file's line 9, with these events
/// of the used file after the enter.
fn shop(events: &[&str]) -> Timeline {
    let folder = MemFolder::new(&[("shop.gloss", SHOP)]);
    let (_, checked) = crate::check_files("main.gloss", SHOP_MAIN, &folder);
    let enter = r#"{"line":9,"event":"enter","feature":"fill of shop.gloss","inputs":{}}"#;
    let all: Vec<&str> = std::iter::once(enter)
        .chain(events.iter().copied())
        .collect();
    checked
        .expect("the program checks")
        .timeline(&all.join("\n"))
        .unwrap()
}

/// A set event in `shop.gloss` at `line`, with `head` after `"event":"set",`, `to` the new value.
fn shop_set(line: u32, head: &str, to: &str) -> String {
    format!(r#"{{"line":{line},"source":"shop.gloss","event":"set",{head},"to":{to}}}"#)
}

#[test]
fn a_target_in_a_used_file_reads_its_own_table_by_its_bare_name() {
    // The compiler gives a field of an item no target; this one does, as a longer path would.
    let name = r#""name":"orders of shop.gloss""#;
    let t = shop(&[
        &shop_set(10, &format!(r#"{name},"item":1"#), ORDER),
        &shop_set(
            11,
            &format!(r#"{name},"target":"qty of item 1 of orders","positions":[1]"#),
            r#"{"number":"4"}"#,
        ),
    ]);
    let Value::List(items) = &after(&t, 3).tables[1].1 else {
        panic!("not a list")
    };
    let Value::Record { fields, .. } = &items[0] else {
        panic!("not a record")
    };
    assert_eq!(fields[0].1, Value::Number("4".into()));
}
