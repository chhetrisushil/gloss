use super::arith::{DIVIDE, ENTRIES, MULTIPLY, PREFIX, REMAINDER, call};
use super::inst::A;

#[test]
fn the_entries_are_the_three_helpers_with_the_prefix() {
    assert_eq!(ENTRIES, [MULTIPLY, DIVIDE, REMAINDER]);
    assert!(ENTRIES.iter().all(|e| e.starts_with(PREFIX)));
}

#[test]
fn call_emits_the_branch_and_link_and_refuses_other_names() {
    for name in [MULTIPLY, DIVIDE, REMAINDER] {
        let mut out = Vec::new();
        call(name, &mut out).unwrap();
        assert_eq!(out, [A::Bl(name.to_string())]);
    }
    let mut out = Vec::new();
    assert!(call("arm64.other", &mut out).is_err());
    assert!(out.is_empty());
}
