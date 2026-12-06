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
    let text = std::fs::read_to_string(case).unwrap();
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = check(&program, &src).types.expect("checks clean");
    let mut module = lower_trace(&program, &types, &src).expect("lowers");
    change(&mut module);
    run_module(case, trace, &module)
}

/// Runs a lowered trace `module` of `case` under irsim and compares it with `trace`, the way
/// `compare` does.
fn run_module(case: &Path, trace: &[u8], module: &Module) -> Result<(), String> {
    let beside = |ext: &str| std::fs::read(case.with_extension(ext)).ok();
    let mut files = Files::default();
    let seeded = case.with_extension("files");
    if seeded.is_dir() {
        super::cases::seed_files(&mut files, &seeded);
    }
    let input = beside("in").unwrap_or_default();
    let o = run_with(module, "_start", &input, &[], Faults::default(), &mut files);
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
    let module = units_module(&case);
    assert!(run_module(&case, b"not what the case prints\n", &module).is_err());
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

/// Runs the trace build of a program of `main` and the `used` files under irsim, with `stdin`.
fn trace_run(main: &str, used: &[(&str, &str)], stdin: &[u8]) -> crate::irsim::Outcome {
    use crate::program::folder::MemFolder;
    let (ds, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let module = crate::lower::lower_trace_units(&checked.loaded, &checked.types).expect("lowers");
    run_with(
        &module,
        "_start",
        stdin,
        &[],
        Faults::default(),
        &mut Files::default(),
    )
}

/// The trace standard output of a program that succeeds, under irsim.
fn trace_of(main: &str, used: &[(&str, &str)]) -> String {
    let o = trace_run(main, used, b"");
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn trace_names_the_source_of_a_used_files_events() {
    let main = "use \"greet.gloss\"\n\nfeature start\n  run hello of greet.gloss\n";
    let greet = "feature hello\n  show \"hi\"\n";
    assert_eq!(
        trace_of(main, &[("greet.gloss", greet)]),
        "{\"line\":4,\"event\":\"enter\",\"feature\":\"hello of greet.gloss\",\"inputs\":{}}\n\
         {\"line\":2,\"source\":\"greet.gloss\",\"event\":\"show\",\"text\":\"hi\"}\n\
         {\"line\":4,\"event\":\"leave\",\"feature\":\"hello of greet.gloss\"}\n"
    );
}

#[test]
fn trace_tells_same_named_features_apart() {
    let main = "use \"b.gloss\"\n\nfeature twice\n  needs n as number\n  give n * 2\n\n\
                feature start\n  set x to twice with 1\n  set y to twice of b.gloss with 5\n";
    let b = "feature twice\n  needs n as number\n  give n * 3\n";
    let trace = trace_of(main, &[("b.gloss", b)]);
    assert!(
        trace.contains(
            "\"event\":\"enter\",\"feature\":\"twice\",\"inputs\":{\"n\":{\"number\":\"1\"}}"
        ),
        "{trace}"
    );
    assert!(trace.contains("\"event\":\"enter\",\"feature\":\"twice of b.gloss\",\"inputs\":{\"n\":{\"number\":\"5\"}}"), "{trace}");
    assert!(
        trace.contains("\"event\":\"leave\",\"feature\":\"twice of b.gloss\""),
        "{trace}"
    );
}

#[test]
fn trace_names_a_used_files_table() {
    let main = "use \"data.gloss\"\n\nfeature start\n  clear rows of data.gloss\n  run wipe of data.gloss\n";
    let data = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\nfeature wipe\n  clear rows\n";
    let trace = trace_of(main, &[("data.gloss", data)]);
    let files: Vec<&str> = trace
        .lines()
        .filter(|l| l.contains("\"event\":\"file\""))
        .collect();
    assert_eq!(files.len(), 2, "{trace}");
    assert!(
        files[0].starts_with(
            "{\"line\":4,\"event\":\"file\",\"table\":\"rows of data.gloss\",\"file\":\"rows.csv\""
        ),
        "{trace}"
    );
    assert!(files[1].starts_with("{\"line\":7,\"source\":\"data.gloss\",\"event\":\"file\",\"table\":\"rows of data.gloss\",\"file\":\"rows.csv\""), "{trace}");
}

#[test]
fn trace_names_a_used_files_table_on_load() {
    let main = "use \"data.gloss\"\n\nfeature start\n  load rows of data.gloss\n  run read of data.gloss\n";
    let data = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\nfeature read\n  load rows\n";
    let trace = trace_of(main, &[("data.gloss", data)]);
    let files: Vec<&str> = trace
        .lines()
        .filter(|l| l.contains("\"event\":\"file\""))
        .collect();
    assert_eq!(files.len(), 2, "{trace}");
    assert!(
        files[0].starts_with("{\"line\":4,\"event\":\"file\",\"table\":\"rows of data.gloss\",\"file\":\"rows.csv\",\"action\":\"load\""),
        "{trace}"
    );
    assert!(
        files[1].starts_with("{\"line\":7,\"source\":\"data.gloss\",\"event\":\"file\",\"table\":\"rows of data.gloss\",\"file\":\"rows.csv\",\"action\":\"load\""),
        "{trace}"
    );
}

/// What `gloss trace` lowers: a trace module of a checked program, through `lower_trace_units`.
fn units_module(case: &Path) -> Module {
    let text = std::fs::read_to_string(case).unwrap();
    let folder = crate::program::folder::MemFolder::new(&[]);
    let (_, checked) = crate::check_files("main.gloss", &text, &folder);
    let checked = checked.expect("checks clean");
    crate::lower::lower_trace_units(&checked.loaded, &checked.types).unwrap()
}

/// The proof that a single-file trace is unchanged by M10b: every case's goldens predate it
/// (`.trace`, `.err`, `.status`), and the module `gloss trace` lowers still writes them.
#[test]
fn every_trace_case_matches_its_older_goldens_through_lower_trace_units() {
    for case in cases() {
        let trace = std::fs::read(case.with_extension("trace")).unwrap();
        if let Err(problem) = run_module(&case, &trace, &units_module(&case)) {
            panic!("{problem}");
        }
    }
}

#[test]
fn lower_trace_and_lower_trace_units_agree_on_one_file() {
    for case in cases() {
        let text = std::fs::read_to_string(&case).unwrap();
        let src = Source::new(&text);
        let program = crate::parse_source(&src).expect("parses");
        let types = check(&program, &src).types.expect("checks clean");
        let old = lower_trace(&program, &types, &src).expect("lowers");
        let (_, checked) = crate::check_files(
            "main.gloss",
            &text,
            &crate::program::folder::MemFolder::new(&[]),
        );
        let checked = checked.expect("checks clean");
        let new = crate::lower::lower_trace_units(&checked.loaded, &checked.types).unwrap();
        assert!(old == new, "{case:?}");
    }
}

const CALC_MAIN: &str = "use \"calc.gloss\"\n\nfeature start\n  run go of calc.gloss\n";

#[test]
fn trace_fail_in_a_used_file_names_its_source() {
    let calc = "feature go\n  set n to 0\n  show 1 / n\n";
    let o = trace_run(CALC_MAIN, &[("calc.gloss", calc)], b"");
    assert_eq!(o.status, 2);
    let out = String::from_utf8(o.stdout).unwrap();
    let last = out.lines().last().unwrap();
    assert_eq!(
        last,
        "{\"line\":3,\"source\":\"calc.gloss\",\"event\":\"fail\",\"failure\":1,\
         \"message\":\"dividing by zero (n is 0)\"}"
    );
}

#[test]
fn trace_fail_in_the_main_file_has_no_source() {
    let main = "use \"calc.gloss\"\n\nfeature start\n  set n to 0\n  show 1 / n\n";
    let o = trace_run(main, &[("calc.gloss", "feature go\n  show 1\n")], b"");
    assert_eq!(o.status, 2);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.lines()
            .last()
            .unwrap()
            .starts_with("{\"line\":5,\"event\":\"fail\""),
        "{out}"
    );
}

#[test]
fn trace_ask_in_a_used_file_names_its_source() {
    let calc = "feature go\n  ask \"Name?\" into who\n  show who\n";
    let o = trace_run(CALC_MAIN, &[("calc.gloss", calc)], b"Ann\n");
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.contains(
            "{\"line\":2,\"source\":\"calc.gloss\",\"event\":\"show\",\"text\":\"Name?\"}\n"
        ),
        "{out}"
    );
}
