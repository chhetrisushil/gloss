//! Runs the step page's JavaScript self-test under node.

use std::io::Write;
use std::process::Command;

#[derive(Debug, PartialEq)]
enum NodePolicy {
    Run,
    Skip,
    Fail,
}

/// `Run` if node exists; otherwise `Fail` in CI, else `Skip`.
fn node_policy(have_node: bool, in_ci: bool) -> NodePolicy {
    match (have_node, in_ci) {
        (true, _) => NodePolicy::Run,
        (false, true) => NodePolicy::Fail,
        (false, false) => NodePolicy::Skip,
    }
}

const SKIP: &str = "SKIPPED: node not found; the step page's JavaScript was not run";

#[test]
fn policy_runs_when_node_exists_and_otherwise_fails_in_ci() {
    assert_eq!(node_policy(true, false), NodePolicy::Run);
    assert_eq!(node_policy(true, true), NodePolicy::Run);
    assert_eq!(node_policy(false, true), NodePolicy::Fail);
    assert_eq!(node_policy(false, false), NodePolicy::Skip);
}

#[test]
fn the_models_self_test_passes_under_node() {
    let run = Command::new("node")
        .arg("tests/step_web/check.js")
        .arg("--self-test")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    // Only a missing node is a policy matter; any other failure to start is a failure.
    let have_node = !matches!(&run, Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    match node_policy(have_node, std::env::var_os("CI").is_some()) {
        NodePolicy::Skip => {
            let _ = writeln!(std::io::stderr(), "{SKIP}");
        }
        NodePolicy::Fail => panic!("{SKIP}"),
        NodePolicy::Run => {
            let out = run.expect("node starts");
            let text = String::from_utf8_lossy(&out.stdout);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "self-test failed: {text}{err}");
            assert!(text.contains("self-test ok"), "stdout: {text}");
        }
    }
}
