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

use run_support::TempDir;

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
