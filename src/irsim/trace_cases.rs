//! The `tests/trace_cases` cases, run through `lower_trace` and `irsim`: the real executable
//! must agree.

use std::path::{Path, PathBuf};

use crate::check::check;
use crate::ir::Module;
use crate::irsim::{Faults, Files, run_with};
use crate::lower::{lower, lower_trace};
use crate::source::Source;
use crate::trace::narrate::Narrator;

include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/trace_sweep.inc"
));

/// Runs one case under irsim and compares its status, standard output and standard error with
/// the expected ones; `trace` is the expected standard output, so a test can pass a wrong one.
fn compare(case: &Path, trace: &[u8]) -> Result<(), String> {
    compare_with(case, trace, |_| {})
}

/// `compare`, after `change` alters the lowered module.
fn compare_with(case: &Path, trace: &[u8], change: fn(&mut Module)) -> Result<(), String> {
    let beside = |ext: &str| std::fs::read(case.with_extension(ext)).ok();
    let text = std::fs::read_to_string(case).unwrap();
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let mut module = lower_trace(&program, &types, &src).expect("lowers");
    change(&mut module);
    let mut files = Files::default();
    let seeded = case.with_extension("files");
    if seeded.is_dir() {
        super::cases::seed_files(&mut files, &seeded);
    }
    let input = beside("in").unwrap_or_default();
    let o = run_with(
        &module,
        "_start",
        &input,
        &[],
        Faults::default(),
        &mut files,
    );
    let status =
        beside("status").map_or(0, |s| String::from_utf8(s).unwrap().trim().parse().unwrap());
    let want = (status, trace.to_vec(), beside("err").unwrap_or_default());
    let (heap, got) = (o.heap, (o.status, o.stdout, o.stderr));
    if got != want {
        return Err(format!("{case:?}: got {got:?}, want {want:?}"));
    }
    heap.map_or(Ok(()), |h| Err(format!("{case:?}: {h}")))
}

fn cases() -> Vec<PathBuf> {
    trace_sweep(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trace_cases")).unwrap()
}

#[test]
fn every_trace_case_matches_in_irsim() {
    let cases = cases();
    assert!(cases.len() >= MIN_TRACE_CASES, "too few trace cases");
    for case in cases {
        let trace =
            std::fs::read(case.with_extension("trace")).expect("every case has a .trace file");
        if let Err(problem) = compare(&case, &trace) {
            panic!("{problem}");
        }
    }
}

#[test]
fn the_irsim_trace_harness_is_not_vacuous() {
    let case = cases().into_iter().next().expect("a case");
    assert!(compare(&case, b"not what the case prints\n").is_err());
}

#[test]
fn a_call_nested_too_deep_ends_on_the_enter_then_the_failure_in_irsim() {
    let src = Source::new(DEEP_PROGRAM);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let module = lower_trace(&program, &types, &src).expect("lowers");
    let o = run_with(
        &module,
        "_start",
        b"",
        &[],
        Faults::default(),
        &mut Files::default(),
    );
    assert_eq!(
        (o.status, deep_ending(&o.stdout)),
        (2, DEEP_ENDING.to_string())
    );
}

/// What a real (non-trace) build of `case` writes to standard error under irsim.
fn real_stderr(case: &Path) -> Vec<u8> {
    let text = std::fs::read_to_string(case).unwrap();
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let module = lower(&program, &types, &src).expect("lowers");
    let mut files = Files::default();
    let seeded = case.with_extension("files");
    if seeded.is_dir() {
        super::cases::seed_files(&mut files, &seeded);
    }
    let input = std::fs::read(case.with_extension("in")).unwrap_or_default();
    run_with(
        &module,
        "_start",
        &input,
        &[],
        Faults::default(),
        &mut files,
    )
    .stderr
}

/// R14: what the narrator writes to standard error for a failing case's trace is what the real
/// build of the same program writes, so the failure text is checked against an independent
/// source rather than the trace's own decoder.
#[test]
fn the_narrators_stderr_is_what_the_real_build_writes_when_a_case_fails() {
    let mut failing = 0;
    for case in cases() {
        let text = std::fs::read_to_string(&case).unwrap();
        let src = Source::new(&text);
        let program = crate::parse_source(&src).expect("parses");
        let mut narrator = Narrator::new(&program);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let trace = std::fs::read_to_string(case.with_extension("trace")).unwrap();
        for line in trace.lines() {
            narrator.line(line, &mut out, &mut err).unwrap().unwrap();
        }
        if case.with_extension("status").is_file() {
            failing += 1;
            assert!(
                !err.is_empty(),
                "{case:?}: a failing case narrates a failure"
            );
            assert_eq!(
                String::from_utf8_lossy(&err),
                String::from_utf8_lossy(&real_stderr(&case)),
                "{case:?}"
            );
        }
    }
    assert!(failing >= 5, "too few failing cases: {failing}");
}

#[test]
fn the_heap_check_is_on_in_every_sweep() {
    let case = cases()
        .into_iter()
        .find(|c| !c.with_extension("status").is_file());
    let case = case.expect("a passing case");
    let trace = std::fs::read(case.with_extension("trace")).unwrap();
    let err = compare_with(&case, &trace, crate::irsim::heap::leak_a_block).unwrap_err();
    assert!(
        err.contains("heap check: 1 blocks leaked, 0 freed"),
        "{err}"
    );
}
