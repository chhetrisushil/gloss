//! A run-time failure in a file after the main one names the file (P16), under `irsim`.

use crate::ir::{Cond, Inst, Label, Module, Reg, Shift};
use crate::irsim::{Faults, Files, run_with};
use crate::program::folder::MemFolder;

const MAIN: &str = "use \"d.gloss\"\nfeature start\n  run work of d.gloss\n";
const ROW: &str = "record Row\n  name as text\n\n";

fn lowered(main: &str, used: &[(&str, &str)]) -> Module {
    let (ds, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    super::lower_units(&checked.loaded, &checked.types).expect("lowers")
}

/// Makes `routine` fail with failure 1 when its argument `arg` is a line of another file; a
/// line of the main file runs it as before.
fn fail_on_packed_line(m: &mut Module, routine: &str, arg: u32) {
    let f = m.functions.iter_mut().find(|f| f.name == routine);
    let f = f.unwrap_or_else(|| panic!("the build has `{routine}`"));
    let skip = Label(9999);
    let stub = [
        Inst::LoadArg(Reg::A, arg),
        Inst::Shift(Shift::RightLogical, 20),
        Inst::Const(Reg::B, 0),
        Inst::Compare,
        Inst::JumpIf(Cond::Eq, skip),
        Inst::LoadArg(Reg::A, arg),
        Inst::Push(Reg::A),
        Inst::Const(Reg::A, 1),
        Inst::Push(Reg::A),
        Inst::Call("fail_begin".into()),
        Inst::Call("fail_end".into()),
        Inst::Mark(skip),
    ];
    f.body.splice(1..1, stub);
    crate::runtime::add_reachable(m, &["fail_begin".into(), "fail_end".into()]);
}

/// What the program prints to standard error, with `routine` failing as `fail_on_packed_line`.
fn stderr(main: &str, used: &str, seeded: &[(&str, &[u8])], stub: Option<(&str, u32)>) -> String {
    let mut m = lowered(main, &[("d.gloss", used)]);
    if let Some((routine, arg)) = stub {
        fail_on_packed_line(&mut m, routine, arg);
    }
    let mut files = Files::default();
    for (name, bytes) in seeded {
        files.files.insert(name.to_string(), bytes.to_vec());
    }
    let o = run_with(&m, "_start", b"", &[], Faults::default(), &mut files);
    String::from_utf8(o.stderr).unwrap()
}

#[test]
fn a_failure_in_another_file_names_it() {
    let used = "feature work\n  set b to 0\n  show 1 / b\n";
    let err = stderr(MAIN, used, &[], None);
    assert_eq!(
        err,
        "d.gloss line 3: failure 1: dividing by zero (b is 0)\n"
    );
}

#[test]
fn a_failure_in_the_main_file_is_unchanged() {
    let main = "feature start\n  set b to 0\n  show 1 / b\n";
    let m = lowered(main, &[]);
    let o = crate::irsim::run(&m, "_start", b"");
    let err = String::from_utf8(o.stderr).unwrap();
    assert_eq!(err, "line 3: failure 1: dividing by zero (b is 0)\n");
}

#[test]
fn a_csv_failure_in_another_file_names_it() {
    let used = format!("{ROW}table t of Row in \"t.csv\"\n\nfeature work\n  load t\n");
    let bad: &[(&str, &[u8])] = &[("t.csv", b"name\n\"x\n".as_slice())];
    let err = stderr(MAIN, &used, bad, None);
    assert!(
        err.starts_with("d.gloss line 7: failure 6: t.csv line 2: "),
        "{err}"
    );
}

/// Each routine that takes the line, reached from list, copy, expression and table code of
/// the used file, fails on the used file's line.
#[test]
fn every_routine_that_takes_a_line_gets_the_packed_one() {
    let lists = "feature work\n  set xs to list of 1, 2\n  set ys to xs\n  append 3 to ys\n  \
                 show (xs is ys)\n  show xs\n  show 7 as text\n  show 5 as text with 2 places\n  \
                 set xs to list of 9\n";
    let table = format!("{ROW}table t of Row in \"t.csv\"\n\nfeature work\n  clear t\n  save t\n");
    let cases: [(&str, &str, u32, u32); 9] = [
        (lists, "list_new", 2, 2),
        (lists, "list_push", 3, 4),
        (lists, "unique_block", 3, 4),
        (lists, "equal_values", 4, 5),
        (lists, "show_value", 3, 6),
        (lists, "number_text", 2, 7),
        (lists, "number_places", 3, 8),
        (lists, "release", 3, 2),
        (&table, "table_save", 8, 8),
    ];
    for (used, routine, arg, line) in cases {
        let err = stderr(MAIN, used, &[], Some((routine, arg)));
        let want = format!("d.gloss line {line}: failure 1: \n");
        assert_eq!(err, want, "{routine}");
    }
    let err = stderr(MAIN, &table, &[], Some(("list_new", 2)));
    assert_eq!(err, "d.gloss line 7: failure 1: \n");
}

#[test]
fn a_lowering_error_in_a_used_file_names_the_file_and_shows_its_line() {
    let used = "feature work\n  show 1\n";
    let (ds, checked) =
        crate::check_files("main.gloss", MAIN, &MemFolder::new(&[("d.gloss", used)]));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let tables = super::Context::tables_of(&checked.loaded.units);
    let cx = super::Context {
        units: &checked.loaded.units,
        main: &checked.loaded.main_name,
        unit: 1,
        types: &checked.types,
        tables: &tables,
    };
    let d = cx.error(2, "a message");
    assert_eq!(
        (d.source_line.as_str(), d.file),
        ("show 1", Some((1, "d.gloss".to_string())))
    );
    assert!(
        super::Context { unit: 0, ..cx }
            .error(3, "a message")
            .file
            .is_none()
    );
}

#[test]
fn a_test_of_the_main_file_names_the_file_of_a_failure_in_a_feature_of_another() {
    let main = "use \"d.gloss\"\nfeature start\n  show 1\n\ntest \"t\"\n  run work of d.gloss\n";
    let used = "feature work\n  set b to 0\n  show 1 / b\n";
    let (ds, checked) =
        crate::check_files("main.gloss", main, &MemFolder::new(&[("d.gloss", used)]));
    let checked = checked.unwrap_or_else(|| panic!("checks clean: {ds:?}"));
    let m = super::lower_tests_units(&checked.loaded, &checked.types).expect("lowers");
    let o = crate::irsim::run(&m, "_start", b"");
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.contains("d.gloss line 3: failure 1: dividing by zero (b is 0)"),
        "{out}"
    );
}
