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
fn a_source_the_program_does_not_have_is_refused() {
    let e = timeline(&[ENTER, &show(2, "other.gloss")]).unwrap_err();
    assert_eq!((e.line, e.kind), (2, ErrorKind::NoFit));
    assert_eq!(e.why, "the program has no file other.gloss");
}
