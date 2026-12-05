//! Failures 8 and 10 in a program of several files name a table or feature as the failing
//! statement wrote it (R18): `NAME of FILE` for the file form, the bare name otherwise.

use crate::irsim::{Faults, Files, run_with};
use crate::lower::lower_units;
use crate::program::folder::MemFolder;

/// Runs `main` with the files `used` under irsim and gives its status and standard error.
fn run(main: &str, used: &[(&str, &str)]) -> (i32, String) {
    let (diagnostics, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
    let checked = checked.unwrap_or_else(|| panic!("does not build: {diagnostics:?}"));
    let module = lower_units(&checked.loaded, &checked.types).expect("lowers");
    let mut files = Files::default();
    let o = run_with(&module, "_start", b"", &[], Faults::default(), &mut files);
    (o.status, String::from_utf8(o.stderr).unwrap())
}

// Each table is loaded by a feature nobody calls, so `save` passes the check and fails at run
// time. The main file's `start` is on line 12.
const D_TABLE: &str =
    "record Row\n  n as number\n\ntable rows of Row in \"d.csv\"\n\nfeature fill\n  load rows\n";

fn with_main_table(start: &str) -> String {
    let head = "use \"d.gloss\"\n\nrecord Row\n  n as number\n\ntable rows of Row in \"m.csv\"\n\n";
    format!("{head}feature fill\n  load rows\n  run fill of d.gloss\n\nfeature start\n{start}")
}

#[test]
fn failure_8_names_a_table_of_a_file_as_written() {
    let main = with_main_table("  save rows of d.gloss\n");
    let want =
        "line 13: failure 8: rows of d.gloss is saved here but was not loaded or cleared first\n";
    assert_eq!(run(&main, &[("d.gloss", D_TABLE)]), (2, want.to_string()));
}

#[test]
fn failure_8_names_a_bare_table_by_its_name() {
    let main = with_main_table("  save rows\n");
    let want = "line 13: failure 8: rows is saved here but was not loaded or cleared first\n";
    assert_eq!(run(&main, &[("d.gloss", D_TABLE)]), (2, want.to_string()));
}

#[test]
fn failure_10_names_a_feature_of_a_file_as_written() {
    let main = "use \"d.gloss\"\n\nfeature down\n  needs n as number\n  if n is -1\n    give 0\n  give (up of d.gloss with n + 1) + 1\n\nfeature start\n  show (down with 1)\n";
    let used = "use \"main.gloss\"\n\nfeature up\n  needs n as number\n  if n is -1\n    give 0\n  give (down of main.gloss with n + 1) + 1\n";
    let want = "line 7: failure 10: calls nested too deep (up of d.gloss)\n";
    assert_eq!(run(main, &[("d.gloss", used)]), (2, want.to_string()));
}
