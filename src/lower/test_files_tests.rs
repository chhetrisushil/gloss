//! `gloss test` over a program in several files, run under `irsim` (P19).

use crate::irsim::{Faults, Files, run_with};
use crate::program::folder::MemFolder;

/// The output and status of the test build of `main` and the used files.
fn run(main: &str, used: &[(&str, &str)], stdin: &[u8]) -> (String, i32) {
    let (ds, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let m = checked.test_module().expect("lowers");
    let mut files = Files::default();
    let o = run_with(&m, "_start", stdin, &[], Faults::default(), &mut files);
    (String::from_utf8(o.stdout).unwrap(), o.status)
}

const MAIN: &str =
    "use \"r.gloss\"\nfeature start\n  run f of r.gloss\n\ntest \"m\"\n  set y to 1\n";

#[test]
fn tests_of_every_file_run_with_headings() {
    let used = "feature f\n  show 1\n\ntest \"a\"\n  set y to 1\n\ntest \"b\"\n  set y to 2\n";
    assert_eq!(
        run(MAIN, &[("r.gloss", used)], b""),
        (
            "pass  m\n\nr.gloss:\npass  a\npass  b\n\n3 passed, 0 failed\n".to_string(),
            0
        )
    );
}

#[test]
fn a_used_files_failing_test_fails_the_run() {
    let used = "feature f\n  show 1\n\ntest \"a\"\n  expect 1 is 2\n";
    let (out, status) = run(MAIN, &[("r.gloss", used)], b"");
    assert_eq!(status, 1, "{out}");
    assert!(out.starts_with("pass  m\n\nr.gloss:\nfail  a\n"), "{out}");
    assert!(out.ends_with("\n1 passed, 1 failed\n"), "{out}");
}

#[test]
fn only_a_used_files_tests_still_get_the_heading() {
    let main = "use \"r.gloss\"\nfeature start\n  run f of r.gloss\n";
    let used = "feature f\n  show 1\n\ntest \"a\"\n  set y to 1\n";
    assert_eq!(
        run(main, &[("r.gloss", used)], b""),
        ("\nr.gloss:\npass  a\n\n1 passed, 0 failed\n".to_string(), 0)
    );
}
