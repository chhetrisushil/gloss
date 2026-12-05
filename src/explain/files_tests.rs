//! `gloss explain` over a program in several files (P17).

use crate::program::folder::MemFolder;

const MAIN: &str = "use \"d.gloss\"\nfeature start\n  run count_rows of d.gloss\n";
const D: &str = "record Expense\n  name as text\n\nfeature count_rows\n  \
                 set e to Expense with name \"a\"\n  show name of e\n";

fn explain(main: &str, used: &str) -> String {
    let (ds, checked) =
        crate::check_files("main.gloss", main, &MemFolder::new(&[("d.gloss", used)]));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    checked.explanation("main.gloss").expect("explains")
}

#[test]
fn a_feature_of_another_file_has_its_path_in_the_header() {
    let out = explain(MAIN, D);
    assert!(
        out.contains("\nfeature count_rows of d.gloss (line 4)\n"),
        "{out}"
    );
    assert!(out.contains("\nfeature start (line 2)\n"), "{out}");
}

#[test]
fn its_lines_carry_the_path() {
    let out = explain(MAIN, D);
    assert!(
        out.contains("\nd.gloss line 5: set e to Expense with name \"a\"\n"),
        "{out}"
    );
    assert!(
        out.contains("\nd.gloss line 4: feature count_rows\n"),
        "{out}"
    );
    // The main file's lines stay plain.
    assert!(
        out.contains("\nline 3: run count_rows of d.gloss\n"),
        "{out}"
    );
}

#[test]
fn a_failure_comment_carries_the_path() {
    let d = "feature count_rows\n  set n to 900000000000000\n  add n to n\n  add n to n\n";
    let out = explain(MAIN, d);
    assert!(out.contains("\nfailure 4, d.gloss line 3\n"), "{out}");
}

#[test]
fn features_named_alike_in_two_files_have_their_own_names() {
    let main = "use \"d.gloss\"\nfeature work\n  set a to 1\n  show a\n\n\
                feature start\n  run work\n  run work of d.gloss\n";
    let d = "feature work\n  set b to 2\n  show b\n";
    let out = explain(main, d);
    let (here, there) = out.split_once("feature work of d.gloss").expect("both");
    assert!(here.contains("\n  a: number, created on line 3"), "{out}");
    assert!(there.contains("\n  b: number, created on line 2"), "{out}");
    assert!(!there.contains("\n  a: number"), "{out}");
}

#[test]
fn a_loop_variable_of_a_used_files_record_is_shown_by_its_bare_name() {
    let d = "record Expense\n  name as text\n\nfeature count_rows\n  \
             set xs to list of (Expense with name \"a\")\n  for each x in xs\n    show name of x\n";
    let out = explain(MAIN, d);
    assert!(
        out.contains("\n  x: Expense, loop variable on line 6, at [rbp-"),
        "{out}"
    );
}

#[test]
fn a_used_files_continued_and_entry_headers_carry_the_path() {
    let out = explain(MAIN, D);
    assert!(
        out.contains("\nd.gloss line 4: feature count_rows (continued)\n"),
        "{out}"
    );
    let entry = "\nd.gloss line 4: feature count_rows\n    push rbp\n";
    assert!(out.contains(entry), "{out}");
}

#[test]
fn a_types_name_in_the_listing_is_shown_in_its_own_file() {
    let out = explain(MAIN, D);
    assert!(
        out.contains("\n  e: Expense, created on line 5, at [rbp-"),
        "{out}"
    );
    // A path shows only in a P17 header or in the name of a routine (called or listed).
    for line in out.lines().filter(|l| l.contains(".gloss/")) {
        let t = line.trim_start();
        let routine = t.starts_with("call f_") || t.starts_with("routine f_");
        assert!(routine, "{line}\n{out}");
    }
    for line in out.lines().filter(|l| l.contains("d.gloss")) {
        let header = line.starts_with("feature ")
            || line.starts_with("d.gloss line ")
            || line.starts_with("failure ")
            || line.starts_with("Explain ")
            || line.trim_start().starts_with("call f_")
            || line.contains("run count_rows of d.gloss")
            // The runtime's own text naming the file in a failure message.
            || line.contains("; \"d.gloss ")
            // Failure 10 names the call as written (R18).
            || line.contains("nested too deep (count_rows of d.gloss)")
            || line.contains("; \"count_rows of d.gloss\"");
        assert!(header, "{line}\n{out}");
    }
}
