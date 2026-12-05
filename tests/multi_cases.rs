//! Every folder `tests/multi_cases/<name>/` is a program in several files: `main.gloss`, the
//! files it uses (any depth) and, beside `main.gloss`, `main.out` (required), and optional
//! `main.in`, `main.err`, `main.status`, `main.tests.out`, `main.allow`, `main.args`,
//! `main.links` and `main.files/` (seeded into the program's current folder, `work/`). The
//! folder is loaded with `check_files`. `main.err` is the compile messages when the status is
//! 3 and the program does not build; otherwise the run's standard error. `src/irsim/
//! multi_cases.rs` runs the same cases under `irsim`.

// The shared sweep files hold helpers for other kinds of case that this file does not use.
#![allow(dead_code)]

mod run_support;

use std::path::{Path, PathBuf};

use gloss::program::folder::StdFolder;
use run_support::{DEADLINE, TempDir, copy_tree, run_case};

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

/// The executable of a case, or the compile messages the way `gloss build` prints them.
fn build(case: &Path) -> Result<Vec<u8>, String> {
    let text = std::fs::read_to_string(case).unwrap();
    let folder = StdFolder::new(case.parent().unwrap());
    let (diagnostics, checked) = gloss::check_files("main.gloss", &text, &folder);
    let Some(checked) = checked else {
        return Err(diagnostics
            .iter()
            .map(|d| format!("{}\n", d.render()))
            .collect());
    };
    let allow = gloss::permissions::allow_file("main.gloss", &checked.permissions());
    let allowed = std::fs::read_to_string(case.with_extension("allow")).unwrap_or_default();
    let needed = if checked.permissions().is_empty() {
        String::new()
    } else {
        allow
    };
    assert_eq!(
        allowed, needed,
        "{case:?}: main.allow lists the files the program touches"
    );
    checked.executable().map_err(|d| d.render())
}

fn status_of(case: &Path) -> i32 {
    let text = std::fs::read_to_string(case.with_extension("status")).unwrap_or_default();
    text.trim().parse().unwrap_or(0)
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
        let built = build(&case);
        if status_of(&case) == 3 {
            let messages = built.err().unwrap_or_else(|| panic!("{name} builds"));
            assert_eq!(
                messages.into_bytes(),
                beside("err").unwrap_or_default(),
                "{name}"
            );
            continue;
        }
        let executable = built.unwrap_or_else(|e| panic!("{name}: {e}"));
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
        for link in case_lines(&case, "links") {
            let (from, to) = link.split_once(" -> ").expect("a `link -> target` line");
            std::os::unix::fs::symlink(to, work.join(from)).unwrap();
        }
        let args = case_lines(&case, "args");
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let input = beside("in").unwrap_or_default();
        let Some(ran) = run_case(&program, &input, DEADLINE, &work, &args, None) else {
            continue;
        };
        let want = (
            status_of(&case),
            beside("out").unwrap(),
            beside("err").unwrap_or_default(),
        );
        assert_eq!(ran.unwrap(), want, "{name}");
        if let Err(problem) = compare_trees(&read_tree(&work), &expected_tree(&case)) {
            panic!("{name}: the folder differs: {problem}");
        }
    }
}
