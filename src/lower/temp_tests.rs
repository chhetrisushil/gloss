//! Owned values that are not stored are released after their last use (P6, P8).
use crate::irsim::{Faults, Files, Outcome, run_checked};
use crate::lower::{lower, lower_trace};
use crate::source::Source;

/// Runs `text` (a trace build when `trace`) with the leak check.
fn go(text: &str, trace: bool) -> Outcome {
    let src = Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let checked = crate::check::check(&program, &src);
    let types = checked
        .types
        .unwrap_or_else(|| panic!("{:?}", checked.diagnostics));
    let m = if trace { lower_trace } else { lower }(&program, &types, &src).expect("lowers");
    let o = run_checked(
        &m,
        "_start",
        b"",
        &[],
        Faults::default(),
        &mut Files::default(),
    );
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    let held = o.heap.as_deref().unwrap_or("").lines();
    assert!(
        held.into_iter()
            .all(|l| l.ends_with(", 0 freed while still held"))
    );
    o
}

const MAKE: &str = "feature make\n  give list of 1, 2\n\n";

#[test]
fn showing_a_built_list_frees_it() {
    let o = go("feature start\n  show (list of 1, 2)\n", false);
    assert_eq!(o.stdout, b"list of 1, 2\n");
    assert_eq!(o.heap, None);
}

#[test]
fn as_text_in_a_show_is_freed() {
    let o = go("feature start\n  show 7 as text, \"-\", 8 as text\n", false);
    assert_eq!(o.stdout, b"7-8\n");
    assert_eq!(o.heap, None);
}

#[test]
fn a_traced_show_still_writes_the_value() {
    let o = go(&format!("{MAKE}feature start\n  show make\n"), true);
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(out.contains("list of 1, 2"), "{out}");
    assert_eq!(o.heap, None);
}
