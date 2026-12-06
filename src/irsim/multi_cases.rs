//! The `tests/multi_cases` folders (programs in several files), run through `lower_units` and
//! `irsim`: the real executable must agree (tests/multi_cases.rs).
// The shared sweep files hold helpers for other kinds of case that this file does not use.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use super::cases::{left_behind, link_name, seed_files};
use crate::ir::Module;
use crate::irsim::{Faults, Files, run_with};
use crate::lower::{lower_tests_units, lower_trace_units, lower_units};
use crate::program::folder::StdFolder;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/run_sweep.inc"));
include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/multi_sweep.inc"
));

/// Runs one case (its `main.gloss`) under irsim and compares what it left behind, its output
/// and the leak check, or its compile messages when it does not build, with what it expects.
fn run_multi_case(case: &Path) -> Result<(), String> {
    let beside = |ext: &str| std::fs::read(case.with_extension(ext)).ok();
    let status = case_status(case);
    let text = std::fs::read_to_string(case).unwrap();
    if skipped_without_links(case) {
        return Ok(());
    }
    let copy = linked_copy(case);
    let folder = StdFolder::new(
        copy.as_ref()
            .map_or(case.parent().unwrap(), LinkedCopy::path),
    );
    let (diagnostics, checked) = crate::check_files("main.gloss", &text, &folder);
    drop(copy);
    let Some(checked) = checked else {
        let messages: String = diagnostics
            .iter()
            .map(|d| format!("{}\n", d.render()))
            .collect();
        let want = beside("err").unwrap_or_default();
        return match (status, messages.as_bytes() == want) {
            (3, true) => Ok(()),
            _ => Err(format!("{case:?}: does not build: {messages:?}")),
        };
    };
    if status == 3 {
        return Err(format!("{case:?}: builds, but main.status is 3"));
    }
    let warnings: String = diagnostics
        .iter()
        .map(|d| format!("{}\n", d.render()))
        .collect();
    if warnings.as_bytes() != beside("warn").unwrap_or_default() {
        return Err(format!("{case:?}: main.warn is not {warnings:?}"));
    }
    let module = lower_units(&checked.loaded, &checked.types).expect("lowers");
    let args = case_lines(case, "args");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let input = beside("in").unwrap_or_default();
    let out = beside("out").expect("every case has a main.out");
    let want = (status, out, beside("err").unwrap_or_default());
    run_module(case, &module, &input, &args, want)?;
    let Some(tests) = beside("tests.out") else {
        return Ok(());
    };
    let module = lower_tests_units(&checked.loaded, &checked.types).expect("lowers");
    let want = (tests_status(&tests), tests, Vec::new());
    run_module(case, &module, b"", &[], want)
}

/// Runs `module` with the case's seeded files and links, and compares what it left behind, its
/// status, output and error, and the leak check, with `want`.
fn run_module(
    case: &Path,
    module: &Module,
    input: &[u8],
    args: &[&str],
    want: (i32, Vec<u8>, Vec<u8>),
) -> Result<(), String> {
    let mut files = Files::default();
    let seeded = case.with_extension("files");
    if seeded.is_dir() {
        seed_files(&mut files, &seeded);
    }
    let targets = case_lines(case, "links");
    files.links = targets.iter().map(|l| link_name(l).to_string()).collect();
    let o = run_with(module, "_start", input, args, Faults::default(), &mut files);
    if let Err(problem) = compare_trees(&left_behind(&o.files, &targets), &expected_tree(case)) {
        return Err(format!("{case:?}: the files differ: {problem}"));
    }
    let got = (o.status, o.stdout, o.stderr);
    if got != want {
        return Err(format!("{case:?}: got {got:?}, want {want:?}"));
    }
    o.heap.map_or(Ok(()), |h| Err(format!("{case:?}: {h}")))
}

#[test]
fn every_multi_case_gives_the_expected_output_in_irsim() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases");
    let cases = multi_sweep(&dir).unwrap();
    assert!(cases.len() >= MIN_MULTI_CASES, "too few multi cases");
    for case in cases {
        if let Err(problem) = run_multi_case(&case) {
            panic!("{problem}");
        }
    }
}

/// The trace of a case under irsim (the run's standard error is empty), against `main.trace`.
fn trace_multi_case(case: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(case).unwrap();
    let folder = StdFolder::new(case.parent().unwrap());
    let (_, checked) = crate::check_files("main.gloss", &text, &folder);
    let checked = checked.unwrap_or_else(|| panic!("{case:?} does not build"));
    let module = lower_trace_units(&checked.loaded, &checked.types).expect("lowers");
    let trace = std::fs::read(case.with_extension("trace")).unwrap();
    run_module(
        case,
        &module,
        &case_input(case),
        &[],
        (case_status(case), trace, Vec::new()),
    )
}

fn case_input(case: &Path) -> Vec<u8> {
    std::fs::read(case.with_extension("in")).unwrap_or_default()
}

#[test]
fn every_multi_case_traces_as_written_in_irsim() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases");
    let traced = multi_trace_cases(&multi_sweep(&dir).unwrap()).unwrap();
    assert!(traced.len() >= MIN_MULTI_TRACE_CASES, "too few trace cases");
    for case in traced {
        if let Err(problem) = trace_multi_case(&case) {
            panic!("{problem}");
        }
    }
}

#[test]
fn a_wrong_expected_trace_is_reported() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases");
    let case = multi_trace_cases(&multi_sweep(&dir).unwrap())
        .unwrap()
        .remove(0);
    let copy = std::env::temp_dir().join(format!("gloss-multi-trace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::create_dir_all(&copy).unwrap();
    for (path, bytes) in read_tree(case.parent().unwrap()) {
        let to = copy.join(&path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    std::fs::write(copy.join("main.trace"), "wrong\n").unwrap();
    let err = trace_multi_case(&copy.join("main.gloss")).unwrap_err();
    let _ = std::fs::remove_dir_all(&copy);
    assert!(err.contains("want"), "{err}");
}

#[test]
fn a_wrong_expected_output_is_reported() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases");
    let cases = multi_sweep(&dir).unwrap();
    let case = cases.iter().find(|c| case_status(c) == 0).unwrap();
    let copy = std::env::temp_dir().join(format!("gloss-multi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::create_dir_all(&copy).unwrap();
    for (path, bytes) in read_tree(case.parent().unwrap()) {
        let to = copy.join(&path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    std::fs::write(copy.join("main.out"), "wrong\n").unwrap();
    let err = run_multi_case(&copy.join("main.gloss")).unwrap_err();
    let _ = std::fs::remove_dir_all(&copy);
    assert!(err.contains("want"), "{err}");
}
