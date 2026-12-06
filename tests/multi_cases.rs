//! Every folder `tests/multi_cases/<name>/` is a program in several files: `main.gloss`, the
//! files it uses (any depth) and, beside `main.gloss`, `main.out` (required), and optional
//! `main.in`, `main.err`, `main.warn` (the warnings of a program that builds), `main.status`,
//! `main.tests.out` (the output of the test build; its status is 1 if a test failed, else 0),
//! `main.allow`, `main.args`,
//! `main.links` and `main.files/` (seeded into the program's current folder, `work/`). The
//! folder is loaded with `check_files`. `main.err` is the compile messages when the status is
//! 3 and the program does not build; otherwise the run's standard error. `src/irsim/
//! multi_cases.rs` runs the same cases under `irsim`.

// The shared sweep files hold helpers for other kinds of case that this file does not use.
#![allow(dead_code)]

mod run_support;

use std::path::{Path, PathBuf};

use gloss::program::folder::StdFolder;
use gloss::trace::narrate::Narrator;
use run_support::{DEADLINE, Ran, TempDir, copy_tree, run_case};

include!("run_sweep.inc");
include!("multi_sweep.inc");

fn cases() -> Vec<PathBuf> {
    multi_sweep(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases")).unwrap()
}

#[test]
fn the_sweep_finds_the_multi_cases() {
    assert!(cases().len() >= MIN_MULTI_CASES, "too few multi cases");
}

#[test]
fn the_sweep_reports_what_is_not_part_of_a_case() {
    let dir = TempDir::new("multi-sweep");
    let case = dir.0.join("a");
    std::fs::create_dir(&case).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.out"), "").unwrap();
    std::fs::write(case.join("used.gloss"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    std::fs::create_dir(case.join("main.files")).unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    for orphan in ["main.txt", "main.csv", "main.ulimit", "main.files.out"] {
        std::fs::write(case.join(orphan), "").unwrap();
        let err = multi_sweep(&dir.0).unwrap_err();
        assert!(err.contains(orphan), "{err}");
        std::fs::remove_file(case.join(orphan)).unwrap();
    }
    std::fs::remove_dir(case.join("main.files")).unwrap();
    std::fs::write(case.join("main.files"), "").unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("main.files"));
    std::fs::remove_file(case.join("main.files")).unwrap();
    std::fs::remove_file(case.join("main.out")).unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("no main.out"));
    std::fs::create_dir(dir.0.join("b")).unwrap();
    let err = multi_sweep(&dir.0).unwrap_err();
    assert!(err.contains("b has no main.gloss"), "{err}");
    std::fs::write(dir.0.join("c.gloss"), "").unwrap();
    assert!(
        multi_sweep(&dir.0)
            .unwrap_err()
            .contains("c.gloss is not a case")
    );
}

#[test]
fn a_case_that_does_not_build_needs_its_messages_and_nothing_a_run_uses() {
    let dir = TempDir::new("multi-sweep-status");
    let case = dir.0.join("a");
    std::fs::create_dir(&case).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.status"), "3\n").unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("no main.err"));
    std::fs::write(case.join("main.err"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    for ignored in [
        "main.out",
        "main.in",
        "main.warn",
        "main.allow",
        "main.tests.out",
    ] {
        std::fs::write(case.join(ignored), "").unwrap();
        let err = multi_sweep(&dir.0).unwrap_err();
        let at = case.join(ignored).display().to_string();
        assert!(err.contains(&format!("{at} is ignored")), "{err}");
        std::fs::remove_file(case.join(ignored)).unwrap();
    }
    std::fs::write(case.join("main.links"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
}

/// The checked program of a case, or the compile messages the way `gloss build` prints them.
fn build(case: &Path) -> Result<gloss::Checked, String> {
    let text = std::fs::read_to_string(case).unwrap();
    let copy = linked_copy(case);
    let folder = StdFolder::new(
        copy.as_ref()
            .map_or(case.parent().unwrap(), LinkedCopy::path),
    );
    let (diagnostics, checked) = gloss::check_files("main.gloss", &text, &folder);
    drop(copy);
    let Some(checked) = checked else {
        return Err(diagnostics
            .iter()
            .map(|d| format!("{}\n", d.render()))
            .collect());
    };
    let warnings: String = diagnostics
        .iter()
        .map(|d| format!("{}\n", d.render()))
        .collect();
    let warned = std::fs::read_to_string(case.with_extension("warn")).unwrap_or_default();
    assert_eq!(warned, warnings, "{case:?}: main.warn is the warnings");
    let entries = checked.permissions();
    let needed = if entries.is_empty() {
        String::new()
    } else {
        gloss::permissions::allow_file("main.gloss", &entries)
    };
    let allowed = std::fs::read_to_string(case.with_extension("allow")).unwrap_or_default();
    assert_eq!(
        allowed, needed,
        "{case:?}: main.allow lists the files the program touches"
    );
    Ok(checked)
}

/// Runs `executable` in a fresh folder seeded like the case says: its `main.files` and links.
/// `None` when there is no runner.
fn run_in_work(case: &Path, name: &str, executable: Vec<u8>, args: &[&str]) -> Option<Ran> {
    let dir = TempDir::new(&format!("multi-{name}"));
    let program = dir.0.join("main");
    std::fs::write(&program, executable).unwrap();
    std::fs::set_permissions(
        &program,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let work = dir.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    if case.with_extension("files").is_dir() {
        copy_tree(&case.with_extension("files"), &work);
    }
    for link in case_lines(case, "links") {
        let (from, to) = link.split_once(" -> ").expect("a `link -> target` line");
        std::os::unix::fs::symlink(to, work.join(from)).unwrap();
    }
    let input = std::fs::read(case.with_extension("in")).unwrap_or_default();
    let ran = run_case(&program, &input, DEADLINE, &work, args, None)?;
    // The tests build never writes a file, and a run must leave the folder as the case says.
    let left = compare_trees(&read_tree(&work), &expected_tree(case));
    Some(ran.and_then(|r| {
        left.map(|()| r)
            .map_err(|p| format!("the folder differs: {p}"))
    }))
}

#[test]
fn every_multi_case_builds_and_runs() {
    for case in cases() {
        let name = case
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        let beside = |ext: &str| std::fs::read(case.with_extension(ext)).ok();
        if skipped_without_links(&case) {
            continue;
        }
        let built = build(&case);
        if case_status(&case) == 3 {
            let messages = built.err().unwrap_or_else(|| panic!("{name} builds"));
            assert_eq!(
                messages.into_bytes(),
                beside("err").unwrap_or_default(),
                "{name}"
            );
            continue;
        }
        let checked = built.unwrap_or_else(|e| panic!("{name}: {e}"));
        let executable = checked
            .executable()
            .unwrap_or_else(|d| panic!("{}", d.render()));
        let args = case_lines(&case, "args");
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Some(ran) = run_in_work(&case, name, executable, &args) {
            let want = (
                case_status(&case),
                beside("out").unwrap(),
                beside("err").unwrap_or_default(),
            );
            assert_eq!(
                ran.unwrap_or_else(|e| panic!("{name}: {e}")),
                want,
                "{name}"
            );
        }
        if let Some(want) = beside("tests.out") {
            let tests = checked
                .test_executable()
                .unwrap_or_else(|d| panic!("{}", d.render()));
            if let Some(ran) = run_in_work(&case, name, tests, &[]) {
                let want = (tests_status(&want), want, Vec::new());
                assert_eq!(
                    ran.unwrap_or_else(|e| panic!("{name}: {e}")),
                    want,
                    "{name} tests"
                );
            }
        }
    }
}

/// The cases that hold a `main.trace`, built (they all build).
fn trace_cases() -> Vec<(String, PathBuf, gloss::Checked)> {
    let mains = multi_trace_cases(&cases()).unwrap();
    assert!(mains.len() >= MIN_MULTI_TRACE_CASES, "too few trace cases");
    mains
        .into_iter()
        .map(|case| {
            let name = case.parent().unwrap().file_name().unwrap();
            let name = name.to_str().unwrap().to_string();
            let checked = build(&case).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, case, checked)
        })
        .collect()
}

#[test]
fn multi_cases_trace_as_written() {
    for (name, case, checked) in trace_cases() {
        let bytes = checked
            .trace_executable()
            .unwrap_or_else(|d| panic!("{}", d.render()));
        // The trace run's standard error is empty: a failure is the trace's last event, and
        // the narrator (not the trace program) writes it to standard error.
        let want = (
            case_status(&case),
            std::fs::read(case.with_extension("trace")).unwrap(),
            Vec::new(),
        );
        if let Some(ran) = run_in_work(&case, &format!("{name}-trace"), bytes, &[]) {
            assert_eq!(
                ran.unwrap_or_else(|e| panic!("{name}: {e}")),
                want,
                "{name}"
            );
        }
    }
}

#[test]
fn multi_cases_narrate_as_written() {
    for (name, case, checked) in trace_cases() {
        let mut narrator = Narrator::for_units(checked.units(), "main.gloss");
        let trace = std::fs::read_to_string(case.with_extension("trace")).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for line in trace.lines() {
            narrator
                .line(line, &mut out, &mut err)
                .unwrap()
                .unwrap_or_else(|e| panic!("{name}: {e} in {line}"));
        }
        let want = std::fs::read(case.with_extension("trace.out")).unwrap();
        assert_eq!(String::from_utf8(out).unwrap().as_bytes(), want, "{name}");
        // What the narrator writes for a failure is what the real program writes.
        let real = std::fs::read(case.with_extension("err")).unwrap_or_default();
        assert_eq!(
            String::from_utf8(err).unwrap().as_bytes(),
            real,
            "{name} stderr"
        );
    }
}

#[test]
fn the_tests_status_follows_the_summary() {
    assert_eq!(tests_status(b"pass  a\n\n1 passed, 0 failed\n"), 0);
    assert_eq!(tests_status(b"fail  a\n\n0 passed, 1 failed\n"), 1);
    assert_eq!(
        tests_status(b"pass  a, 0 failed\n\n0 passed, 1 failed\n"),
        1
    );
}
