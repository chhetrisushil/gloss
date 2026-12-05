//! Lowering a program in several files, run under `irsim`.

use crate::Checked;
use crate::ir::Module;
use crate::irsim::run;
use crate::program::folder::MemFolder;

fn built(main: &str, used: &[(&str, &str)]) -> (Checked, Module) {
    let (ds, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let m = super::lower_units(&checked.loaded, &checked.types).expect("lowers");
    (checked, m)
}

fn output(main: &str, used: &[(&str, &str)]) -> String {
    let (_, m) = built(main, used);
    let o = run(&m, "_start", b"");
    assert_eq!(o.stderr, Vec::<u8>::new(), "stderr");
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn a_run_of_another_file_runs_it() {
    let main = "use \"d.gloss\"\nfeature start\n  run hello of d.gloss\n";
    let d = "feature hello\n  show \"from d\"\n";
    assert_eq!(output(main, &[("d.gloss", d)]), "from d\n");
}

#[test]
fn a_call_and_a_bare_name_of_another_file_run_it() {
    let main = "use \"d.gloss\"\nfeature start\n  set a to twice of d.gloss with 4\n  \
                set b to seven of d.gloss\n  show a\n  show b\n";
    let d = "feature twice\n  needs n as number\n  give n * 2\n\n\
             feature seven\n  give 7\n";
    assert_eq!(output(main, &[("d.gloss", d)]), "8\n7\n");
}

#[test]
fn two_features_named_alike_in_two_files_are_two_routines() {
    let main = "use \"d.gloss\"\nfeature f\n  show \"main\"\n\n\
                feature start\n  run f\n  run f of d.gloss\n";
    let d = "feature f\n  show \"d\"\n";
    assert_eq!(output(main, &[("d.gloss", d)]), "main\nd\n");
}

#[test]
fn a_record_of_another_file_is_built_read_and_shown() {
    let main = "use \"d.gloss\"\nfeature start\n  \
                set e to Expense of d.gloss with name \"Lunch\", amount 120\n  \
                show amount of e\n  show name of e\n  show e\n";
    let d = "record Expense\n  name as text\n  amount as number\n";
    let shown = output(main, &[("d.gloss", d)]);
    assert!(shown.starts_with("120\nLunch\n"), "{shown}");
    assert!(shown.contains("Lunch"), "{shown}");
}

#[test]
fn two_records_named_alike_in_two_files_are_two_types() {
    let main = "use \"d.gloss\"\nrecord E\n  n as number\n\nfeature start\n  \
                set a to E with n 1\n  set b to E of d.gloss with label \"x\", n 2\n  \
                show n of a\n  show label of b\n  show n of b\n";
    let d = "record E\n  label as text\n  n as number\n";
    assert_eq!(output(main, &[("d.gloss", d)]), "1\nx\n2\n");
}

#[test]
fn a_record_of_another_file_has_fields_typed_in_its_own_file() {
    let main = "use \"d.gloss\"\nuse \"e.gloss\"\nfeature start\n  \
                set i to Item of e.gloss with name \"pen\"\n  \
                set o to Order of d.gloss with piece i, qty 2\n  \
                show qty of o\n  show o\n";
    let d = "use \"e.gloss\"\nrecord Order\n  piece as Item of e.gloss\n  qty as number\n";
    let e = "record Item\n  name as text\n";
    let shown = output(main, &[("d.gloss", d), ("e.gloss", e)]);
    assert!(shown.starts_with("2\n") && shown.contains("pen"), "{shown}");
}

#[test]
fn routine_names_follow_keys() {
    let main = "use \"d.gloss\"\nfeature start\n  run count_rows of d.gloss\n";
    let d = "feature count_rows\n  show 1\n";
    let (_, m) = built(main, &[("d.gloss", d)]);
    let names: Vec<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
    assert!(names.contains(&"f_d.gloss/count_rows"), "{names:?}");
    assert!(names.contains(&"f_start"), "{names:?}");
}

#[test]
fn routine_names_with_a_path_go_through_the_encoder_and_the_listing() {
    let main = "use \"my-dir/x.gloss\"\nuse \"d.gloss\"\nfeature start\n  \
                run go of my-dir/x.gloss\n  run count_rows of d.gloss\n";
    let x = "feature go\n  show 1\n  if 1 is 1\n    show 2\n";
    let d = "feature count_rows\n  show 3\n  if 1 is 1\n    show 4\n";
    let (checked, m) = built(main, &[("my-dir/x.gloss", x), ("d.gloss", d)]);
    assert!(checked.executable().is_ok());
    let routines = crate::target::x86_64_linux().listing(&m).expect("lists");
    let names: Vec<&str> = routines.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"f_d.gloss/count_rows"), "{names:?}");
    assert!(names.contains(&"f_my-dir/x.gloss/go"), "{names:?}");
}
