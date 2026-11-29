//! The `tests/test_cases` cases, run through `lower_tests` and `irsim`: the real executable
//! must agree.

use std::path::{Path, PathBuf};

use crate::check::check;
use crate::ir::Module;
use crate::irsim::{Faults, Files, run_with};
use crate::lower::lower_tests;
use crate::source::Source;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/test_sweep.inc"));

/// Runs one case under irsim and compares its status, standard output and standard error with
/// the expected ones; `out` is the expected standard output, so a test can pass a wrong one.
fn compare(case: &Path, out: &[u8]) -> Result<(), String> {
    compare_with(case, out, |_| {})
}

/// `compare`, after `change` alters the lowered module.
fn compare_with(case: &Path, out: &[u8], change: fn(&mut Module)) -> Result<(), String> {
    let beside = |ext: &str| std::fs::read(case.with_extension(ext)).ok();
    let text = std::fs::read_to_string(case).unwrap();
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let mut module = lower_tests(&program, &types, &src).expect("lowers");
    change(&mut module);
    assert!(
        !module.has_file_primitive(),
        "{case:?} reaches a file primitive"
    );
    let o = run_with(
        &module,
        "_start",
        b"",
        &[],
        Faults::default(),
        &mut Files::default(),
    );
    let status =
        beside("status").map_or(0, |s| String::from_utf8(s).unwrap().trim().parse().unwrap());
    let want = (status, out.to_vec(), beside("err").unwrap_or_default());
    let (heap, got) = (o.heap, (o.status, o.stdout, o.stderr));
    if got != want {
        return Err(format!("{case:?}: got {got:?}, want {want:?}"));
    }
    // Each test child's complaint names its test; the parent's is the last line.
    heap.map_or(Ok(()), |h| Err(format!("{case:?}: {h}")))
}

fn cases() -> Vec<PathBuf> {
    test_sweep(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/test_cases")).unwrap()
}

#[test]
fn every_test_case_gives_the_expected_output_in_irsim() {
    let cases = cases();
    assert!(cases.len() >= MIN_TEST_CASES, "too few test cases");
    for case in cases {
        let out = std::fs::read(case.with_extension("out")).expect("every case has an .out file");
        if let Err(problem) = compare(&case, &out) {
            panic!("{problem}");
        }
    }
}

#[test]
fn the_irsim_harness_is_not_vacuous() {
    let case = cases().into_iter().next().expect("a case");
    assert!(compare(&case, b"not what the case prints\n").is_err());
}

/// A leak made in a test child, after the fork: the sweep's failure carries the child's own line,
/// which names the test, not only the parent's.
#[test]
fn the_heap_check_is_on_in_every_sweep() {
    let has_test = |c: &PathBuf| {
        let text = std::fs::read_to_string(c).unwrap();
        !c.with_extension("status").is_file() && text.lines().any(|l| l.starts_with("test "))
    };
    let case = cases()
        .into_iter()
        .find(has_test)
        .expect("a passing case with a test");
    let out = std::fs::read(case.with_extension("out")).unwrap();
    let err = compare_with(&case, &out, crate::irsim::heap::leak_in_test_children).unwrap_err();
    assert!(err.contains("heap check in test \""), "{err}");
    assert!(
        err.contains("blocks leaked, 0 freed while still held"),
        "{err}"
    );
}
