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

#[test]
fn comparing_two_call_results_frees_both() {
    let text = format!("{MAKE}feature start\n  if make is make\n    show \"same\"\n");
    let o = go(&text, false);
    assert_eq!(o.stdout, b"same\n");
    assert_eq!(o.heap, None);
}

#[test]
fn an_argument_built_for_a_call_is_freed_after_it() {
    // The callee builds a value of the argument's size, then shows the argument: the argument
    // must still be held, or the new list would reuse its block.
    let look = "feature look\n  needs xs as list of number\n  show (list of 7, 8)\n  show xs\n\n";
    let o = go(
        &format!("{look}feature start\n  run look with (list of 1, 2)\n"),
        false,
    );
    assert_eq!(o.stdout, b"list of 7, 8\nlist of 1, 2\n");
    assert_eq!(o.heap, None);
}

#[test]
fn a_discarded_result_is_freed() {
    // The checker refuses `run` of a feature that gives a value, so a result is only ever
    // discarded as the argument of a `run`.
    let take = "feature take\n  needs xs as list of number\n  show count of xs\n\n";
    let o = go(
        &format!("{MAKE}{take}feature start\n  run take with make\n"),
        false,
    );
    assert_eq!(o.stdout, b"2\n");
    assert_eq!(o.heap, None);
}

#[test]
fn reading_an_item_of_a_temporary_frees_it_and_a_kept_read_survives() {
    let pair = "feature pair\n  give list of (7 as text), (8 as text)\n\n";
    let shown = go(
        &format!("{pair}feature start\n  show item 1 of pair\n"),
        false,
    );
    assert_eq!((shown.stdout.as_slice(), shown.heap), (&b"7\n"[..], None));
    // The stored item is retained before the list goes, so it is read after the list is freed.
    let kept = go(
        &format!("{pair}feature start\n  set t to item 2 of pair\n  show t\n"),
        false,
    );
    assert_eq!(kept.stdout, b"8\n");
    assert_eq!(
        kept.heap.as_deref(),
        Some("heap check: 1 blocks leaked, 0 freed while still held")
    );
}
