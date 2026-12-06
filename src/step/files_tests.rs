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
