//! Lowering a program in several files, run under `irsim`.

use crate::Checked;
use crate::ir::Module;
use crate::irsim::{Faults, Files, run_with};
use crate::program::folder::MemFolder;

fn built(main: &str, used: &[(&str, &str)]) -> (Checked, Module) {
    let (ds, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let m = super::lower_units(&checked.loaded, &checked.types).expect("lowers");
    (checked, m)
}

fn output(main: &str, used: &[(&str, &str)]) -> String {
    output_with(main, used, &[])
}

/// Like `output`, with the files `seeded` (name and bytes) in the working folder.
fn output_with(main: &str, used: &[(&str, &str)], seeded: &[(&str, &[u8])]) -> String {
    let (_, m) = built(main, used);
    let (faults, mut files) = (Faults::default(), Files::default());
    for (name, bytes) in seeded {
        files.files.insert(name.to_string(), bytes.to_vec());
    }
    let o = run_with(&m, "_start", b"", &[], faults, &mut files);
    assert_eq!(o.stderr, Vec::<u8>::new(), "stderr");
    assert_eq!(o.heap, None, "leaked or freed a held block");
    String::from_utf8(o.stdout).unwrap()
}

const ROW: &str = "record Row\n  name as text\n\n";

#[test]
fn a_table_of_another_file_is_shared() {
    let main = "use \"d.gloss\"\nfeature start\n  set r to Row of d.gloss with name \"a\"\n  \
                append r to t of d.gloss\n  append r to t of d.gloss\n  \
                set n to count_rows of d.gloss\n  show n\n  show count of t of d.gloss\n";
    let d = format!("{ROW}table t of Row in \"t.csv\"\n\nfeature count_rows\n  give count of t\n");
    assert_eq!(output(main, &[("d.gloss", &d)]), "2\n2\n");
}

#[test]
fn two_tables_named_alike_in_two_files_keep_separate_slots() {
    let main = format!(
        "use \"d.gloss\"\n{ROW}table rows of Row in \"m.csv\"\n\nfeature start\n  \
         set r to Row with name \"a\"\n  append r to rows\n  \
         set s to Row of d.gloss with name \"b\"\n  append s to rows of d.gloss\n  \
         append s to rows of d.gloss\n  show count of rows\n  show count of rows of d.gloss\n  \
         set k to size of d.gloss\n  show k\n"
    );
    let d = format!("{ROW}table rows of Row in \"d.csv\"\n\nfeature size\n  give count of rows\n");
    assert_eq!(output(&main, &[("d.gloss", &d)]), "1\n2\n2\n");
}

#[test]
fn a_loop_walks_a_table_of_another_file() {
    let main = "use \"d.gloss\"\nfeature start\n  set r to Row of d.gloss with name \"a\"\n  \
                append r to t of d.gloss\n  for each x in t of d.gloss\n    show name of x\n";
    let d = format!("{ROW}table t of Row in \"t.csv\"\n");
    assert_eq!(output(main, &[("d.gloss", &d)]), "a\n");
}

#[test]
fn a_feature_of_another_file_loads_its_own_table() {
    let main = "use \"d.gloss\"\nfeature start\n  run fill of d.gloss\n  \
                show count of t of d.gloss\n  show name of first of t of d.gloss\n";
    let d = format!("{ROW}table t of Row in \"t.csv\"\n\nfeature fill\n  load t\n");
    let out = output_with(
        main,
        &[("d.gloss", &d)],
        &[("t.csv", b"name\nx\ny\n".as_slice())],
    );
    assert_eq!(out, "2\nx\n");
}

#[test]
fn table_slots_follow_the_order_of_the_permission_list() {
    let main =
        format!("use \"d.gloss\"\n{ROW}table m1 of Row in \"m1.csv\"\n\nfeature start\n  show 1\n");
    let d = format!("{ROW}table d1 of Row in \"d1.csv\"\ntable d2 of Row in \"d2.csv\"\n");
    let (checked, _) = built(&main, &[("d.gloss", &d)]);
    let tables = super::Context::tables_of(&checked.loaded.units);
    let slots: Vec<&str> = tables.iter().map(|(_, t)| t.path.as_str()).collect();
    let listed: Vec<String> = checked.permissions().into_iter().map(|e| e.file).collect();
    assert_eq!(slots, ["m1.csv", "d1.csv", "d2.csv"]);
    assert_eq!(listed, slots);
}

#[test]
fn a_bare_name_in_a_used_file_calls_its_own_file_even_when_main_defines_it_too() {
    let main = "use \"d.gloss\"\nfeature f\n  give \"main\"\n\n\
                feature start\n  show f\n  run go of d.gloss\n";
    let d = "feature f\n  give \"d\"\n\nfeature go\n  show f\n";
    assert_eq!(output(main, &[("d.gloss", d)]), "main\nd\n");
}

#[test]
fn a_record_of_another_file_is_shown_by_its_own_name() {
    let main = "use \"d.gloss\"\nfeature start\n  \
                set e to Expense of d.gloss with name \"Lunch\", amount 120\n  \
                set l to empty list of Expense of d.gloss\n  show e\n  show l\n";
    let d = "record Expense\n  name as text\n  amount as number\n";
    assert_eq!(
        output(main, &[("d.gloss", d)]),
        "Expense with name \"Lunch\", amount 120\nempty list of Expense\n"
    );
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
    let line = "Expense with name \"Lunch\", amount 120\n";
    assert_eq!(shown, format!("120\nLunch\n{line}"));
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
    assert_eq!(
        shown,
        "2\nOrder with piece (Item with name \"pen\"), qty 2\n"
    );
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
