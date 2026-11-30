//! The memory-limit run cases (`tests/run/memory_*`), run in irsim with their loop counts
//! divided by 100 and the leak check on. Their `.ulimit` cases are skipped by the sweep.
use crate::irsim::{Faults, Files, run_with};
use crate::lower::lower;
use crate::source::Source;

/// Runs the case `name` with each `(from, to)` replacement applied once to its source.
fn go(name: &str, changes: &[(&str, &str)]) -> Vec<u8> {
    let path = format!("{}/tests/run/{name}.gloss", env!("CARGO_MANIFEST_DIR"));
    let mut text = std::fs::read_to_string(path).unwrap();
    for (from, to) in changes {
        assert_eq!(text.matches(from).count(), 1, "{name}: {from}");
        text = text.replace(from, to);
    }
    let src = Source::new(&text);
    let program = crate::parse_source(&src).expect("parses");
    let types = crate::check::check(&program, &src).types.expect("checks");
    let m = lower(&program, &types, &src).expect("lowers");
    let o = run_with(
        &m,
        "_start",
        b"",
        &[],
        Faults::default(),
        &mut Files::default(),
    );
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.heap, None);
    o.stdout
}

#[test]
fn rebuilding_a_list_frees_the_old_one() {
    let out = go(
        "memory_rebuild",
        &[("1 to 100000", "1 to 1000"), ("with 1000", "with 10")],
    );
    assert_eq!(out, b"10\n");
}

#[test]
fn sharing_a_list_leaves_one_block() {
    let out = go(
        "memory_share",
        &[
            ("1 to 10000\n", "1 to 100\n"),
            ("1 to 100000\n", "1 to 1000\n"),
        ],
    );
    assert_eq!(out, b"100 1000\n");
}

#[test]
fn rebuilding_a_tree_frees_the_old_one() {
    let out = go("memory_tree", &[("1 to 600000", "1 to 500")]);
    assert_eq!(out, b"1\n3\n4\n5\n7\n8\n9\n");
}

#[test]
fn walking_a_linked_list_holds_no_extra_count() {
    let out = go("memory_walk", &[("1 to 20000", "1 to 200")]);
    assert_eq!(out, b"200\n");
}
