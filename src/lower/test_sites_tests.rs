//! The sites of a test build in a file after the main one, under `irsim`: `shown`, a pretended
//! save and load, `ask` and `input`, and a failing `expect`. Each line a run prints names its
//! file (P16).

use crate::irsim::{Faults, Files, run_with};
use crate::program::folder::MemFolder;

/// The output and status of the test build of `main` and `r.gloss`.
fn run(main: &str, used: &str) -> (String, i32) {
    let (ds, checked) =
        crate::check_files("main.gloss", main, &MemFolder::new(&[("r.gloss", used)]));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let m = checked.test_module().expect("lowers");
    let mut files = Files::default();
    let o = run_with(&m, "_start", b"", &[], Faults::default(), &mut files);
    assert_eq!(o.stderr, Vec::<u8>::new(), "stderr");
    (String::from_utf8(o.stdout).unwrap(), o.status)
}

const MAIN: &str = "use \"r.gloss\"\nfeature start\n  run name of r.gloss\n";
const SUMMARY: &str = "\nr.gloss:\n";

#[test]
fn shown_in_a_used_files_test() {
    let used = "feature name\n  show 1\n\ntest \"s\"\n  show \"a\"\n  show \"b\"\n  \
                expect count of shown is 2\n  expect last of shown is \"b\"\n";
    assert_eq!(
        run(MAIN, used),
        (format!("{SUMMARY}pass  s\n\n1 passed, 0 failed\n"), 0)
    );
}

#[test]
fn a_failing_expect_on_shown_names_the_file_and_line() {
    let used = "feature name\n  show 1\n\ntest \"s\"\n  show \"a\"\n  \
                expect count of shown is 2\n";
    let want = format!(
        "{SUMMARY}fail  s\n      r.gloss line 6: expect count of shown is 2\n      \
         shown:\n        a\n\n0 passed, 1 failed\n"
    );
    assert_eq!(run(MAIN, used), (want, 1));
}

const TABLE: &str = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\n\
                     feature name\n  show 1\n\n";

#[test]
fn a_used_files_test_saves_and_loads_its_table() {
    let used = format!(
        "{TABLE}test \"t\"\n  append Row with name \"a\" to rows\n  save rows\n  \
         load rows\n  expect count of rows is 1\n"
    );
    assert_eq!(
        run(MAIN, &used),
        (format!("{SUMMARY}pass  t\n\n1 passed, 0 failed\n"), 0)
    );
}

#[test]
fn a_failing_expect_after_a_pretended_load_names_the_file_and_line() {
    let used = format!(
        "{TABLE}test \"t\"\n  append Row with name \"a\" to rows\n  save rows\n  \
         load rows\n  expect count of rows is 2\n"
    );
    let want = format!(
        "{SUMMARY}fail  t\n      r.gloss line 13: expect count of rows is 2\n\n\
         0 passed, 1 failed\n"
    );
    assert_eq!(run(MAIN, &used), (want, 1));
}

const ASKING: &str = "feature name\n  ask \"who?\" into x\n  show x\n";

#[test]
fn input_answers_a_question_of_a_used_files_feature() {
    let main = format!(
        "{MAIN}\ntest \"m\"\n  input \"Ann\"\n  run name of r.gloss\n  \
                        expect last of shown is \"Ann\"\n"
    );
    assert_eq!(
        run(&main, ASKING),
        ("pass  m\n\n1 passed, 0 failed\n".to_string(), 0)
    );
}

#[test]
fn a_question_with_no_answer_names_the_file_and_line_that_asked() {
    let main = format!("{MAIN}\ntest \"m\"\n  run name of r.gloss\n");
    let want = "fail  m\n      the test gave 0 answers but r.gloss line 2 asked a first \
                question\n\n0 passed, 1 failed\n";
    assert_eq!(run(&main, ASKING), (want.to_string(), 1));
}
