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

#[test]
fn a_feature_frees_its_locals() {
    let text = "record R\n  name as text\n\nfeature start\n  set s to 7 as text\n  \
                set r to R with name s\n  set xs to list of s, s\n  show r\n  show xs\n";
    let o = go(text, false);
    assert_eq!(o.stdout, b"R with name \"7\"\nlist of \"7\", \"7\"\n");
    assert_eq!(o.heap, None);
}

#[test]
fn a_test_body_frees_its_locals() {
    let text = "feature start\n  show 1\n\ntest \"t\"\n  set s to 7 as text\n  \
                set xs to list of s\n  expect s is \"7\"\n";
    let o = go(text, true);
    assert_eq!(o.heap, None, "{}", String::from_utf8_lossy(&o.stdout));
}
