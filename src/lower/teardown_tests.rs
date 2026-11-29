//! Every frame frees what it holds before it returns (P8, P11).
use crate::irsim::{Faults, Files, Outcome, run_checked};
use crate::lower::{lower, lower_tests};
use crate::source::Source;

/// Runs `text` (its tests when `tests`) with the leak check; the run must succeed.
fn go(text: &str, tests: bool) -> Outcome {
    let src = Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let checked = crate::check::check(&program, &src);
    let types = checked
        .types
        .unwrap_or_else(|| panic!("{:?}", checked.diagnostics));
    let m = if tests { lower_tests } else { lower }(&program, &types, &src).expect("lowers");
    let files = &mut Files::default();
    let o = run_checked(&m, "_start", b"", &[], Faults::default(), files);
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    o
}

const MAKE: &str = "feature make\n  give list of 1, 2\n\n";

#[test]
fn a_feature_frees_its_locals() {
    let text = "record R\n  name as text\n\nfeature start\n  set s to 7 as text\n  \
                set r to R with name s\n  set xs to list of s, s\n  show r\n  show xs\n";
    let o = go(text, false);
    assert_eq!(o.stdout, b"R with name \"7\"\nlist of \"7\", \"7\"\n");
    assert_eq!(o.heap, None);
}

#[test]
fn give_hands_over_its_value() {
    let text = "feature made\n  set xs to list of 1, 2\n  give xs\n\n\
                feature start\n  set a to made\n  show a\n";
    let o = go(text, false);
    assert_eq!(o.stdout, b"list of 1, 2\n");
    assert_eq!(o.heap, None);
}

#[test]
fn give_of_an_input_retains_it() {
    let text = "feature same\n  needs t as text\n  set copy to t\n  give t\n\n\
                feature start\n  set s to 7 as text\n  set u to same with s\n  \
                set s to 8 as text\n  set w to 9 as text\n  show u\n  show s\n  show w\n";
    let o = go(text, false);
    // Without the retain, `u` and `s` share one block: setting `s` frees it and `w` reuses it.
    assert_eq!(o.stdout, b"7\n8\n9\n");
    assert_eq!(o.heap, None);
}

#[test]
fn give_inside_a_loop_frees_the_walked_copy() {
    let text = format!(
        "{MAKE}feature head_of\n  for each n in make\n    give n\n  give 0\n\n\
         feature start\n  show head_of\n"
    );
    let o = go(&text, false);
    assert_eq!(o.stdout, b"1\n");
    assert_eq!(o.heap, None);
}

#[test]
fn the_search_tree_runs_clean() {
    let o = go(include_str!("../../tests/run/nested_tree.gloss"), false);
    assert_eq!(o.stdout, b"1\n3\n3\n5\n8\n9\n");
    assert_eq!(o.heap, None);
}

#[test]
fn a_test_body_frees_its_locals() {
    let text = "feature start\n  show 1\n\ntest \"t\"\n  set s to 7 as text\n  \
                set xs to list of s\n  expect s is \"7\"\n";
    let o = go(text, true);
    assert_eq!(o.heap, None, "{}", String::from_utf8_lossy(&o.stdout));
}
